use crate::types::{PlayState, ServerMessageType, SharedState, WsMessage};
use crate::utils::now_ms;
use log::{debug, info, warn};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::{AbortHandle, JoinHandle};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

const ZOMBIE_CHECK_INTERVAL_SECS: u64 = 30;
const ZOMBIE_TIMEOUT: Duration = Duration::from_secs(60);
pub const SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(5);

fn is_zombie(client: &crate::types::Client, now: Instant) -> bool {
    crate::utils::elapsed_saturating(now, client.last_seen) > ZOMBIE_TIMEOUT
}

/// Sends a heartbeat to every connected client: a message to those that answer
/// it themselves, a protocol-level ping to the others.
///
/// This keeps liveness fresh for clients whose timers are throttled in a
/// background tab and for receive-only clients that never send an application
/// ping. Browsers answer a ping with a pong without any application logic, but
/// a proxy can answer it too, for a client that is already gone; only the page
/// answers the message.
pub async fn send_heartbeats(state: &SharedState) {
    let senders: Vec<(String, bool, crate::messaging::ClientSender)> = {
        let locked_state = state.read().await;
        locked_state
            .clients
            .iter()
            .map(|(id, client)| {
                (
                    id.clone(),
                    client.supports_app_heartbeat,
                    client.sender.clone(),
                )
            })
            .collect()
    };
    let message = WsMessage {
        msg_type: ServerMessageType::Heartbeat,
        room: None,
        client: None,
        payload: Some(serde_json::json!({})),
        ts: now_ms(),
        server_ts: Some(now_ms()),
    };
    let json = serde_json::to_string(&message).expect("a heartbeat serializes");
    for (client_id, supports_app_heartbeat, sender) in senders {
        let frame = if supports_app_heartbeat {
            warp::ws::Message::text(json.clone())
        } else {
            warp::ws::Message::ping(Vec::new())
        };
        // A heartbeat that does not fit must not disconnect a client that is
        // simply behind; only a closed channel means the writer is gone.
        match sender.try_send_keep_alive(Ok(frame)) {
            Ok(()) => {
                if supports_app_heartbeat {
                    crate::metrics::metrics().message_delivered(&message);
                }
            }
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                debug!("Skipping a heartbeat, buffer momentarily full client_id={client_id}");
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                warn!("Heartbeat found a closed channel client_id={client_id}");
            }
        }
    }
}

#[derive(Clone)]
pub struct AppTasks {
    cancellation: CancellationToken,
    tracker: TaskTracker,
    abort_handles: Arc<Mutex<HashMap<u64, AbortHandle>>>,
    next_id: Arc<AtomicU64>,
}

struct TrackedTaskGuard {
    id: u64,
    abort_handles: Arc<Mutex<HashMap<u64, AbortHandle>>>,
}

impl Drop for TrackedTaskGuard {
    fn drop(&mut self) {
        self.abort_handles.lock().unwrap().remove(&self.id);
    }
}

impl AppTasks {
    pub fn new() -> Self {
        Self {
            cancellation: CancellationToken::new(),
            tracker: TaskTracker::new(),
            abort_handles: Arc::new(Mutex::new(HashMap::new())),
            next_id: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }

    pub fn spawn<F>(&self, future: F) -> JoinHandle<()>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let abort_handles = self.abort_handles.clone();
        let (start_tx, start_rx) = tokio::sync::oneshot::channel();
        let guard = TrackedTaskGuard { id, abort_handles };
        let handle = self.tracker.spawn(async move {
            let _guard = guard;
            if start_rx.await.is_err() {
                return;
            }
            future.await;
        });
        self.abort_handles
            .lock()
            .unwrap()
            .insert(id, handle.abort_handle());
        let _ = start_tx.send(());
        handle
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
        self.tracker.close();
    }

    pub async fn wait(&self) {
        self.tracker.wait().await;
    }

    #[cfg(test)]
    pub fn active_count(&self) -> usize {
        self.abort_handles.lock().unwrap().len()
    }

    pub fn abort_remaining(&self) -> usize {
        let handles: Vec<_> = self
            .abort_handles
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect();
        let count = handles.len();
        for handle in handles {
            handle.abort();
        }
        count
    }
}

