use super::super::dispatch::{error_message, is_authenticated, send_error, ErrorCode};
use super::super::validation::{is_valid_media_id, is_valid_position, requested_name};
use crate::messaging::{broadcast_room_list, send_message, send_to_senders, ClientSender};
use crate::room::close_room_in_state;
use crate::room::{
    handle_leave, participant_statuses_message, participant_tracks_message,
    send_leave_notification, send_room_participant_list,
};
#[cfg(test)]
use crate::types::PlayState;
use crate::types::{IncomingMessage, Room, ServerMessageType, ServerState, SharedState, WsMessage};
use crate::utils::now_ms;
use log::info;

fn resolve_host_name(
    payload: Option<&serde_json::Value>,
    clients: &std::collections::HashMap<String, crate::types::Client>,
    client_id: &str,
) -> (String, Option<String>) {
    let payload_name = requested_name(clients.get(client_id), payload);
    let host_name = match &payload_name {
        Some(name) => name.clone(),
        None => clients
            .get(client_id)
            .map(|c| c.user_name.clone())
            .unwrap_or_else(|| "Anonymous".to_string()),
    };
    (host_name, payload_name)
}

fn build_room(client_id: &str, host_name: &str, payload: Option<&serde_json::Value>) -> Room {
    let room_id = uuid::Uuid::new_v4().to_string();
    let raw_start_pos = payload
        .and_then(|p| p.get("start_pos"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let start_pos = if is_valid_position(raw_start_pos) {
        raw_start_pos
    } else {
        0.0
    };
    let media_id = payload
        .and_then(|p| p.get("media_id"))
        .and_then(|v| v.as_str())
        .filter(|id| is_valid_media_id(id))
        .map(|v| v.to_string());
    let room_name = format!("{host_name}'s room");

    info!("Creating room room_id={room_id} client_id={client_id} name={room_name:?}");

    Room::new(
        room_id,
        client_id.to_string(),
        room_name,
        media_id,
        start_pos,
        now_ms(),
    )
}

pub(super) fn insert_and_notify(
    client_id: &str,
    mut room: Room,
    payload_name: &Option<String>,
    locked_clients: &mut std::collections::HashMap<String, crate::types::Client>,
    locked_rooms: &mut std::collections::HashMap<String, Room>,
) -> (Option<ClientSender>, WsMessage) {
    let room_id = room.room_id.clone();
    if let Some(client) = locked_clients.get(client_id) {
        if !client.user_id.is_empty() {
            room.admitted_users.insert(client.user_id.clone());
        }
        room.enter(client_id, &client.user_id);
    }
    locked_rooms.insert(room_id.clone(), room.clone());
    crate::metrics::metrics().room_created();
    if let Some(client) = locked_clients.get_mut(client_id) {
        client.room_id = Some(room_id.clone());
        if let Some(ref name) = payload_name {
            client.user_name = name.clone();
        }
    }
    (
        locked_clients.get(client_id).map(|c| c.sender.clone()),
        WsMessage {
            msg_type: ServerMessageType::RoomState,
            room: Some(room_id),
            client: Some(client_id.to_string()),
            payload: Some(serde_json::json!({
                "name": room.name,
                "host_id": room.host_id,
                "state": room.state,
                "state_server_ts": room.state_server_ts,
                "target_server_ts": null,
                "participant_count": 1,
                "media_id": room.media_id
            })),
            ts: now_ms(),
            server_ts: Some(now_ms()),
        },
    )
}

/// Why the server's room limits refuse `client_id` another room, if they do.
/// The room it hosts doesn't count: opening another one closes it.
pub(super) fn room_limit_reached(
    client_id: &str,
    state: &ServerState,
) -> Option<(ErrorCode, &'static str)> {
    let limits = state.limits;
    let others = || {
        state
            .rooms
            .values()
            .filter(|room| room.host_id != client_id)
    };
    if limits.rooms > 0 && others().count() >= limits.rooms {
        return Some((
            ErrorCode::RoomLimitReached,
            "The server has reached its limit of open rooms",
        ));
    }
    // Without a signed session everyone may share a user id.
    let account = state
        .clients
        .get(client_id)
        .filter(|client| client.session_expires_at.is_some() && !client.user_id.is_empty())?;
    let hosted = others().filter(|room| {
        let host = match &room.pending_host_reconnect {
            Some(pending) => Some(&pending.user_id),
            None => state.clients.get(&room.host_id).map(|host| &host.user_id),
        };
        host == Some(&account.user_id)
    });
    (limits.rooms_per_user > 0 && hosted.count() >= limits.rooms_per_user).then_some((
        ErrorCode::UserRoomLimitReached,
        "You have reached your limit of open rooms",
    ))
}

pub(in crate::ws) async fn handle_create_room(
    client_id: &str,
    parsed: &IncomingMessage,
    state: &SharedState,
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

    info!("Create room requested client_id={client_id}");
    let access = {
        let locked = state.read().await;
        if locked
            .clients
            .get(client_id)
            .is_some_and(|c| c.supports_room_access)
        {
            match parsed.payload.as_ref().and_then(|p| p.get("access")) {
                Some(value) => {
                    match serde_json::from_value::<crate::types::RoomAccess>(value.clone()) {
                        Ok(access) => access,
                        Err(_) => {
                            drop(locked);
                            send_error(
                                client_id,
                                state,
                                ErrorCode::InvalidAccessPayload,
                                "Invalid room access",
                            )
                            .await;
                            return;
                        }
                    }
                }
                None => Default::default(),
            }
        } else {
            Default::default()
        }
    };

    let payload_ref = parsed.payload.as_ref();
    {
        let mut state = state.write().await;
        if crate::room::reject_saving(client_id, parsed.room.as_deref(), &state) {
            return;
        }
        // Before leaving or closing anything: a refusal changes nothing.
        if let Some((code, message)) = room_limit_reached(client_id, &state) {
            let sender = state.clients.get(client_id).map(|c| c.sender.clone());
            let error = error_message(client_id, None, code, message);
            send_message(sender, &error, Some(client_id));
            return;
        }
        let should_leave_guest_room = state
            .clients
            .get(client_id)
            .and_then(|client| client.room_id.as_ref())
            .and_then(|room_id| state.rooms.get(room_id))
            .is_some_and(|room| room.host_id != client_id);
        let previous_leave = if should_leave_guest_room {
            let crate::types::ServerState { clients, rooms, .. } = &mut *state;
            handle_leave(client_id, clients, rooms)
        } else {
            None
        };
        let existing_room_id = state
            .rooms
            .values()
            .find(|room| room.host_id == client_id)
            .map(|room| room.room_id.clone());
        let closed = existing_room_id.and_then(|room_id| {
            close_room_in_state(&room_id, &mut state).map(|senders| (room_id, senders))
        });
        {
            let crate::types::ServerState { clients, rooms, .. } = &mut *state;
            crate::room::access::cancel(client_id, rooms, clients);
        }
        let (host_name, payload_name) = resolve_host_name(payload_ref, &state.clients, client_id);
        let mut room = build_room(client_id, &host_name, payload_ref);
        room.access = access;
        let crate::types::ServerState { clients, rooms, .. } = &mut *state;
        let (sender, room_msg) = insert_and_notify(client_id, room, &payload_name, clients, rooms);
        let participant_statuses = room_msg
            .room
            .as_ref()
            .and_then(|room_id| rooms.get(room_id))
            .map(|room| {
                (
                    participant_statuses_message(room),
                    participant_tracks_message(room),
                )
            });
        if let Some(notification) = previous_leave {
            send_leave_notification(&notification, "previous room leave");
        }
        if let Some((closed_room_id, closed_senders)) = closed {
            send_to_senders(
                &closed_senders,
                &WsMessage {
                    msg_type: ServerMessageType::RoomClosed,
                    room: Some(closed_room_id),
                    client: None,
                    payload: Some(serde_json::json!({ "reason": "Host started a new room" })),
                    ts: now_ms(),
                    server_ts: Some(now_ms()),
                },
                "room closed",
            );
        }
        send_message(sender.clone(), &room_msg, Some(client_id));
        let room = room_msg.room.as_ref().and_then(|id| rooms.get(id));
        if let Some(room) = room {
            crate::room::access::send_access(room, clients);
            crate::room::send_room_capabilities(room, clients);
            crate::room::send_room_permissions(room, clients, Some(client_id));
            crate::room::send_room_administrator(room, clients, Some(client_id));
            send_room_participant_list(room, clients);
        }
        if let Some((statuses, tracks)) = participant_statuses {
            send_message(sender.clone(), &statuses, Some(client_id));
            send_message(sender, &tracks, Some(client_id));
        }
        // The host's client fills the queue only once it has the room's.
        if let Some(room) = room {
            super::queue::send_queue_state(room, clients, Some(client_id));
            super::queue::send_queue_stop(room, clients, Some(client_id));
            crate::room::send_away(room, clients, Some(client_id), None);
        }
    }

    broadcast_room_list(state).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers;

    #[test]
    fn build_room_valid() {
        let room = build_room(
            "host-1",
            "Alice",
            Some(&serde_json::json!({
                "media_id": "550e8400e29b41d4a716446655440000",
                "start_pos": 42.5
            })),
        );
        assert_eq!(room.host_id, "host-1");
        assert_eq!(room.name, "Alice's room");
        assert_eq!(
            room.media_id,
            Some("550e8400e29b41d4a716446655440000".to_string())
        );
        assert!((room.state.position - 42.5).abs() < f64::EPSILON);
        assert_eq!(room.state.play_state, PlayState::Paused);
        assert!(room.clients.contains(&"host-1".to_string()));
        // Created paused: its first play counts down.
        assert!(room.countdown_pending);
        assert!(room.not_ready.is_empty());
    }

    #[test]
    fn build_room_no_media_id() {
        let room = build_room("host-1", "Bob", Some(&serde_json::json!({})));
        assert_eq!(room.media_id, None);
    }

    #[test]
    fn build_room_invalid_media_id() {
        let room = build_room(
            "host-1",
            "Bob",
            Some(&serde_json::json!({ "media_id": "not-valid-hex" })),
        );
        assert_eq!(room.media_id, None);
    }

    #[test]
    fn build_room_clamps_position() {
        let room = build_room(
            "host-1",
            "Bob",
            Some(&serde_json::json!({ "start_pos": -10.0 })),
        );
        assert!((room.state.position - 0.0).abs() < f64::EPSILON);

        let room2 = build_room(
            "host-1",
            "Bob",
            Some(&serde_json::json!({ "start_pos": 100000.0 })),
        );
        assert!((room2.state.position - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn resolve_host_name_from_payload() {
        let mut clients = std::collections::HashMap::new();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "Default", true);
        clients.insert("c1".to_string(), client);
        let (name, payload_name) = resolve_host_name(
            Some(&serde_json::json!({ "user_name": "Custom" })),
            &clients,
            "c1",
        );
        assert_eq!(name, "Custom");
        assert_eq!(payload_name, Some("Custom".to_string()));
    }

    #[test]
    fn resolve_host_name_from_client() {
        let mut clients = std::collections::HashMap::new();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "FromClient", true);
        clients.insert("c1".to_string(), client);
        let (name, payload_name) = resolve_host_name(Some(&serde_json::json!({})), &clients, "c1");
        assert_eq!(name, "FromClient");
        assert_eq!(payload_name, None);
    }

    #[tokio::test]
    async fn create_room_sends_the_host_its_participant_list() {
        for supports_moderation in [false, true] {
            let state = test_helpers::create_state();
            let (mut host, mut host_rx) = test_helpers::create_client_with_rx("u1", "Franco", true);
            host.supports_room_moderation = supports_moderation;
            host.supports_room_permissions = true;
            state.write().await.clients.insert("host".to_string(), host);
            let parsed = IncomingMessage {
                msg_type: crate::types::ClientMessageType::CreateRoom,
                room: None,
                client: Some("host".to_string()),
                payload: Some(serde_json::json!({})),
                ts: crate::utils::now_ms(),
                server_ts: None,
            };

            let rooms = crate::metrics::metrics().rooms();
            handle_create_room("host", &parsed, &state).await;
            assert_eq!(crate::metrics::metrics().rooms(), rooms + 1);

            assert_eq!(
                test_helpers::recv_msg(&mut host_rx).unwrap().msg_type,
                ServerMessageType::RoomState
            );
            let permissions = test_helpers::recv_msg(&mut host_rx).unwrap();
            assert_eq!(permissions.msg_type, ServerMessageType::RoomPermissions);
            assert_eq!(
                permissions.payload.unwrap(),
                serde_json::json!({
                    "seek": false, "change_media": false, "edit_queue": false
                })
            );
            let list = test_helpers::recv_msg(&mut host_rx).unwrap();
            assert_eq!(list.msg_type, ServerMessageType::ParticipantList);
            assert_eq!(
                list.payload.unwrap()["participants"],
                if supports_moderation {
                    serde_json::json!([{ "id": "host", "name": "Franco", "is_host": true }])
                } else {
                    serde_json::json!([{ "name": "Franco", "is_host": true }])
                }
            );
            let statuses = test_helpers::recv_msg(&mut host_rx).unwrap();
            assert_eq!(statuses.msg_type, ServerMessageType::ParticipantStatuses);
            assert_eq!(
                statuses.payload.unwrap()["statuses"],
                serde_json::json!([null])
            );
            let tracks = test_helpers::recv_msg(&mut host_rx).unwrap();
            assert_eq!(tracks.msg_type, ServerMessageType::ParticipantTracks);
            assert_eq!(tracks.payload.unwrap()["tracks"], serde_json::json!([null]));
        }
    }

    #[tokio::test]
    async fn create_room_sends_the_empty_queue_to_a_host_that_negotiated_it() {
        for supports_queue in [true, false] {
            let state = test_helpers::create_state();
            let (mut host, mut host_rx) = test_helpers::create_client_with_rx("u1", "Franco", true);
            host.supports_media_queue = supports_queue;
            host.supports_queue_stop = supports_queue;
            state.write().await.clients.insert("host".to_string(), host);
            let parsed = IncomingMessage {
                msg_type: crate::types::ClientMessageType::CreateRoom,
                room: None,
                client: Some("host".to_string()),
                payload: Some(serde_json::json!({})),
                ts: crate::utils::now_ms(),
                server_ts: None,
            };

            handle_create_room("host", &parsed, &state).await;

            let messages: Vec<_> =
                std::iter::from_fn(|| test_helpers::recv_msg(&mut host_rx)).collect();
            let queue = messages
                .iter()
                .position(|msg| msg.msg_type == ServerMessageType::QueueState);
            assert_eq!(queue.is_some(), supports_queue);
            if let Some(queue) = queue {
                assert_eq!(
                    messages[queue].payload.as_ref().unwrap()["items"],
                    serde_json::json!([])
                );
                let statuses = messages
                    .iter()
                    .position(|msg| msg.msg_type == ServerMessageType::ParticipantStatuses);
                assert!(statuses.unwrap() < queue);
            }
            let mark = messages
                .iter()
                .position(|msg| msg.msg_type == ServerMessageType::QueueStop);
            assert_eq!(mark.is_some(), supports_queue);
            if let Some(mark) = mark {
                assert!(queue.unwrap() < mark);
                assert_eq!(messages[mark].payload.as_ref().unwrap()["stop"], false);
            }
        }
    }

    #[tokio::test]
    async fn guest_creating_room_leaves_previous_room() {
        let state = test_helpers::create_state();
        let (mut host, mut host_rx) = test_helpers::create_client_with_rx("host", "Host", true);
        let (mut guest, mut guest_rx) = test_helpers::create_client_with_rx("guest", "Guest", true);
        host.room_id = Some("old-room".to_string());
        guest.room_id = Some("old-room".to_string());
        {
            let mut locked = state.write().await;
            locked.clients.insert("host".to_string(), host);
            locked.clients.insert("guest".to_string(), guest);
            let mut room = test_helpers::create_room("old-room", "host");
            room.clients.push("guest".to_string());
            locked.rooms.insert("old-room".to_string(), room);
        }
        let parsed = IncomingMessage {
            msg_type: crate::types::ClientMessageType::CreateRoom,
            room: None,
            client: Some("guest".to_string()),
            payload: Some(serde_json::json!({ "user_name": "Guest" })),
            ts: crate::utils::now_ms(),
            server_ts: None,
        };

        handle_create_room("guest", &parsed, &state).await;

        let locked = state.read().await;
        assert!(!locked.rooms["old-room"]
            .clients
            .contains(&"guest".to_string()));
        let new_room_id = locked.clients["guest"].room_id.as_ref().unwrap();
        let new_room = &locked.rooms[new_room_id];
        assert_eq!(new_room.host_id, "guest");
        assert_eq!(new_room.clients, vec!["guest".to_string()]);
        drop(locked);

        assert_eq!(
            test_helpers::recv_msg(&mut host_rx).unwrap().msg_type,
            ServerMessageType::ClientLeft
        );
        assert_eq!(
            test_helpers::recv_msg(&mut guest_rx).unwrap().msg_type,
            ServerMessageType::RoomState
        );
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;
    use crate::test_helpers;
    use crate::types::ClientMessageType;

    #[tokio::test]
    async fn create_access_is_strict_and_negotiated() {
        for (negotiated, payload, valid) in [
            (
                true,
                serde_json::json!({"approval": true, "unlisted": true}),
                true,
            ),
            (true, serde_json::json!({"approval": true}), false),
            (
                true,
                serde_json::json!({"approval": true, "unlisted": false, "extra": true}),
                false,
            ),
            (
                true,
                serde_json::json!({"approval": "yes", "unlisted": false}),
                false,
            ),
            (false, serde_json::json!({"approval": true}), true),
        ] {
            let state = test_helpers::create_state();
            let (mut client, mut rx) = test_helpers::create_client_with_rx("host", "Host", true);
            client.supports_room_access = negotiated;
            state
                .write()
                .await
                .clients
                .insert("host".to_string(), client);
            let request = IncomingMessage {
                msg_type: ClientMessageType::CreateRoom,
                room: None,
                client: None,
                payload: Some(serde_json::json!({"access": payload})),
                ts: 0,
                server_ts: None,
            };
            handle_create_room("host", &request, &state).await;
            let locked = state.read().await;
            assert_eq!(locked.rooms.len(), usize::from(valid));
            let first = test_helpers::recv_msg(&mut rx).unwrap();
            if valid {
                assert_eq!(first.msg_type, ServerMessageType::RoomState);
                let room = locked.rooms.values().next().unwrap();
                assert_eq!(room.access.approval, negotiated);
                assert_eq!(room.access.unlisted, negotiated);
                assert!(room.admitted_users.contains("host"));
                let messages: Vec<_> =
                    std::iter::from_fn(|| test_helpers::recv_msg(&mut rx)).collect();
                assert_eq!(
                    messages
                        .iter()
                        .any(|m| m.msg_type == ServerMessageType::RoomAccess),
                    negotiated
                );
                assert_eq!(
                    messages
                        .iter()
                        .any(|m| m.msg_type == ServerMessageType::JoinRequests),
                    negotiated
                );
            } else {
                assert_eq!(first.payload.unwrap()["code"], "INVALID_ACCESS_PAYLOAD");
            }
        }
    }

    #[tokio::test]
    async fn signed_client_room_is_named_after_the_token() {
        let state = test_helpers::create_state();
        let (mut client, _rx) = test_helpers::create_client_with_rx("u", "Guest", true);
        client.session_expires_at = Some(now_ms() / 1000 + 3600);
        state.write().await.clients.insert("c".to_string(), client);
        let message = IncomingMessage {
            msg_type: crate::types::ClientMessageType::CreateRoom,
            room: None,
            client: None,
            payload: Some(serde_json::json!({ "user_name": "Admin" })),
            ts: 0,
            server_ts: None,
        };
        handle_create_room("c", &message, &state).await;
        let locked = state.read().await;
        assert_eq!(locked.rooms.values().next().unwrap().name, "Guest's room");
        assert_eq!(locked.clients["c"].user_name, "Guest");
    }
}

#[cfg(test)]
mod limit_tests {
    use super::super::join::handle_join_room;
    use super::*;
    use crate::limits::RoomLimits;
    use crate::test_helpers;
    use crate::types::{ClientMessageType, PendingHostReconnect};
    use std::sync::Arc;
    use tokio::sync::mpsc::Receiver;

    type Messages = Receiver<crate::messaging::OutboundMessage>;

    async fn connect(state: &SharedState, id: &str, user: &str) -> Messages {
        let (mut client, rx) = test_helpers::create_client_with_rx(user, user, true);
        client.session_expires_at = Some(u64::MAX / 1000);
        client.supports_host_transfer = true;
        state.write().await.clients.insert(id.to_string(), client);
        rx
    }

    async fn limited(limits: RoomLimits) -> SharedState {
        let state = test_helpers::create_state();
        state.write().await.limits = limits;
        state
    }

    fn message(msg_type: ClientMessageType, room: Option<&str>) -> IncomingMessage {
        IncomingMessage {
            msg_type,
            room: room.map(str::to_string),
            client: None,
            payload: Some(serde_json::json!({})),
            ts: 0,
            server_ts: None,
        }
    }

    async fn create(state: &SharedState, id: &str) {
        handle_create_room(id, &message(ClientMessageType::CreateRoom, None), state).await;
    }

    async fn join(state: &SharedState, id: &str, room: &str) {
        let config = Arc::new(crate::auth::JwtConfig {
            secret: String::new(),
            audience: "test".to_string(),
            issuer: "test".to_string(),
            enabled: false,
        });
        let request = message(ClientMessageType::JoinRoom, Some(room));
        handle_join_room(id, &request, state, &config).await;
    }

    fn error_code(rx: &mut Messages) -> Option<String> {
        std::iter::from_fn(|| test_helpers::recv_msg(rx))
            .find(|msg| msg.msg_type == ServerMessageType::Error)
            .map(|msg| msg.payload.unwrap()["code"].as_str().unwrap().to_string())
    }

    async fn room_of(state: &SharedState, id: &str) -> Option<String> {
        state.read().await.clients[id].room_id.clone()
    }

    #[tokio::test]
    async fn the_participant_limit_refuses_the_next_person_but_not_the_returning_host() {
        let state = limited(RoomLimits {
            participants_per_room: 2,
            ..Default::default()
        })
        .await;
        let _host = connect(&state, "host", "ana").await;
        let _guest = connect(&state, "guest", "bea").await;
        let mut third = connect(&state, "third", "cris").await;
        create(&state, "host").await;
        let room = room_of(&state, "host").await.unwrap();
        join(&state, "guest", &room).await;
        join(&state, "third", &room).await;
        assert_eq!(error_code(&mut third).as_deref(), Some("ROOM_FULL"));

        // The host drops: its place is held, and it takes it back.
        {
            let mut locked = state.write().await;
            let held = locked.rooms.get_mut(&room).unwrap();
            held.clients.retain(|id| id != "host");
            held.pending_host_reconnect = Some(PendingHostReconnect {
                user_id: "ana".into(),
                user_name: "ana".into(),
                generation: 1,
            });
        }
        let mut back = connect(&state, "back", "ana").await;
        join(&state, "back", &room).await;
        assert_eq!(error_code(&mut back), None);
        assert_eq!(state.read().await.rooms[&room].host_id, "back");
    }

    #[tokio::test]
    async fn a_full_server_refuses_a_new_room_and_changes_nothing() {
        let state = limited(RoomLimits {
            rooms: 2,
            ..Default::default()
        })
        .await;
        let _a = connect(&state, "a", "ana").await;
        let _b = connect(&state, "b", "bea").await;
        let mut guest = connect(&state, "guest", "cris").await;
        create(&state, "a").await;
        create(&state, "b").await;
        let room = room_of(&state, "a").await.unwrap();
        join(&state, "guest", &room).await;
        while test_helpers::recv_msg(&mut guest).is_some() {}

        create(&state, "guest").await;

        let refusal = test_helpers::recv_msg(&mut guest).unwrap();
        let payload = refusal.payload.unwrap();
        assert_eq!(payload["code"], "ROOM_LIMIT_REACHED");
        assert_eq!(
            payload["message"],
            "The server has reached its limit of open rooms"
        );
        assert!(test_helpers::recv_msg(&mut guest).is_none());
        let locked = state.read().await;
        assert_eq!(locked.rooms.len(), 2);
        assert_eq!(locked.clients["guest"].room_id.as_ref(), Some(&room));
        assert!(locked.rooms[&room].clients.contains(&"guest".to_string()));
    }

    #[tokio::test]
    async fn a_host_replaces_its_room_on_a_full_server() {
        let state = limited(RoomLimits {
            rooms: 1,
            rooms_per_user: 1,
            ..Default::default()
        })
        .await;
        let mut a = connect(&state, "a", "ana").await;
        create(&state, "a").await;
        let first = room_of(&state, "a").await.unwrap();

        create(&state, "a").await;

        assert_eq!(error_code(&mut a), None);
        assert_ne!(room_of(&state, "a").await.unwrap(), first);
        assert_eq!(state.read().await.rooms.len(), 1);
    }

    #[tokio::test]
    async fn an_account_at_its_limit_cannot_open_another_room() {
        let state = limited(RoomLimits {
            rooms_per_user: 1,
            ..Default::default()
        })
        .await;
        let _first = connect(&state, "tab-1", "ana").await;
        let mut second = connect(&state, "tab-2", "ana").await;
        let mut other = connect(&state, "b", "bea").await;
        create(&state, "tab-1").await;

        create(&state, "tab-2").await;
        let payload = std::iter::from_fn(|| test_helpers::recv_msg(&mut second))
            .find(|msg| msg.msg_type == ServerMessageType::Error)
            .unwrap()
            .payload
            .unwrap();
        assert_eq!(payload["code"], "USER_ROOM_LIMIT_REACHED");
        assert_eq!(
            payload["message"],
            "You have reached your limit of open rooms"
        );
        create(&state, "b").await;
        assert_eq!(error_code(&mut other), None);
        assert_eq!(state.read().await.rooms.len(), 2);
    }

    #[tokio::test]
    async fn a_room_waiting_for_its_host_counts_for_that_account() {
        let state = limited(RoomLimits {
            rooms_per_user: 1,
            ..Default::default()
        })
        .await;
        let mut again = connect(&state, "again", "ana").await;
        {
            let mut locked = state.write().await;
            let mut room = test_helpers::create_room("held", "gone");
            room.clients.clear();
            room.pending_host_reconnect = Some(PendingHostReconnect {
                user_id: "ana".into(),
                user_name: "ana".into(),
                generation: 1,
            });
            locked.rooms.insert("held".into(), room);
        }

        create(&state, "again").await;

        assert_eq!(
            error_code(&mut again).as_deref(),
            Some("USER_ROOM_LIMIT_REACHED")
        );
    }

    #[tokio::test]
    async fn without_a_signed_session_there_is_no_limit_per_user() {
        let state = limited(RoomLimits {
            rooms_per_user: 1,
            ..Default::default()
        })
        .await;
        let _first = connect(&state, "a", "ana").await;
        let mut second = connect(&state, "b", "ana").await;
        for client in state.write().await.clients.values_mut() {
            client.session_expires_at = None;
        }
        create(&state, "a").await;
        create(&state, "b").await;
        assert_eq!(error_code(&mut second), None);
        assert_eq!(state.read().await.rooms.len(), 2);
    }
}
