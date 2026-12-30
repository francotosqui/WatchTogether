mod connection;
pub(crate) mod constants;
mod dispatch;
mod handlers;
pub(crate) mod pending_play;
mod validation;

pub use connection::client_connection;
pub(crate) use connection::SessionClock;
pub(crate) use handlers::send_queue_details;

#[cfg(test)]
mod concurrency_tests {
    use super::constants::MAX_READY_WAIT_MS;
    use super::handlers::{
        handle_create_room, handle_join_room, handle_leave_room, handle_playback, handle_ready,
    };
    use super::pending_play::schedule_pending_play;
    use crate::messaging::broadcast_room_list;
    use crate::room::{close_room, handle_disconnect};
    use crate::test_helpers;
    use crate::types::{ClientMessageType, IncomingMessage, PendingPlay};
    use crate::utils::now_ms;
    use std::time::Duration;

    fn create_room_message() -> IncomingMessage {
        IncomingMessage {
            msg_type: ClientMessageType::CreateRoom,
            room: None,
            client: Some("host".to_string()),
            payload: Some(serde_json::json!({ "user_name": "Host" })),
            ts: now_ms(),
            server_ts: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_state_transitions_and_notifications_do_not_deadlock() {
        let state = test_helpers::create_state();
        let mut receivers = Vec::new();
        {
            let mut locked = state.write().await;
            for id in [
                "host",
                "leaver-host",
                "leaver",
                "disconnect",
                "pending-host",
            ] {
                let (mut client, rx) = test_helpers::create_client_with_rx(id, id, true);
                if id == "leaver-host" || id == "leaver" {
                    client.room_id = Some("leaver-room".to_string());
                }
                if id == "pending-host" {
                    client.room_id = Some("pending-room".to_string());
                }
                locked.clients.insert(id.to_string(), client);
                receivers.push(rx);
            }

            let mut leaver_room = test_helpers::create_room("leaver-room", "leaver-host");
            leaver_room.clients.push("leaver".to_string());
            locked.rooms.insert("leaver-room".to_string(), leaver_room);

            let created_at = now_ms();
            let mut pending_room = test_helpers::create_room("pending-room", "pending-host");
            pending_room.ready_clients.clear();
            pending_room.pending_play = Some(PendingPlay {
                initiator_id: "host".to_string(),
                position: 12.0,
                generation: crate::types::next_pending_play_generation(),
                position_ts: created_at,
                deadline_server_ts: 0,
                shows_start: false,
            });
            locked
                .rooms
                .insert("pending-room".to_string(), pending_room);
        }

        let generation = {
            let locked = state.read().await;
            locked.rooms["pending-room"]
                .pending_play
                .as_ref()
                .unwrap()
                .generation
        };
        let tasks = crate::tasks::AppTasks::new();
        let pending = schedule_pending_play(
            "pending-room".to_string(),
            generation,
            MAX_READY_WAIT_MS,
            state.clone(),
            &tasks,
        );

        let create_state = state.clone();
        let create = tokio::spawn(async move {
            for _ in 0..40 {
                handle_create_room("host", &create_room_message(), &create_state).await;
                tokio::task::yield_now().await;
            }
        });

        let close_state = state.clone();
        let close = tokio::spawn(async move {
            for _ in 0..40 {
                let room_id = {
                    let locked = close_state.read().await;
                    locked
                        .rooms
                        .values()
                        .find(|room| room.host_id == "host")
                        .map(|room| room.room_id.clone())
                };
                if let Some(room_id) = room_id {
                    close_room(&room_id, &close_state).await;
                }
                tokio::task::yield_now().await;
            }
        });

        let leave_state = state.clone();
        let leave = tokio::spawn(async move {
            for _ in 0..40 {
                handle_leave_room("leaver", None, &leave_state).await;
                tokio::task::yield_now().await;
            }
        });

        let disconnect_state = state.clone();
        let disconnect_tasks = tasks.clone();
        let disconnect = tokio::spawn(async move {
            for _ in 0..40 {
                handle_disconnect("disconnect", &disconnect_state, &disconnect_tasks).await;
                tokio::task::yield_now().await;
            }
        });

        let broadcast_state = state.clone();
        let broadcast = tokio::spawn(async move {
            for _ in 0..80 {
                broadcast_room_list(&broadcast_state).await;
                tokio::task::yield_now().await;
            }
        });

        tokio::time::timeout(Duration::from_secs(5), async {
            create.await.unwrap();
            close.await.unwrap();
            leave.await.unwrap();
            disconnect.await.unwrap();
            broadcast.await.unwrap();
            pending.await.unwrap();
        })
        .await
        .expect("concurrent state operations deadlocked");

        let locked = state.read().await;
        assert!(!locked.clients.contains_key("disconnect"));
        assert!(locked.rooms["pending-room"].pending_play.is_none());
        drop(receivers);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pending_play_is_never_enqueued_after_a_concurrent_pause() {
        for _ in 0..100 {
            let state = test_helpers::create_state();
            let (mut host, _host_rx) = test_helpers::create_client_with_rx("host", "Host", true);
            let (mut guest, mut guest_rx) =
                test_helpers::create_client_with_rx("guest", "Guest", true);
            host.room_id = Some("room".to_string());
            guest.room_id = Some("room".to_string());
            {
                let mut locked = state.write().await;
                locked.clients.insert("host".to_string(), host);
                locked.clients.insert("guest".to_string(), guest);
                let mut room = test_helpers::create_room("room", "host");
                room.clients = vec!["host".to_string(), "guest".to_string()];
                room.ready_clients.clear();
                room.ready_clients.insert("host".to_string());
                room.pending_play = Some(PendingPlay {
                    initiator_id: "host".to_string(),
                    position: 12.0,
                    generation: crate::types::next_pending_play_generation(),
                    position_ts: now_ms(),
                    deadline_server_ts: 0,
                    shows_start: false,
                });
                locked.rooms.insert("room".to_string(), room);
            }

            let ready = IncomingMessage {
                msg_type: ClientMessageType::Ready,
                room: Some("room".to_string()),
                client: Some("guest".to_string()),
                payload: None,
                ts: now_ms(),
                server_ts: None,
            };
            let pause = IncomingMessage {
                msg_type: ClientMessageType::PlayerEvent,
                room: Some("room".to_string()),
                client: Some("host".to_string()),
                payload: Some(serde_json::json!({ "action": "pause", "position": 12.0 })),
                ts: now_ms(),
                server_ts: None,
            };

            let ready_state = state.clone();
            let ready_task = tokio::spawn(async move {
                handle_ready("guest", &ready, &ready_state).await;
            });
            let pause_state = state.clone();
            let pause_task = tokio::spawn(async move {
                handle_playback("host", pause, &pause_state, &crate::tasks::AppTasks::new()).await;
            });
            ready_task.await.unwrap();
            pause_task.await.unwrap();

            let mut pause_seen = false;
            while let Some(msg) = test_helpers::recv_msg(&mut guest_rx) {
                let action = msg
                    .payload
                    .as_ref()
                    .and_then(|payload| payload.get("action"))
                    .and_then(|action| action.as_str());
                if action == Some("pause") {
                    pause_seen = true;
                }
                assert!(
                    !(pause_seen && action == Some("play")),
                    "a stale play was enqueued after pause"
                );
            }
            assert!(pause_seen);
        }
    }

    #[tokio::test]
    async fn join_state_is_enqueued_before_subsequent_room_closed() {
        let state = test_helpers::create_state();
        let (mut host, _host_rx) = test_helpers::create_client_with_rx("host", "Host", true);
        let (guest, mut guest_rx) = test_helpers::create_client_with_rx("guest", "Guest", true);
        host.room_id = Some("room".to_string());
        {
            let mut locked = state.write().await;
            locked.clients.insert("host".to_string(), host);
            locked.clients.insert("guest".to_string(), guest);
            locked.rooms.insert(
                "room".to_string(),
                test_helpers::create_room("room", "host"),
            );
        }

        let join = IncomingMessage {
            msg_type: ClientMessageType::JoinRoom,
            room: Some("room".to_string()),
            client: Some("guest".to_string()),
            payload: None,
            ts: now_ms(),
            server_ts: None,
        };
        let jwt_config = std::sync::Arc::new(crate::auth::JwtConfig {
            secret: String::new(),
            audience: "test".to_string(),
            issuer: "test".to_string(),
            enabled: false,
        });
        handle_join_room("guest", &join, &state, &jwt_config).await;
        close_room("room", &state).await;

        let messages: Vec<_> =
            std::iter::from_fn(|| test_helpers::recv_msg(&mut guest_rx)).collect();
        let room_state_index = messages
            .iter()
            .position(|msg| msg.msg_type == crate::types::ServerMessageType::RoomState)
            .expect("join must enqueue room_state");
        let room_closed_index = messages
            .iter()
            .position(|msg| msg.msg_type == crate::types::ServerMessageType::RoomClosed)
            .expect("close must enqueue room_closed");
        assert!(room_state_index < room_closed_index);
    }

    #[tokio::test]
    async fn timed_pending_play_does_not_survive_a_pause() {
        let state = test_helpers::create_state();
        let (mut host, _host_rx) = test_helpers::create_client_with_rx("host", "Host", true);
        let (mut guest, mut guest_rx) = test_helpers::create_client_with_rx("guest", "Guest", true);
        host.room_id = Some("room".to_string());
        guest.room_id = Some("room".to_string());
        let created_at = now_ms();
        let generation = {
            let mut locked = state.write().await;
            locked.clients.insert("host".to_string(), host);
            locked.clients.insert("guest".to_string(), guest);
            let mut room = test_helpers::create_room("room", "host");
            room.clients = vec!["host".to_string(), "guest".to_string()];
            room.pending_play = Some(PendingPlay {
                initiator_id: "host".to_string(),
                position: 12.0,
                generation: crate::types::next_pending_play_generation(),
                position_ts: created_at,
                deadline_server_ts: 0,
                shows_start: false,
            });
            let generation = room.pending_play.as_ref().unwrap().generation;
            locked.rooms.insert("room".to_string(), room);
            generation
        };

        let tasks = crate::tasks::AppTasks::new();
        let timer = schedule_pending_play(
            "room".to_string(),
            generation,
            MAX_READY_WAIT_MS,
            state.clone(),
            &tasks,
        );
        let pause = IncomingMessage {
            msg_type: ClientMessageType::PlayerEvent,
            room: Some("room".to_string()),
            client: Some("host".to_string()),
            payload: Some(serde_json::json!({ "action": "pause", "position": 12.0 })),
            ts: now_ms(),
            server_ts: None,
        };
        handle_playback("host", pause, &state, &tasks).await;
        timer.await.unwrap();

        let messages: Vec<_> =
            std::iter::from_fn(|| test_helpers::recv_msg(&mut guest_rx)).collect();
        assert!(messages.iter().any(|msg| {
            msg.payload
                .as_ref()
                .and_then(|payload| payload.get("action"))
                .and_then(|action| action.as_str())
                == Some("pause")
        }));
        assert!(!messages.iter().any(|msg| {
            msg.payload
                .as_ref()
                .and_then(|payload| payload.get("action"))
                .and_then(|action| action.as_str())
                == Some("play")
        }));
    }
}

#[cfg(test)]
mod idle_tests {
    use super::dispatch::client_msg;
    use crate::auth::JwtConfig;
    use crate::tasks::{close_idle_rooms, AppTasks, IDLE_CLOSED_REASON};
    use crate::test_helpers;
    use crate::types::{PlayState, SharedState};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc::Receiver;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const TIMEOUT: Duration = Duration::from_secs(5 * 60);
    const MINUTE: Duration = Duration::from_secs(60);

    type Messages = Receiver<crate::messaging::OutboundMessage>;

    async fn connect(state: &SharedState, id: &str, user: &str) -> Messages {
        let (mut client, rx) = test_helpers::create_client_with_rx(user, user, true);
        client.session_expires_at = Some(u64::MAX / 1000);
        client.supports_room_access = true;
        client.supports_room_administrator = true;
        client.supports_room_permissions = true;
        client.supports_media_queue = true;
        client.supports_queue_suggestions = true;
        client.supports_chat_typing = true;
        client.supports_start_when_ready = true;
        client.supports_shared_playback_control = true;
        state.write().await.clients.insert(id.to_string(), client);
        rx
    }

    async fn send(state: &SharedState, id: &str, kind: &str, payload: serde_json::Value) {
        let room = state.read().await.rooms.keys().next().cloned();
        let message = serde_json::json!({
            "type": kind, "room": room, "payload": payload, "ts": 0
        });
        let config = Arc::new(JwtConfig {
            secret: String::new(),
            audience: "test".to_string(),
            issuer: "test".to_string(),
            enabled: false,
        });
        client_msg(
            id,
            warp::ws::Message::text(message.to_string()),
            state,
            &config,
            &AppTasks::new(),
        )
        .await;
    }

    /// A paused room with its host and one guest.
    async fn room() -> (SharedState, Messages, Messages) {
        let state = test_helpers::create_state();
        let host = connect(&state, "host", "ana").await;
        let guest = connect(&state, "guest", "bea").await;
        send(
            &state,
            "host",
            "create_room",
            serde_json::json!({ "media_id": A }),
        )
        .await;
        send(&state, "guest", "join_room", serde_json::json!({})).await;
        assert_eq!(
            state
                .read()
                .await
                .rooms
                .values()
                .next()
                .unwrap()
                .clients
                .len(),
            2
        );
        (state, host, guest)
    }

    async fn is_open(state: &SharedState) -> bool {
        close_idle_rooms(state, TIMEOUT).await;
        !state.read().await.rooms.is_empty()
    }

    fn closings(rx: &mut Messages) -> Vec<String> {
        std::iter::from_fn(|| test_helpers::recv_msg(rx))
            .filter(|msg| msg.msg_type == crate::types::ServerMessageType::RoomClosed)
            .map(|msg| msg.payload.unwrap()["reason"].as_str().unwrap().to_string())
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn an_unused_paused_room_closes_once_and_says_why() {
        let (state, mut host, mut guest) = room().await;
        tokio::time::advance(TIMEOUT - Duration::from_secs(1)).await;
        assert!(is_open(&state).await);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(!is_open(&state).await);
        assert!(!is_open(&state).await);
        for rx in [&mut host, &mut guest] {
            assert_eq!(closings(rx), [IDLE_CLOSED_REASON]);
        }
        assert!(state.read().await.clients["guest"].room_id.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn what_people_do_restarts_the_count() {
        let used: [(&str, &str, serde_json::Value); 11] = [
            (
                "host",
                "player_event",
                serde_json::json!({ "action": "pause", "position": 1.0 }),
            ),
            (
                "host",
                "player_event",
                serde_json::json!({ "action": "seek", "position": 9.0 }),
            ),
            ("guest", "chat_message", serde_json::json!({ "text": "hi" })),
            (
                "host",
                "queue_add",
                serde_json::json!({ "items": [{ "id": A, "title": "x" }] }),
            ),
            (
                "guest",
                "queue_suggest",
                serde_json::json!({ "id": A, "title": "x" }),
            ),
            (
                "host",
                "set_room_permissions",
                serde_json::json!({ "seek": true, "change_media": false, "edit_queue": false }),
            ),
            (
                "host",
                "set_room_access",
                serde_json::json!({ "approval": true, "unlisted": false }),
            ),
            (
                "host",
                "set_room_administrator",
                serde_json::json!({ "participant_id": "guest", "enabled": true }),
            ),
            (
                "host",
                "remove_participant",
                serde_json::json!({ "id": "guest", "block": false }),
            ),
            ("host", "start_now", serde_json::json!({})),
            ("third", "join_room", serde_json::json!({})),
        ];
        for (sender, kind, payload) in used {
            let (state, _host, _guest) = room().await;
            let _third = connect(&state, "third", "cris").await;
            tokio::time::advance(4 * MINUTE).await;
            send(&state, sender, kind, payload).await;
            tokio::time::advance(2 * MINUTE).await;
            assert!(is_open(&state).await, "{kind} is use");
            tokio::time::advance(3 * MINUTE).await;
            assert!(!is_open(&state).await, "{kind} only restarts the count");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_a_client_sends_by_itself_does_not_count() {
        let ignored: [(&str, &str, serde_json::Value); 10] = [
            (
                "host",
                "state_update",
                serde_json::json!({ "position": 3.0, "play_state": "paused" }),
            ),
            (
                "host",
                "player_event",
                serde_json::json!({ "action": "buffering", "position": 3.0 }),
            ),
            ("guest", "ping", serde_json::json!({ "client_ts": 1 })),
            ("guest", "heartbeat", serde_json::json!({})),
            ("guest", "ready", serde_json::json!({ "media_id": A })),
            (
                "guest",
                "participant_status",
                serde_json::json!({ "status": "paused" }),
            ),
            (
                "guest",
                "chat_typing",
                serde_json::json!({ "typing": true }),
            ),
            (
                "guest",
                "queue_availability",
                serde_json::json!({ "missing": [A] }),
            ),
            // Refused: a guest may not.
            (
                "guest",
                "set_room_permissions",
                serde_json::json!({ "seek": true, "change_media": false, "edit_queue": false }),
            ),
            // The same account again, on a new connection.
            ("back", "join_room", serde_json::json!({})),
        ];
        for (sender, kind, payload) in ignored {
            let (state, _host, _guest) = room().await;
            let _back = connect(&state, "back", "bea").await;
            tokio::time::advance(4 * MINUTE).await;
            send(&state, sender, kind, payload).await;
            tokio::time::advance(MINUTE).await;
            assert!(!is_open(&state).await, "{kind} is not use");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_playing_room_stays_and_counts_from_when_it_stops() {
        let (state, _host, _guest) = room().await;
        for room in state.write().await.rooms.values_mut() {
            room.state.play_state = PlayState::Playing;
        }
        for _ in 0..360 {
            tokio::time::advance(Duration::from_secs(30)).await;
            assert!(is_open(&state).await);
        }
        for room in state.write().await.rooms.values_mut() {
            room.state.play_state = PlayState::Paused;
        }
        tokio::time::advance(4 * MINUTE).await;
        assert!(is_open(&state).await);
        tokio::time::advance(MINUTE).await;
        assert!(!is_open(&state).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_waiting_play_or_a_countdown_keeps_the_room_open() {
        for countdown in [false, true] {
            let (state, _host, _guest) = room().await;
            for room in state.write().await.rooms.values_mut() {
                if countdown {
                    room.queue.countdown = Some(crate::room::Countdown {
                        until: 0,
                        generation: 1,
                    });
                } else {
                    room.pending_play = Some(crate::types::PendingPlay {
                        initiator_id: "host".into(),
                        position: 0.0,
                        generation: 1,
                        position_ts: 0,
                        deadline_server_ts: 0,
                        shows_start: false,
                    });
                }
            }
            tokio::time::advance(10 * MINUTE).await;
            assert!(is_open(&state).await);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_room_being_saved_is_left_for_the_next_round() {
        let (state, _host, _guest) = room().await;
        for room in state.write().await.rooms.values_mut() {
            room.saving = Some(crate::types::SaveReservation {
                generation: 1,
                captured_at_ms: 0,
                play_state: PlayState::Paused,
                pending_play: None,
                countdown: None,
                countdown_pending: false,
                deferred_disconnects: Default::default(),
            });
        }
        tokio::time::advance(10 * MINUTE).await;
        assert!(is_open(&state).await);
        for room in state.write().await.rooms.values_mut() {
            room.saving = None;
        }
        assert!(!is_open(&state).await);
    }

    #[tokio::test(start_paused = true)]
    async fn the_periodic_check_closes_unused_rooms_only_when_configured() {
        for (timeout, closed) in [(None, false), (Some(TIMEOUT), true)] {
            let (state, _host, _guest) = room().await;
            state.write().await.limits.idle_timeout = timeout;
            let tasks = AppTasks::new();
            let task = crate::tasks::spawn_zombie_cleanup(state.clone(), &tasks);
            for _ in 0..24 {
                // The connections stay alive, only unused.
                for client in state.write().await.clients.values_mut() {
                    client.last_seen = tokio::time::Instant::now();
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            assert_eq!(state.read().await.rooms.is_empty(), closed);
            tasks.cancel();
            task.await.unwrap();
        }
    }
}