/// Periodically pings every connected client so that a client which only
/// receives data (or whose timers are throttled) is not reaped as a zombie.
pub fn spawn_heartbeat(state: SharedState, tasks: &AppTasks) -> JoinHandle<()> {
    let cancellation = tasks.cancellation_token();
    tasks.spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_millis(
                    crate::ws::constants::HEARTBEAT_INTERVAL_MS,
                )) => {}
            }
            if cancellation.is_cancelled() {
                break;
            }
            send_heartbeats(&state).await;
        }
    })
}

/// Sends the open rooms to the administrator connections when they changed
/// since the last tick. Returns whether it sent them.
pub(crate) async fn admin_rooms_tick(
    state: &SharedState,
    last: &mut Option<Vec<crate::admin::AdminRoom>>,
) -> bool {
    let locked = state.read().await;
    let senders: Vec<_> = locked
        .clients
        .values()
        .filter(|client| client.admin)
        .map(|client| client.sender.clone())
        .collect();
    if senders.is_empty() {
        *last = None;
        return false;
    }
    let rooms = crate::admin::admin_rooms(&locked);
    drop(locked);
    if last.as_ref() == Some(&rooms) {
        return false;
    }
    let message = crate::admin::admin_rooms_message(&rooms, crate::utils::now_ms());
    crate::messaging::send_to_senders(&senders, &message, "admin rooms");
    *last = Some(rooms);
    true
}

pub fn spawn_admin_rooms(state: SharedState, tasks: &AppTasks) -> JoinHandle<()> {
    let cancellation = tasks.cancellation_token();
    tasks.spawn(async move {
        let mut last = None;
        loop {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_millis(
                    crate::ws::constants::ADMIN_ROOMS_INTERVAL_MS,
                )) => {}
            }
            if cancellation.is_cancelled() {
                break;
            }
            admin_rooms_tick(&state, &mut last).await;
        }
    })
}

/// `room_closed` reason of a room nobody used.
pub const IDLE_CLOSED_REASON: &str = "The room was closed because nobody used it";

/// Closes the paused rooms nobody has used for `timeout`.
pub(crate) async fn close_idle_rooms(state: &SharedState, timeout: Duration) {
    let closed = {
        let mut locked = state.write().await;
        let now = Instant::now();
        let mut idle = Vec::new();
        for room in locked.rooms.values_mut() {
            // Watching is use, and so is a start that is on its way.
            if room.state.play_state == PlayState::Playing
                || room.pending_play.is_some()
                || room.queue.countdown.is_some()
            {
                room.touch();
            } else if !crate::room::is_saving(room)
                && crate::utils::elapsed_saturating(now, room.last_activity) >= timeout
            {
                idle.push(room.room_id.clone());
            }
        }
        for room_id in &idle {
            info!("Closing unused room room_id={room_id}");
            // Checked above, under this same lock: it can't fail.
            let _ = crate::room::close_room_with_reason(room_id, &mut locked, IDLE_CLOSED_REASON);
        }
        !idle.is_empty()
    };
    if closed {
        crate::messaging::broadcast_room_list(state).await;
    }
}

/// Removes a session that missed the heartbeat. Its connection task then
/// ends with the `heartbeat_timeout` close reason. The sweep picks zombies
/// under a read lock; one that answered since then is kept.
pub(crate) async fn remove_zombie(id: &str, state: &SharedState, tasks: &AppTasks) {
    if crate::room::handle_disconnect_if(id, state, tasks, |client| {
        is_zombie(client, Instant::now())
    })
    .await
    {
        warn!("Removed zombie connection client_id={id}");
        crate::metrics::metrics().zombie_removed();
    }
}

pub fn spawn_zombie_cleanup(state: SharedState, tasks: &AppTasks) -> JoinHandle<()> {
    let cancellation = tasks.cancellation_token();
    let app_tasks = tasks.clone();
    tasks.spawn(async move {
        // Set at startup; without it rooms are never looked at.
        let idle_timeout = state.read().await.limits.idle_timeout;
        loop {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(ZOMBIE_CHECK_INTERVAL_SECS)) => {}
            }
            if cancellation.is_cancelled() {
                break;
            }
            let now = Instant::now();
            let zombies: Vec<String> = {
                let locked_state = state.read().await;
                if cancellation.is_cancelled() {
                    return;
                }
                locked_state
                    .clients
                    .iter()
                    .filter(|(_, client)| is_zombie(client, now))
                    .map(|(id, _)| id.clone())
                    .collect()
            };
            for id in zombies {
                if cancellation.is_cancelled() {
                    return;
                }
                remove_zombie(&id, &state, &app_tasks).await;
            }
            if let Some(timeout) = idle_timeout {
                close_idle_rooms(&state, timeout).await;
            }
        }
    })
}

