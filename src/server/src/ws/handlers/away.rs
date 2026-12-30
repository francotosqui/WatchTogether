//! `set_away`: a member steps out and the room waits, paused. It goes on once
//! everyone is back, or as soon as anyone plays (see `room::Away`).

use super::super::constants::COMMAND_COOLDOWN_MS;
use super::super::constants::CONTROL_SCHEDULE_MS;
use super::super::dispatch::{is_authenticated, send_error, ErrorCode};
use super::super::pending_play::schedule_pending_play;
use super::playback::server_playback;
use crate::room::send_away;
use crate::tasks::AppTasks;
use crate::types::{Client, IncomingMessage, PlayState, PlaybackAction, Room, SharedState};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AwayPayload {
    away: bool,
}

/// As for a play: the host or the Administrator, or a guest when it and the
/// host share playback control.
fn may_control(room: &Room, clients: &HashMap<String, Client>, client_id: &str) -> bool {
    let shares = |id: &str| {
        clients
            .get(id)
            .is_some_and(|client| client.supports_shared_playback_control)
    };
    clients
        .get(client_id)
        .is_some_and(|client| crate::room::can_control(room, client_id, client))
        || (shares(client_id) && shares(&room.host_id))
}

fn step_out(room: &mut Room, clients: &HashMap<String, Client>, client_id: &str) {
    if room.away.is_clear() {
        room.away.resume = false;
    }
    room.away.add(client_id);
    send_away(room, clients, None, None);
    // Someone who may not pause is only marked as away.
    if !may_control(room, clients, client_id) {
        return;
    }
    if room.state.play_state == PlayState::Playing || room.pending_play.is_some() {
        room.away.resume = true;
        server_playback(room, clients, client_id, PlaybackAction::Pause);
    } else if room.queue.countdown.take().is_some() {
        super::queue::send_queue_state(room, clients, None);
    }
    // Even on a room already paused: a "playing" update the host sent before
    // this one mustn't start it.
    room.guest_command_until = Instant::now().checked_add(Duration::from_millis(
        CONTROL_SCHEDULE_MS + COMMAND_COOLDOWN_MS,
    ));
}

/// Returns the generation and wait of a play that waits for the members.
fn come_back(
    room: &mut Room,
    clients: &HashMap<String, Client>,
    client_id: &str,
) -> Option<(u64, u64)> {
    room.away.back(client_id);
    let name = clients
        .get(client_id)
        .map(|client| client.user_name.as_str());
    send_away(room, clients, None, name);
    if !room.away.members().is_empty()
        || !room.away.resume
        || !may_control(room, clients, client_id)
    {
        return None;
    }
    room.countdown_pending = true;
    server_playback(room, clients, client_id, PlaybackAction::Play)
}