#[cfg(test)]
pub async fn shutdown_app_tasks(tasks: &AppTasks, grace_period: Duration) -> usize {
    tasks.cancel();
    if tokio::time::timeout(grace_period, tasks.wait())
        .await
        .is_ok()
    {
        return 0;
    }
    let aborted = tasks.abort_remaining();
    tasks.wait().await;
    aborted
}

pub fn shutdown_signal() -> Pin<Box<dyn Future<Output = ()> + Send>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm =
            signal(SignalKind::terminate()).expect("Failed to register SIGTERM handler");
        let mut sigint =
            signal(SignalKind::interrupt()).expect("Failed to register SIGINT handler");
        Box::pin(async move {
            tokio::select! {
                _ = sigterm.recv() => info!("Received SIGTERM, initiating graceful shutdown..."),
                _ = sigint.recv() => info!("Received SIGINT, initiating graceful shutdown..."),
            }
        })
    }
    #[cfg(not(unix))]
    {
        Box::pin(async {
            tokio::signal::ctrl_c()
                .await
                .expect("Failed to listen for Ctrl+C");
            info!("Received Ctrl+C, initiating graceful shutdown...");
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn admin_rooms_tick_sends_only_changes() {
        let state = crate::test_helpers::create_state();
        let mut last = None;
        let (host, _host_rx) = crate::test_helpers::create_client_with_rx("u-host", "Host", true);
        state.write().await.clients.insert("host".into(), host);
        let mut room = crate::test_helpers::create_room("r1", "host");
        room.state.play_state = crate::types::PlayState::Playing;
        state.write().await.rooms.insert("r1".into(), room);

        assert!(!admin_rooms_tick(&state, &mut last).await);
        assert!(last.is_none());

        let (mut admin, mut rx) = crate::test_helpers::create_client_with_rx("u-a", "Admin", true);
        admin.admin = true;
        state.write().await.clients.insert("admin".into(), admin);

        assert!(admin_rooms_tick(&state, &mut last).await);
        let first = crate::test_helpers::recv_msg(&mut rx).unwrap();
        assert_eq!(first.msg_type, crate::types::ServerMessageType::AdminRooms);
        assert_eq!(first.payload.unwrap()["rooms"][0]["playing"], true);

        assert!(!admin_rooms_tick(&state, &mut last).await);
        assert!(crate::test_helpers::recv_msg(&mut rx).is_none());

        state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .state
            .play_state = crate::types::PlayState::Paused;
        assert!(admin_rooms_tick(&state, &mut last).await);
        let second = crate::test_helpers::recv_msg(&mut rx).unwrap();
        assert_eq!(second.payload.unwrap()["rooms"][0]["playing"], false);
    }

    #[tokio::test]
    async fn a_zombie_that_answers_before_its_removal_is_kept() {
        let state = crate::test_helpers::create_state();
        let tasks = AppTasks::new();
        let (mut client, _rx) = crate::test_helpers::create_client_with_rx("u1", "User", true);
        client.last_seen = Instant::now() - ZOMBIE_TIMEOUT - Duration::from_secs(1);
        assert!(is_zombie(&client, Instant::now()));
        state.write().await.clients.insert("c1".into(), client);
        // The sweep already picked c1; a pong arrives before its removal.
        state.write().await.clients.get_mut("c1").unwrap().last_seen = Instant::now();
        remove_zombie("c1", &state, &tasks).await;
        assert!(state.read().await.clients.contains_key("c1"));
    }

    #[tokio::test]
    async fn a_zombie_that_is_still_silent_is_removed() {
        let state = crate::test_helpers::create_state();
        let tasks = AppTasks::new();
        let (mut client, _rx) = crate::test_helpers::create_client_with_rx("u1", "User", true);
        client.last_seen = Instant::now() - ZOMBIE_TIMEOUT - Duration::from_secs(1);
        state.write().await.clients.insert("c1".into(), client);
        remove_zombie("c1", &state, &tasks).await;
        assert!(!state.read().await.clients.contains_key("c1"));
    }

    #[tokio::test(start_paused = true)]
    async fn sleeping_cleanup_stops_on_cancellation() {
        let tasks = AppTasks::new();
        let cleanup = spawn_zombie_cleanup(crate::test_helpers::create_state(), &tasks);
        tokio::task::yield_now().await;

        assert_eq!(shutdown_app_tasks(&tasks, Duration::from_secs(1)).await, 0);
        cleanup.await.unwrap();
        assert_eq!(tasks.active_count(), 0);
    }

    #[tokio::test]
    async fn heartbeats_reach_every_client() {
        use crate::test_helpers;

        let state = test_helpers::create_state();
        let (first, mut first_rx) = test_helpers::create_client_with_rx("u1", "A", true);
        let (second, mut second_rx) = test_helpers::create_client_with_rx("u2", "B", false);
        {
            let mut locked = state.write().await;
            locked.clients.insert("c1".to_string(), first);
            locked.clients.insert("c2".to_string(), second);
        }

        send_heartbeats(&state).await;

        for receiver in [&mut first_rx, &mut second_rx] {
            let frame = receiver.try_recv().expect("every client gets a heartbeat");
            let frame = frame.expect("heartbeat frame is valid");
            assert!(frame.is_ping(), "heartbeats must be protocol pings");
        }
    }

    #[tokio::test]
    async fn a_client_with_the_application_heartbeat_gets_it_as_a_message() {
        use crate::test_helpers;

        let state = test_helpers::create_state();
        let (mut client, mut rx) = test_helpers::create_client_with_rx("u1", "A", true);
        client.supports_app_heartbeat = true;
        state.write().await.clients.insert("c1".to_string(), client);

        send_heartbeats(&state).await;

        let message = test_helpers::recv_msg(&mut rx).expect("a text message");
        assert_eq!(message.msg_type, crate::types::ServerMessageType::Heartbeat);
        assert_eq!(message.room, None);
        assert_eq!(message.payload, Some(serde_json::json!({})));
        assert!(rx.try_recv().is_err(), "one heartbeat is enough");
    }

    #[tokio::test]
    async fn a_heartbeat_message_that_does_not_fit_keeps_the_client() {
        use crate::test_helpers;

        let state = test_helpers::create_state();
        let (mut client, _unused) = test_helpers::create_client_with_rx("u1", "A", true);
        let (sender, _rx, disconnect) = crate::messaging::ClientSender::channel(1);
        sender
            .try_send(Ok(warp::ws::Message::text("queued")))
            .unwrap();
        client.sender = sender;
        client.supports_app_heartbeat = true;
        state.write().await.clients.insert("c1".to_string(), client);

        send_heartbeats(&state).await;

        assert!(!*disconnect.borrow());
    }

    #[tokio::test(start_paused = true)]
    async fn heartbeat_stops_on_cancellation() {
        let tasks = AppTasks::new();
        let heartbeat = spawn_heartbeat(crate::test_helpers::create_state(), &tasks);
        tokio::task::yield_now().await;

        assert_eq!(shutdown_app_tasks(&tasks, Duration::from_secs(1)).await, 0);
        heartbeat.await.unwrap();
        assert_eq!(tasks.active_count(), 0);
    }

    #[test]
    fn zombie_detection_uses_saturating_monotonic_elapsed_time() {
        let (mut client, _rx) = crate::test_helpers::create_client_with_rx("u1", "User", true);
        let start = Instant::now();
        client.last_seen = start;
        let wall_before = 10_000_u64;
        let wall_after = 9_000_u64;

        assert!(wall_after < wall_before);
        assert!(!is_zombie(&client, start - Duration::from_secs(1)));
        assert!(is_zombie(
            &client,
            start + ZOMBIE_TIMEOUT + Duration::from_millis(1)
        ));
    }

    #[tokio::test]
    async fn tasks_past_deadline_are_aborted_and_fully_reaped() {
        let tasks = AppTasks::new();
        tasks.spawn(std::future::pending());
        tokio::task::yield_now().await;

        assert_eq!(
            shutdown_app_tasks(&tasks, Duration::from_millis(10)).await,
            1
        );
        assert_eq!(tasks.active_count(), 0);
    }
}