pub(in crate::ws) async fn handle_set_away(
    client_id: &str,
    parsed: &IncomingMessage,
    state: &SharedState,
    tasks: &AppTasks,
) {
    if !is_authenticated(client_id, state).await {
        send_error(
            client_id,
            state,
            ErrorCode::AuthenticationRequired,
            "Authentication required",
        )
        .await;
        return;
    }
    let Some(AwayPayload { away }) = parsed
        .payload
        .clone()
        .and_then(|payload| serde_json::from_value(payload).ok())
    else {
        send_error(
            client_id,
            state,
            ErrorCode::InvalidAwayPayload,
            "Invalid away payload",
        )
        .await;
        return;
    };

    let outcome = {
        let mut state = state.write().await;
        if crate::room::reject_saving(client_id, parsed.room.as_deref(), &state) {
            return;
        }
        let crate::types::ServerState { clients, rooms, .. } = &mut *state;
        let room = clients
            .get(client_id)
            .and_then(|client| client.room_id.as_deref())
            .and_then(|room_id| rooms.get_mut(room_id))
            .filter(|room| room.clients.iter().any(|id| id == client_id));
        match room {
            None => Err(()),
            Some(room) => {
                // The same value again, or a change too soon, does nothing.
                if room.away.contains(client_id) == away
                    || !room.away.allow_change(client_id, Instant::now())
                {
                    return;
                }
                room.touch();
                let pending = if away {
                    step_out(room, clients, client_id);
                    None
                } else {
                    come_back(room, clients, client_id)
                };
                Ok(pending.map(|pending| (room.room_id.clone(), pending)))
            }
        }
    };
    match outcome {
        Ok(None) => {}
        Ok(Some((room_id, (generation, wait)))) => {
            std::mem::drop(schedule_pending_play(
                room_id,
                generation,
                wait,
                state.clone(),
                tasks,
            ));
        }
        Err(()) => {
            send_error(
                client_id,
                state,
                ErrorCode::NotInRoom,
                "Client is not in a room",
            )
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        handle_join_room, handle_leave_room, handle_playback, handle_queue, handle_ready,
        handle_remove_participant, handle_start_now,
    };
    use super::*;
    use crate::auth::JwtConfig;
    use crate::messaging::OutboundMessage;
    use crate::test_helpers;
    use crate::types::{ClientMessageType, ServerMessageType, WsMessage};
    use serde_json::{json, Value};
    use std::sync::Arc;
    use tokio::sync::mpsc::Receiver;

    const MEMBERS: [(&str, &str); 3] = [("host", "Host"), ("ana", "Ana"), ("old", "Old")];
    const HOST: usize = 0;
    const ANA: usize = 1;
    const OLD: usize = 2;
    const NEXT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    struct Fixture {
        state: SharedState,
        rx: Vec<Receiver<OutboundMessage>>,
        tasks: AppTasks,
    }

    fn message(msg_type: ClientMessageType, payload: Value) -> IncomingMessage {
        IncomingMessage {
            msg_type,
            room: Some("r1".to_string()),
            client: None,
            payload: Some(payload),
            ts: 1,
            server_ts: None,
        }
    }

    fn drain(rx: &mut Receiver<OutboundMessage>) -> Vec<WsMessage> {
        std::iter::from_fn(|| test_helpers::recv_msg(rx)).collect()
    }

    /// The type of the last initial message: the room list goes to everyone.
    fn last_of_the_room(messages: &[WsMessage]) -> ServerMessageType {
        messages
            .iter()
            .rfind(|msg| msg.msg_type != ServerMessageType::RoomList)
            .unwrap()
            .msg_type
            .clone()
    }

    fn player_events(messages: &[WsMessage]) -> Vec<&WsMessage> {
        messages
            .iter()
            .filter(|msg| msg.msg_type == ServerMessageType::PlayerEvent)
            .collect()
    }

    fn aways(messages: &[WsMessage]) -> Vec<Value> {
        messages
            .iter()
            .filter(|msg| msg.msg_type == ServerMessageType::Away)
            .map(|msg| msg.payload.clone().unwrap())
            .collect()
    }

    fn names(payload: &Value) -> Vec<&str> {
        payload["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|member| member["name"].as_str().unwrap())
            .collect()
    }

    /// A playing room `r1`: the host, Ana and Old, all ready and sharing the
    /// controls. Only Old didn't negotiate `away`.
    async fn fixture() -> Fixture {
        let state = test_helpers::create_state();
        let mut rx = Vec::new();
        {
            let mut locked = state.write().await;
            for (id, name) in MEMBERS {
                let (mut client, receiver) = test_helpers::create_client_with_rx(id, name, true);
                client.room_id = Some("r1".to_string());
                client.supports_shared_playback_control = true;
                client.supports_start_when_ready = true;
                client.supports_away = id != "old";
                locked.clients.insert(id.to_string(), client);
                rx.push(receiver);
            }
            let mut room = test_helpers::create_room("r1", "host");
            room.clients = MEMBERS.iter().map(|(id, _)| id.to_string()).collect();
            room.ready_clients = room.clients.iter().cloned().collect();
            room.state.position = 30.0;
            room.state.play_state = PlayState::Playing;
            room.state_server_ts = crate::utils::now_ms();
            locked.rooms.insert("r1".to_string(), room);
        }
        Fixture {
            state,
            rx,
            tasks: AppTasks::new(),
        }
    }

    impl Fixture {
        async fn set(&self, id: &str, away: bool) {
            // Each change in a test is one the rate limit lets through.
            if let Some(room) = self.state.write().await.rooms.get_mut("r1") {
                room.away.last_change.clear();
            }
            self.send_away(id, json!({ "away": away })).await;
        }

        async fn send_away(&self, id: &str, payload: Value) {
            let msg = message(ClientMessageType::SetAway, payload);
            handle_set_away(id, &msg, &self.state, &self.tasks).await;
        }

        async fn play(&self, id: &str, action: &str) {
            let msg = message(
                ClientMessageType::PlayerEvent,
                json!({ "action": action, "position": 30.0 }),
            );
            handle_playback(id, msg, &self.state, &self.tasks).await;
        }

        async fn update(&self, play_state: &str) {
            let msg = message(
                ClientMessageType::StateUpdate,
                json!({ "position": 31.0, "play_state": play_state }),
            );
            handle_playback("host", msg, &self.state, &self.tasks).await;
        }

        async fn join(&self, id: &str) {
            let jwt = Arc::new(JwtConfig {
                secret: String::new(),
                audience: "test".to_string(),
                issuer: "test".to_string(),
                enabled: false,
            });
            let msg = message(ClientMessageType::JoinRoom, json!({}));
            handle_join_room(id, &msg, &self.state, &jwt).await;
        }

        async fn room(&self) -> Room {
            self.state.read().await.rooms["r1"].clone()
        }

        async fn away(&self) -> Vec<String> {
            self.room().await.away.members().to_vec()
        }

        async fn playing(&self) -> bool {
            self.room().await.state.play_state == PlayState::Playing
        }

        fn take(&mut self) -> Vec<Vec<WsMessage>> {
            self.rx.iter_mut().map(drain).collect()
        }

        /// The one play or pause each member got, with no `client`.
        fn assert_all_got(&mut self, action: &str) -> Vec<Vec<WsMessage>> {
            let taken = self.take();
            for messages in &taken {
                let events = player_events(messages);
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].client, None);
                assert_eq!(events[0].payload.as_ref().unwrap()["action"], action);
            }
            taken
        }
    }

    #[tokio::test]
    async fn stepping_out_pauses_everyone_once_and_the_last_one_back_counts_down() {
        let mut f = fixture().await;

        f.set("ana", true).await;
        let taken = f.assert_all_got("pause");
        assert_eq!(names(&aways(&taken[HOST])[0]), ["Ana"]);
        assert_eq!(aways(&taken[ANA])[0]["returned"], Value::Null);
        assert!(aways(&taken[OLD]).is_empty());
        assert!(!f.playing().await);

        f.set("host", true).await;
        for messages in f.take() {
            assert!(player_events(&messages).is_empty());
        }

        f.set("ana", false).await;
        let taken = f.take();
        assert!(player_events(&taken[HOST]).is_empty());
        assert_eq!(names(&aways(&taken[HOST])[0]), ["Host"]);
        assert_eq!(aways(&taken[HOST])[0]["returned"], "Ana");
        assert!(!f.playing().await);

        f.set("host", false).await;
        let taken = f.assert_all_got("play");
        assert_eq!(aways(&taken[ANA]).len(), 1);
        assert_eq!(aways(&taken[ANA])[0]["members"], json!([]));
        assert!(taken[ANA].iter().any(|msg| {
            msg.msg_type == ServerMessageType::StartState
                && msg.payload.as_ref().unwrap()["countdown"] == true
        }));
        assert!(f.playing().await);
    }

    #[tokio::test]
    async fn the_return_waits_for_a_member_that_is_not_ready() {
        let mut f = fixture().await;
        f.set("ana", true).await;
        f.state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .ready_clients
            .remove("old");
        f.take();

        f.set("ana", false).await;
        assert!(f.room().await.pending_play.is_some());
        assert!(player_events(&f.take()[HOST]).is_empty());

        let msg = message(ClientMessageType::Ready, json!({}));
        handle_ready("old", &msg, &f.state).await;
        assert!(f.playing().await);
    }

    #[tokio::test]
    async fn a_room_that_was_paused_stays_paused() {
        let mut f = fixture().await;
        f.play("host", "pause").await;
        f.take();

        f.set("ana", true).await;
        f.set("ana", false).await;

        for messages in f.take() {
            assert!(player_events(&messages).is_empty());
        }
        assert!(!f.playing().await);
    }

    #[tokio::test]
    async fn a_pending_play_and_the_countdown_end_like_on_a_pause() {
        let mut f = fixture().await;
        {
            let mut locked = f.state.write().await;
            let room = locked.rooms.get_mut("r1").unwrap();
            room.state.play_state = PlayState::Paused;
            room.ready_clients.remove("old");
        }
        f.play("host", "play").await;
        f.take();

        f.set("ana", true).await;
        assert!(f.room().await.pending_play.is_none());
        assert!(f.room().await.away.resume);
        assert!(f.take()[HOST].iter().any(|msg| {
            msg.msg_type == ServerMessageType::StartState
                && msg.payload.as_ref().unwrap()["state"] == "idle"
        }));
    }

    #[tokio::test]
    async fn the_hosts_late_playing_update_does_not_start_the_room() {
        for paused_before in [false, true] {
            let f = fixture().await;
            if paused_before {
                f.state
                    .write()
                    .await
                    .rooms
                    .get_mut("r1")
                    .unwrap()
                    .state
                    .play_state = PlayState::Paused;
            }
            // The host's own step out is held too.
            f.set("host", true).await;
            f.update("playing").await;
            assert!(!f.playing().await);
            assert_eq!(f.away().await, ["host"]);
        }
    }

    #[tokio::test]
    async fn any_play_ends_the_wait() {
        for case in ["event", "update", "start_now"] {
            let mut f = fixture().await;
            f.set("ana", true).await;
            f.take();
            match case {
                "event" => f.play("old", "play").await,
                "update" => {
                    f.state
                        .write()
                        .await
                        .rooms
                        .get_mut("r1")
                        .unwrap()
                        .guest_command_until = None;
                    f.update("playing").await;
                }
                _ => {
                    {
                        let mut locked = f.state.write().await;
                        let room = locked.rooms.get_mut("r1").unwrap();
                        room.pending_play = Some(crate::types::PendingPlay {
                            initiator_id: "host".into(),
                            position: 30.0,
                            generation: 1,
                            position_ts: 0,
                            deadline_server_ts: 0,
                            shows_start: true,
                        });
                    }
                    let msg = message(ClientMessageType::StartNow, json!({}));
                    handle_start_now("host", &msg, &f.state).await;
                }
            }
            assert!(f.room().await.away.is_clear(), "{case}");
            assert!(!f.room().await.away.resume, "{case}");
            assert_eq!(aways(&f.take()[ANA])[0]["members"], json!([]), "{case}");
        }
    }

    #[tokio::test]
    async fn moving_to_another_item_ends_the_wait() {
        let mut f = fixture().await;
        {
            let mut locked = f.state.write().await;
            let room = locked.rooms.get_mut("r1").unwrap();
            room.queue.add(
                vec![crate::room::QueueItem {
                    id: NEXT.into(),
                    title: "Next".into(),
                    series: None,
                }],
                None,
                20,
            );
        }
        f.set("ana", true).await;
        f.take();

        let msg = message(ClientMessageType::QueueAdvance, json!({ "id": NEXT }));
        handle_queue("host", &msg, &f.state, &f.tasks).await;

        assert!(f.room().await.away.is_clear());
        assert_eq!(aways(&f.take()[ANA])[0]["members"], json!([]));
    }

    #[tokio::test]
    async fn a_member_that_leaves_or_is_removed_is_forgotten_and_nothing_plays() {
        for kicked in [false, true] {
            let mut f = fixture().await;
            f.set("ana", true).await;
            f.take();

            if kicked {
                let msg = message(
                    ClientMessageType::RemoveParticipant,
                    json!({ "id": "ana", "block": false }),
                );
                handle_remove_participant("host", &msg, &f.state).await;
            } else {
                handle_leave_room("ana", None, &f.state).await;
            }

            assert!(f.room().await.away.is_clear());
            assert!(!f.playing().await);
            let taken = f.take();
            assert_eq!(aways(&taken[HOST])[0]["members"], json!([]));
            assert!(player_events(&taken[HOST]).is_empty());
        }
    }

    #[tokio::test]
    async fn a_dropped_member_is_away_again_on_coming_back_until_someone_plays() {
        for (id, played) in [("ana", false), ("ana", true), ("host", false)] {
            let f = fixture().await;
            {
                let mut locked = f.state.write().await;
                for client in locked.clients.values_mut() {
                    client.supports_host_transfer = true;
                    client.session_expires_at = Some(u64::MAX);
                }
            }
            f.set(id, true).await;
            let user = f.state.read().await.clients[id].user_id.clone();
            crate::room::handle_disconnect(id, &f.state, &f.tasks).await;
            assert!(f.away().await.is_empty());
            assert!(!f.playing().await);
            if played {
                f.play("old", "play").await;
            }

            let (mut client, mut rx) = test_helpers::create_client_with_rx(&user, "Back", true);
            client.supports_away = true;
            client.supports_host_transfer = true;
            client.session_expires_at = Some(u64::MAX);
            f.state.write().await.clients.insert("new".into(), client);
            f.join("new").await;

            let expected: &[&str] = if played { &[] } else { &["new"] };
            assert_eq!(f.away().await, expected, "{id}");
            let messages = drain(&mut rx);
            assert_eq!(last_of_the_room(&messages), ServerMessageType::Away);
            assert_eq!(
                aways(&messages)[0]["members"].as_array().unwrap().len(),
                expected.len()
            );
        }
    }

    #[tokio::test]
    async fn a_late_joiner_gets_the_list_last() {
        let f = fixture().await;
        f.set("ana", true).await;
        let (mut client, mut rx) = test_helpers::create_client_with_rx("late", "Late", true);
        client.supports_away = true;
        f.state.write().await.clients.insert("late".into(), client);

        f.join("late").await;

        let messages = drain(&mut rx);
        assert_eq!(last_of_the_room(&messages), ServerMessageType::Away);
        assert_eq!(names(&aways(&messages)[0]), ["Ana"]);
    }

    #[tokio::test]
    async fn a_guest_without_shared_control_is_only_marked() {
        let mut f = fixture().await;
        f.state
            .write()
            .await
            .clients
            .get_mut("host")
            .unwrap()
            .supports_shared_playback_control = false;

        f.set("ana", true).await;
        assert!(f.playing().await);
        assert_eq!(f.away().await, ["ana"]);
        f.set("ana", false).await;

        for messages in f.take() {
            assert!(player_events(&messages).is_empty());
        }
    }

    #[tokio::test]
    async fn repeated_and_too_frequent_changes_are_ignored() {
        let mut f = fixture().await;
        f.send_away("ana", json!({ "away": false })).await;
        assert!(f.take().iter().all(Vec::is_empty));
        f.send_away("ana", json!({ "away": true })).await;
        f.take();

        for away in [true, false] {
            f.send_away("ana", json!({ "away": away })).await;
        }

        assert!(f.take().iter().all(Vec::is_empty));
        assert_eq!(f.away().await, ["ana"]);
    }

    #[tokio::test]
    async fn bad_payloads_and_outsiders_are_refused() {
        let mut f = fixture().await;
        let (outsider, mut outsider_rx) = test_helpers::create_client_with_rx("out", "Out", true);
        f.state.write().await.clients.insert("out".into(), outsider);

        for payload in [
            json!({}),
            json!({ "away": "yes" }),
            json!({ "away": true, "extra": 1 }),
        ] {
            f.send_away("ana", payload).await;
            let error = drain(&mut f.rx[ANA]).remove(0);
            assert_eq!(error.payload.unwrap()["code"], "INVALID_AWAY_PAYLOAD");
        }
        f.send_away("out", json!({ "away": true })).await;
        let error = drain(&mut outsider_rx).remove(0);
        assert_eq!(error.payload.unwrap()["code"], "NOT_IN_ROOM");
        assert!(f.away().await.is_empty());
    }
}
