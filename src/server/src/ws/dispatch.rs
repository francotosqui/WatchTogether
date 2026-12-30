use super::constants::MAX_MESSAGE_SIZE;
use super::handlers::{
    handle_auth, handle_chat_message, handle_chat_typing, handle_client_log, handle_close_room,
    handle_create_room, handle_direct_invites, handle_join_room, handle_leave_room,
    handle_participant_status, handle_participant_tracks, handle_ping, handle_playback,
    handle_queue, handle_queue_suggestions, handle_readiness, handle_ready,
    handle_remove_participant, handle_set_away, handle_set_room_administrator,
    handle_set_room_permissions, handle_start_now, handle_unknown, replace_previous_connections,
};
use crate::auth::JwtConfig;
use crate::messaging::{send_room_list, send_to_client};
use crate::metrics::{metrics, CloseReason, InvalidMessage, RateLimitScope};
use crate::types::{ClientMessageType, IncomingMessage, ServerMessageType, SharedState, WsMessage};
use crate::utils::now_ms;
use log::{debug, warn};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

fn update_rate_limit(client: &mut crate::types::Client, now: Instant) -> bool {
    use super::constants::{RATE_LIMIT_MESSAGES, RATE_LIMIT_WINDOW_MS};

    if crate::utils::elapsed_saturating(now, client.last_reset)
        > Duration::from_millis(RATE_LIMIT_WINDOW_MS)
    {
        client.message_count = 0;
        client.last_reset = now;
    }
    client.message_count += 1;
    client.message_count > RATE_LIMIT_MESSAGES
}

/// Counts a received frame against the client's rate limit and, unless it is
/// a control frame of a client that answers the application heartbeat, as a
/// sign of life.
pub(super) async fn check_rate_limit(
    client_id: &str,
    control_frame: bool,
    state: &SharedState,
) -> bool {
    let mut state = state.write().await;
    if let Some(client) = state.clients.get_mut(client_id) {
        let now = Instant::now();
        if !control_frame || !client.supports_app_heartbeat {
            client.last_seen = now;
        }
        return update_rate_limit(client, now);
    }
    false
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(super) enum ErrorCode {
    AuthenticationRequired,
    AuthenticationFailed,
    AuthenticationExpired,
    AuthenticationTimeout,
    ProtocolVersionUnsupported,
    RateLimited,
    MessageTooLarge,
    UnsupportedMessageFormat,
    InvalidJson,
    UnknownMessageType,
    RoomIdRequired,
    RoomNotFound,
    RoomFull,
    NotRoomMember,
    HostPermissionRequired,
    InvalidPlaybackPayload,
    NotInRoom,
    InvalidReady,
    InvalidChatPayload,
    ChatMessageEmpty,
    ChatMessageTooLong,
    InvalidQueuePayload,
    InvalidAwayPayload,
    InvalidModerationPayload,
    ParticipantNotFound,
    InvalidModerationTarget,
    BlockedFromRoom,
    InvalidAccessPayload,
    RoomApprovalRequired,
    InvalidPermissionsPayload,
    InvalidAdministratorPayload,
    AdministratorAlreadyAssigned,
    InvalidSavedSessionPayload,
    SavedSessionUnavailable,
    SavedSessionNotFound,
    SavedSessionCapacity,
    SavedSessionBusy,
    SavedSessionPermissionRequired,
    SavedSessionAlreadyInRoom,
    RoomSaveInProgress,
    AdminPermissionRequired,
    AdminConnectionRestricted,
    RoomLimitReached,
    UserRoomLimitReached,
    InvalidInvitePayload,
    UserNotInvitable,
    InviteTooSoon,
    InviteExpired,
}

pub(super) fn error_message(
    client_id: &str,
    room: Option<String>,
    code: ErrorCode,
    message: &str,
) -> WsMessage {
    WsMessage {
        msg_type: ServerMessageType::Error,
        room,
        client: Some(client_id.to_string()),
        payload: Some(serde_json::json!({ "code": code, "message": message })),
        ts: now_ms(),
        server_ts: Some(now_ms()),
    }
}

pub(super) async fn send_error(
    client_id: &str,
    state: &SharedState,
    code: ErrorCode,
    message: &str,
) {
    send_to_client(
        client_id,
        state,
        &error_message(client_id, None, code, message),
    )
    .await;
}

pub(super) async fn close_with_policy(
    client_id: &str,
    state: &SharedState,
    reason: &'static str,
) -> bool {
    let state = state.read().await;
    let sender = state
        .clients
        .get(client_id)
        .map(|client| client.sender.clone());
    drop(state);
    if let Some(sender) = sender {
        let close =
            warp::ws::Message::close_with(super::constants::POLICY_VIOLATION_CLOSE_CODE, reason);
        return matches!(
            tokio::time::timeout(
                std::time::Duration::from_millis(super::constants::CLOSE_ENQUEUE_TIMEOUT_MS),
                sender.send(Ok(close)),
            )
            .await,
            Ok(Ok(()))
        );
    }
    false
}

pub(super) async fn is_authenticated(client_id: &str, state: &SharedState) -> bool {
    let state = state.read().await;
    state
        .clients
        .get(client_id)
        .map(|client| authentication_is_valid(client, now_ms()))
        .unwrap_or(false)
}

fn authentication_is_valid(client: &crate::types::Client, now_ms: u64) -> bool {
    client.authenticated
        && client
            .session_expires_at
            .is_none_or(|expiration| expiration.saturating_mul(1000) > now_ms)
}

async fn is_admin_connection(client_id: &str, state: &SharedState) -> bool {
    let state = state.read().await;
    state
        .clients
        .get(client_id)
        .is_some_and(|client| client.admin && client.authenticated)
}

async fn has_expired_session(client_id: &str, state: &SharedState) -> bool {
    let state = state.read().await;
    state.clients.get(client_id).is_some_and(|client| {
        client.authenticated
            && client
                .session_expires_at
                .is_some_and(|expiration| expiration.saturating_mul(1000) <= now_ms())
    })
}

async fn handle_list_rooms(client_id: &str, state: &SharedState) {
    if is_authenticated(client_id, state).await {
        send_room_list(client_id, state).await;
    } else {
        send_error(
            client_id,
            state,
            ErrorCode::AuthenticationRequired,
            "Authentication required",
        )
        .await;
    }
}

pub(super) async fn client_msg(
    client_id: &str,
    msg: warp::ws::Message,
    state: &SharedState,
    jwt_config: &Arc<JwtConfig>,
    tasks: &crate::tasks::AppTasks,
) -> bool {
    let control_frame = msg.is_ping() || msg.is_pong();
    if check_rate_limit(client_id, control_frame, state).await {
        warn!("Rate limited client_id={client_id}");
        metrics().rate_limited(RateLimitScope::Messages);
        metrics().connection_closed(CloseReason::RateLimited);
        send_error(
            client_id,
            state,
            ErrorCode::RateLimited,
            "Rate limit exceeded",
        )
        .await;
        close_with_policy(client_id, state, "Rate limit exceeded").await;
        return true;
    }

    if control_frame {
        // Protocol-level control frames are not application messages. Browsers
        // answer the server's ping with a pong, whose liveness the rate limit
        // bookkeeping above already settled, instead of being reported as an
        // unsupported format.
        return false;
    }

    if msg.as_bytes().len() > MAX_MESSAGE_SIZE {
        warn!(
            "Message too large client_id={} bytes={}",
            client_id,
            msg.as_bytes().len()
        );
        metrics().invalid_message(InvalidMessage::TooLarge);
        send_error(
            client_id,
            state,
            ErrorCode::MessageTooLarge,
            "Message too large",
        )
        .await;
        return false;
    }

    if msg.is_close() {
        debug!("Client requested WebSocket close client_id={client_id}");
        metrics().connection_closed(CloseReason::ClientClosed);
        return true;
    }

    if !msg.is_text() {
        warn!("Unsupported WebSocket message format client_id={client_id}");
        metrics().invalid_message(InvalidMessage::UnsupportedFormat);
        send_error(
            client_id,
            state,
            ErrorCode::UnsupportedMessageFormat,
            "Only text WebSocket messages are supported",
        )
        .await;
        return false;
    }
    let msg_str = msg.to_str().expect("text message has UTF-8 content");

    let parsed: IncomingMessage = match serde_json::from_str(msg_str) {
        Ok(v) => v,
        Err(e) => {
            warn!(
                "JSON parse error client_id={client_id} error={:?}",
                e.to_string()
            );
            metrics().invalid_message(InvalidMessage::InvalidJson);
            send_error(
                client_id,
                state,
                ErrorCode::InvalidJson,
                "Invalid message format",
            )
            .await;
            return false;
        }
    };

    debug!(
        "Message received client_id={client_id} type={}",
        parsed.msg_type.as_str()
    );
    metrics().message_received(parsed.msg_type.as_str());

    if parsed.msg_type != ClientMessageType::Auth && has_expired_session(client_id, state).await {
        warn!("Authenticated session expired client_id={client_id}");
        send_error(
            client_id,
            state,
            ErrorCode::AuthenticationExpired,
            "Authentication expired",
        )
        .await;
        close_with_policy(client_id, state, "Authentication expired").await;
        metrics().connection_closed(CloseReason::AuthenticationExpired);
        return true;
    }

    let admin = is_admin_connection(client_id, state).await;
    if admin
        && !matches!(
            parsed.msg_type,
            ClientMessageType::Auth | ClientMessageType::Ping | ClientMessageType::AdminCloseRoom
        )
    {
        send_error(
            client_id,
            state,
            ErrorCode::AdminConnectionRestricted,
            "Administrator connections can only close rooms",
        )
        .await;
        return false;
    }
    if !admin && parsed.msg_type == ClientMessageType::AdminCloseRoom {
        send_error(
            client_id,
            state,
            ErrorCode::AdminPermissionRequired,
            "Administrator permission required",
        )
        .await;
        return false;
    }

    match parsed.msg_type {
        ClientMessageType::AdminCloseRoom => {
            super::handlers::handle_admin_close_room(client_id, &parsed, state).await
        }
        ClientMessageType::Auth => handle_auth(client_id, &parsed, state, jwt_config).await,
        ClientMessageType::ListRooms => handle_list_rooms(client_id, state).await,
        ClientMessageType::CreateRoom => handle_create_room(client_id, &parsed, state).await,
        ClientMessageType::JoinRoom => {
            replace_previous_connections(client_id, &parsed, state, jwt_config, tasks).await;
            handle_join_room(client_id, &parsed, state, jwt_config).await
        }
        ClientMessageType::Ready => handle_ready(client_id, &parsed, state).await,
        ClientMessageType::LeaveRoom => {
            handle_leave_room(client_id, parsed.room.as_deref(), state).await
        }
        ClientMessageType::RemoveParticipant => {
            handle_remove_participant(client_id, &parsed, state).await
        }
        ClientMessageType::CloseRoom => handle_close_room(client_id, state).await,
        ClientMessageType::PlayerEvent | ClientMessageType::StateUpdate => {
            handle_playback(client_id, parsed, state, tasks).await
        }
        ClientMessageType::Ping => handle_ping(client_id, &parsed, state).await,
        // Receiving it already refreshed the client's liveness.
        ClientMessageType::Heartbeat => {}
        ClientMessageType::ClientLog => handle_client_log(client_id, &parsed),
        ClientMessageType::ChatMessage => handle_chat_message(client_id, &parsed, state).await,
        ClientMessageType::ChatTyping => handle_chat_typing(client_id, &parsed, state).await,
        ClientMessageType::ParticipantStatus => {
            handle_participant_status(client_id, &parsed, state).await
        }
        ClientMessageType::ParticipantTracks => {
            handle_participant_tracks(client_id, &parsed, state).await
        }
        ClientMessageType::QueueAdd
        | ClientMessageType::QueueRemove
        | ClientMessageType::QueueMove
        | ClientMessageType::QueueAdvance
        | ClientMessageType::QueueCountdown
        | ClientMessageType::SetQueueStop => handle_queue(client_id, &parsed, state, tasks).await,
        ClientMessageType::SetRoomPermissions => {
            handle_set_room_permissions(client_id, &parsed, state).await
        }
        ClientMessageType::ListSavedSessions
        | ClientMessageType::SaveRoomSession
        | ClientMessageType::ResumeSavedSession
        | ClientMessageType::DiscardSavedSession => {
            super::handlers::saved_sessions::handle_saved_sessions(client_id, &parsed, state, tasks)
                .await
        }
        ClientMessageType::SetRoomAdministrator => {
            handle_set_room_administrator(client_id, &parsed, state).await
        }
        ClientMessageType::QueueSuggest
        | ClientMessageType::QueueDismiss
        | ClientMessageType::QueueAvailability => {
            handle_queue_suggestions(client_id, &parsed, state).await
        }
        ClientMessageType::SetAway => handle_set_away(client_id, &parsed, state, tasks).await,
        ClientMessageType::Readiness => handle_readiness(client_id, &parsed, state).await,
        ClientMessageType::SetRoomAccess
        | ClientMessageType::CancelJoin
        | ClientMessageType::AnswerJoin => {
            super::handlers::access::handle_access(client_id, &parsed, state, jwt_config).await;
        }
        ClientMessageType::StartNow => handle_start_now(client_id, &parsed, state).await,
        ClientMessageType::SetDoNotDisturb
        | ClientMessageType::ListInvitable
        | ClientMessageType::InviteUser
        | ClientMessageType::AnswerInvite => handle_direct_invites(client_id, &parsed, state).await,
        ClientMessageType::Unknown => handle_unknown(client_id, state).await,
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers;

    fn insecure_jwt_config() -> Arc<JwtConfig> {
        Arc::new(JwtConfig {
            secret: String::new(),
            audience: "test".to_string(),
            issuer: "test".to_string(),
            enabled: false,
        })
    }

    fn assert_error_code(message: &WsMessage, code: &str) {
        assert_eq!(message.msg_type, ServerMessageType::Error);
        assert_eq!(message.payload.as_ref().unwrap()["code"], code);
        assert!(message.payload.as_ref().unwrap()["message"].is_string());
    }

    #[tokio::test(start_paused = true)]
    async fn queued_unauthenticated_pongs_have_a_small_byte_footprint() {
        let state = test_helpers::create_state();
        let (client, mut rx) = test_helpers::create_client_with_rx("", "", false);
        state
            .write()
            .await
            .clients
            .insert("peer".to_string(), client);
        let config = Arc::new(JwtConfig {
            secret: String::new(),
            audience: "test".to_string(),
            issuer: "test".to_string(),
            enabled: true,
        });
        let tasks = crate::tasks::AppTasks::new();
        let ping = serde_json::json!({
            "type": "ping", "payload": { "client_ts": 1678900000000_u64,
                "padding": "x".repeat(60 * 1024) }, "ts": 0
        })
        .to_string();
        assert!(ping.len() < MAX_MESSAGE_SIZE);
        // No receiver drains the queue. Pace below 30/s, within the default
        // ten-second authentication window, without a real network or RSS test.
        for _ in 0..100 {
            tokio::time::advance(Duration::from_millis(35)).await;
            assert!(
                !client_msg(
                    "peer",
                    warp::ws::Message::text(ping.clone()),
                    &state,
                    &config,
                    &tasks,
                )
                .await
            );
        }
        let mut count = 0;
        let mut bytes = 0;
        while let Ok(message) = rx.try_recv() {
            let message = message.unwrap();
            let pong: serde_json::Value = serde_json::from_str(message.to_str().unwrap()).unwrap();
            assert_eq!(pong["type"], "pong");
            bytes += message.as_bytes().len();
            count += 1;
        }
        assert_eq!(count, 100);
        assert!(bytes <= 25_600, "queued pongs retained {bytes} bytes");
    }

    #[tokio::test]
    async fn admin_connections_may_only_close_rooms() {
        let state = test_helpers::create_state();
        let (mut admin, mut rx) = test_helpers::create_client_with_rx("u-admin", "Admin", true);
        admin.admin = true;
        state
            .write()
            .await
            .clients
            .insert("admin".to_string(), admin);
        let create = serde_json::json!({ "type": "create_room", "payload": {}, "ts": 0 });

        client_msg(
            "admin",
            warp::ws::Message::text(create.to_string()),
            &state,
            &insecure_jwt_config(),
            &crate::tasks::AppTasks::new(),
        )
        .await;

        assert_error_code(
            &test_helpers::recv_msg(&mut rx).unwrap(),
            "ADMIN_CONNECTION_RESTRICTED",
        );
        assert!(state.read().await.rooms.is_empty());
    }

    #[tokio::test]
    async fn session_clients_may_not_close_rooms_as_admin() {
        let state = test_helpers::create_state();
        let (client, mut rx) = test_helpers::create_client_with_rx("u-user", "User", true);
        {
            let mut locked = state.write().await;
            locked.clients.insert("user".to_string(), client);
            locked
                .rooms
                .insert("r1".to_string(), test_helpers::create_room("r1", "other"));
        }
        let close = serde_json::json!({
            "type": "admin_close_room", "payload": { "room_id": "r1" }, "ts": 0
        });

        client_msg(
            "user",
            warp::ws::Message::text(close.to_string()),
            &state,
            &insecure_jwt_config(),
            &crate::tasks::AppTasks::new(),
        )
        .await;

        assert_error_code(
            &test_helpers::recv_msg(&mut rx).unwrap(),
            "ADMIN_PERMISSION_REQUIRED",
        );
        assert!(state.read().await.rooms.contains_key("r1"));
    }

    #[tokio::test]
    async fn stale_leave_after_cancelled_admission_preserves_the_new_room() {
        let state = test_helpers::create_state();
        let (mut client, mut rx) = test_helpers::create_client_with_rx("user", "Host", true);
        client.room_id = Some("created".to_string());
        {
            let mut locked = state.write().await;
            locked.clients.insert("peer".to_string(), client);
            locked.rooms.insert(
                "created".to_string(),
                test_helpers::create_room("created", "peer"),
            );
        }
        let tasks = crate::tasks::AppTasks::new();
        let config = insecure_jwt_config();
        let leave = serde_json::json!({
            "type": "leave_room", "room": "cancelled", "payload": {}, "ts": 0
        });
        client_msg(
            "peer",
            warp::ws::Message::text(leave.to_string()),
            &state,
            &config,
            &tasks,
        )
        .await;

        let locked = state.read().await;
        assert_eq!(locked.clients["peer"].room_id.as_deref(), Some("created"));
        assert_eq!(locked.rooms["created"].clients, vec!["peer"]);
        assert!(test_helpers::recv_msg(&mut rx).is_none());
    }

    #[tokio::test]
    async fn matching_and_unspecified_leaves_still_leave_the_current_room() {
        for room in [Some("created"), None] {
            let state = test_helpers::create_state();
            let (mut client, _rx) = test_helpers::create_client_with_rx("user", "Host", true);
            client.room_id = Some("created".to_string());
            {
                let mut locked = state.write().await;
                locked.clients.insert("peer".to_string(), client);
                locked.rooms.insert(
                    "created".to_string(),
                    test_helpers::create_room("created", "peer"),
                );
            }
            let tasks = crate::tasks::AppTasks::new();
            let config = insecure_jwt_config();
            let leave = serde_json::json!({
                "type": "leave_room", "room": room, "payload": {}, "ts": 0
            });
            client_msg(
                "peer",
                warp::ws::Message::text(leave.to_string()),
                &state,
                &config,
                &tasks,
            )
            .await;

            let locked = state.read().await;
            assert!(locked.clients["peer"].room_id.is_none());
            assert!(!locked.rooms.contains_key("created"));
        }
    }

    #[test]
    fn error_message_has_stable_serialized_payload() {
        let message = error_message(
            "client",
            Some("room".to_string()),
            ErrorCode::InvalidPlaybackPayload,
            "Invalid playback payload",
        );
        let serialized = serde_json::to_value(message).unwrap();

        assert_eq!(serialized["type"], "error");
        assert_eq!(serialized["room"], "room");
        assert_eq!(serialized["client"], "client");
        assert_eq!(
            serialized["payload"],
            serde_json::json!({
                "code": "INVALID_PLAYBACK_PAYLOAD",
                "message": "Invalid playback payload"
            })
        );
    }

    #[test]
    fn every_error_code_serializes_as_screaming_snake_case() {
        let cases = [
            (ErrorCode::AuthenticationRequired, "AUTHENTICATION_REQUIRED"),
            (ErrorCode::AuthenticationFailed, "AUTHENTICATION_FAILED"),
            (ErrorCode::AuthenticationExpired, "AUTHENTICATION_EXPIRED"),
            (ErrorCode::AuthenticationTimeout, "AUTHENTICATION_TIMEOUT"),
            (
                ErrorCode::ProtocolVersionUnsupported,
                "PROTOCOL_VERSION_UNSUPPORTED",
            ),
            (ErrorCode::RateLimited, "RATE_LIMITED"),
            (ErrorCode::MessageTooLarge, "MESSAGE_TOO_LARGE"),
            (
                ErrorCode::UnsupportedMessageFormat,
                "UNSUPPORTED_MESSAGE_FORMAT",
            ),
            (ErrorCode::InvalidJson, "INVALID_JSON"),
            (ErrorCode::UnknownMessageType, "UNKNOWN_MESSAGE_TYPE"),
            (ErrorCode::RoomIdRequired, "ROOM_ID_REQUIRED"),
            (ErrorCode::RoomNotFound, "ROOM_NOT_FOUND"),
            (ErrorCode::RoomFull, "ROOM_FULL"),
            (ErrorCode::NotRoomMember, "NOT_ROOM_MEMBER"),
            (
                ErrorCode::HostPermissionRequired,
                "HOST_PERMISSION_REQUIRED",
            ),
            (
                ErrorCode::InvalidPlaybackPayload,
                "INVALID_PLAYBACK_PAYLOAD",
            ),
            (ErrorCode::NotInRoom, "NOT_IN_ROOM"),
            (ErrorCode::InvalidReady, "INVALID_READY"),
            (ErrorCode::InvalidChatPayload, "INVALID_CHAT_PAYLOAD"),
            (ErrorCode::ChatMessageEmpty, "CHAT_MESSAGE_EMPTY"),
            (ErrorCode::ChatMessageTooLong, "CHAT_MESSAGE_TOO_LONG"),
            (ErrorCode::InvalidQueuePayload, "INVALID_QUEUE_PAYLOAD"),
            (ErrorCode::InvalidAwayPayload, "INVALID_AWAY_PAYLOAD"),
            (
                ErrorCode::InvalidModerationPayload,
                "INVALID_MODERATION_PAYLOAD",
            ),
            (ErrorCode::ParticipantNotFound, "PARTICIPANT_NOT_FOUND"),
            (
                ErrorCode::InvalidModerationTarget,
                "INVALID_MODERATION_TARGET",
            ),
            (ErrorCode::BlockedFromRoom, "BLOCKED_FROM_ROOM"),
            (ErrorCode::InvalidAccessPayload, "INVALID_ACCESS_PAYLOAD"),
            (ErrorCode::RoomApprovalRequired, "ROOM_APPROVAL_REQUIRED"),
            (
                ErrorCode::InvalidPermissionsPayload,
                "INVALID_PERMISSIONS_PAYLOAD",
            ),
            (
                ErrorCode::InvalidAdministratorPayload,
                "INVALID_ADMINISTRATOR_PAYLOAD",
            ),
            (
                ErrorCode::AdministratorAlreadyAssigned,
                "ADMINISTRATOR_ALREADY_ASSIGNED",
            ),
            (
                ErrorCode::InvalidSavedSessionPayload,
                "INVALID_SAVED_SESSION_PAYLOAD",
            ),
            (
                ErrorCode::SavedSessionUnavailable,
                "SAVED_SESSION_UNAVAILABLE",
            ),
            (ErrorCode::SavedSessionNotFound, "SAVED_SESSION_NOT_FOUND"),
            (ErrorCode::SavedSessionCapacity, "SAVED_SESSION_CAPACITY"),
            (ErrorCode::SavedSessionBusy, "SAVED_SESSION_BUSY"),
            (
                ErrorCode::SavedSessionPermissionRequired,
                "SAVED_SESSION_PERMISSION_REQUIRED",
            ),
            (
                ErrorCode::SavedSessionAlreadyInRoom,
                "SAVED_SESSION_ALREADY_IN_ROOM",
            ),
            (ErrorCode::RoomSaveInProgress, "ROOM_SAVE_IN_PROGRESS"),
            (
                ErrorCode::AdminPermissionRequired,
                "ADMIN_PERMISSION_REQUIRED",
            ),
            (
                ErrorCode::AdminConnectionRestricted,
                "ADMIN_CONNECTION_RESTRICTED",
            ),
            (ErrorCode::RoomLimitReached, "ROOM_LIMIT_REACHED"),
            (ErrorCode::UserRoomLimitReached, "USER_ROOM_LIMIT_REACHED"),
            (ErrorCode::InvalidInvitePayload, "INVALID_INVITE_PAYLOAD"),
            (ErrorCode::UserNotInvitable, "USER_NOT_INVITABLE"),
            (ErrorCode::InviteTooSoon, "INVITE_TOO_SOON"),
            (ErrorCode::InviteExpired, "INVITE_EXPIRED"),
        ];
        for (code, expected) in cases {
            assert_eq!(serde_json::to_value(code).unwrap(), expected);
        }
        // Every code has its own series in /metrics, plus `other`.
        let listed: Vec<&str> = cases.iter().map(|(_, name)| *name).collect();
        assert_eq!(
            &crate::metrics::ERROR_CODES[..crate::metrics::ERROR_CODES.len() - 1],
            &listed[..]
        );
    }

    #[tokio::test]
    async fn dispatches_set_room_permissions() {
        let state = test_helpers::create_state();
        let (mut host, mut host_rx) = test_helpers::create_client_with_rx("host", "Host", true);
        host.room_id = Some("room".to_string());
        host.supports_room_permissions = true;
        {
            let mut locked = state.write().await;
            locked.clients.insert("host".to_string(), host);
            locked.rooms.insert(
                "room".to_string(),
                test_helpers::create_room("room", "host"),
            );
        }
        let message = warp::ws::Message::text(
            serde_json::json!({
                "type": "set_room_permissions",
                "payload": {
                    "seek": true,
                    "change_media": false,
                    "edit_queue": false
                },
                "ts": 0
            })
            .to_string(),
        );

        assert!(
            !client_msg(
                "host",
                message,
                &state,
                &insecure_jwt_config(),
                &crate::tasks::AppTasks::new(),
            )
            .await
        );

        assert!(state.read().await.rooms["room"].permissions.seek);
        assert_eq!(
            test_helpers::recv_msg(&mut host_rx).unwrap().msg_type,
            ServerMessageType::RoomPermissions
        );
    }

    #[tokio::test]
    async fn check_rate_limit_under() {
        let state = test_helpers::create_state();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        state.write().await.clients.insert("c1".to_string(), client);
        let limited = check_rate_limit("c1", false, &state).await;
        assert!(!limited);
    }

    #[tokio::test]
    async fn check_rate_limit_at_limit() {
        use super::super::constants::RATE_LIMIT_MESSAGES;
        let state = test_helpers::create_state();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        state.write().await.clients.insert("c1".to_string(), client);
        for _ in 0..RATE_LIMIT_MESSAGES {
            check_rate_limit("c1", false, &state).await;
        }
        // Next message should be rate limited
        let limited = check_rate_limit("c1", false, &state).await;
        assert!(limited);
    }

    #[test]
    fn rate_window_uses_monotonic_progress_when_wall_clock_recedes() {
        let (mut client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        let start = Instant::now();
        client.last_reset = start;
        client.message_count = super::super::constants::RATE_LIMIT_MESSAGES;
        let wall_before = 10_000_u64;
        let wall_after = 9_000_u64;

        assert!(wall_after < wall_before);
        assert!(!update_rate_limit(
            &mut client,
            start + Duration::from_millis(super::super::constants::RATE_LIMIT_WINDOW_MS + 1)
        ));
        assert_eq!(client.message_count, 1);
    }

    #[tokio::test]
    async fn is_authenticated_true() {
        let state = test_helpers::create_state();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        state.write().await.clients.insert("c1".to_string(), client);
        assert!(is_authenticated("c1", &state).await);
    }

    #[tokio::test]
    async fn is_authenticated_false() {
        let state = test_helpers::create_state();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "User", false);
        state.write().await.clients.insert("c1".to_string(), client);
        assert!(!is_authenticated("c1", &state).await);
    }

    #[tokio::test]
    async fn is_authenticated_not_found() {
        let state = test_helpers::create_state();
        assert!(!is_authenticated("nonexistent", &state).await);
    }

    #[tokio::test]
    async fn command_after_session_expiration_is_terminal() {
        let state = test_helpers::create_state();
        let (mut client, mut rx) = test_helpers::create_client_with_rx("u1", "User", true);
        client.session_expires_at = Some(now_ms() / 1000);
        state.write().await.clients.insert("c1".to_string(), client);
        let jwt_config = Arc::new(JwtConfig {
            secret: "unused".to_string(),
            audience: "test".to_string(),
            issuer: "test".to_string(),
            enabled: true,
        });

        let terminal = client_msg(
            "c1",
            warp::ws::Message::text(r#"{"type":"list_rooms","ts":0}"#),
            &state,
            &jwt_config,
            &crate::tasks::AppTasks::new(),
        )
        .await;

        assert!(terminal);
        assert_error_code(
            &test_helpers::recv_msg(&mut rx).unwrap(),
            "AUTHENTICATION_EXPIRED",
        );
        let close = rx.recv().await.unwrap().unwrap();
        assert_eq!(
            close.close_frame(),
            Some((
                super::super::constants::POLICY_VIOLATION_CLOSE_CODE,
                "Authentication expired"
            ))
        );
    }

    #[tokio::test]
    async fn list_rooms_is_rejected_before_authentication() {
        let state = test_helpers::create_state();
        let (client, mut rx) = test_helpers::create_client_with_rx("u1", "", false);
        state.write().await.clients.insert("c1".to_string(), client);

        handle_list_rooms("c1", &state).await;

        assert_error_code(
            &test_helpers::recv_msg(&mut rx).unwrap(),
            "AUTHENTICATION_REQUIRED",
        );
        assert!(test_helpers::recv_msg(&mut rx).is_none());
    }

    #[tokio::test]
    async fn list_rooms_is_available_to_authenticated_clients() {
        let state = test_helpers::create_state();
        let (client, mut rx) = test_helpers::create_client_with_rx("u1", "User", true);
        state.write().await.clients.insert("c1".to_string(), client);

        handle_list_rooms("c1", &state).await;

        assert_eq!(
            test_helpers::recv_msg(&mut rx).unwrap().msg_type,
            ServerMessageType::RoomList
        );
    }

    #[tokio::test]
    async fn rate_limit_violation_is_terminal() {
        use super::super::constants::RATE_LIMIT_MESSAGES;

        let limited = metrics().limited(RateLimitScope::Messages);
        let closed = metrics().closed(CloseReason::RateLimited);
        let state = test_helpers::create_state();
        let (mut client, mut rx) = test_helpers::create_client_with_rx("u1", "User", true);
        client.message_count = RATE_LIMIT_MESSAGES;
        state.write().await.clients.insert("c1".to_string(), client);
        let jwt_config = insecure_jwt_config();

        let terminal = client_msg(
            "c1",
            warp::ws::Message::text(r#"{"type":"ping","ts":0}"#),
            &state,
            &jwt_config,
            &crate::tasks::AppTasks::new(),
        )
        .await;

        assert!(terminal);
        assert_eq!(metrics().limited(RateLimitScope::Messages), limited + 1);
        assert_eq!(metrics().closed(CloseReason::RateLimited), closed + 1);
        assert_error_code(&test_helpers::recv_msg(&mut rx).unwrap(), "RATE_LIMITED");
        let close = rx.recv().await.unwrap().unwrap();
        assert!(close.is_close());
        assert_eq!(
            close.close_frame(),
            Some((
                super::super::constants::POLICY_VIOLATION_CLOSE_CODE,
                "Rate limit exceeded"
            ))
        );
    }

    /// Sends only pongs for longer than the zombie timeout and returns whether
    /// the cleanup kept the client.
    async fn survives_on_pongs_alone(supports_app_heartbeat: bool) -> bool {
        let state = test_helpers::create_state();
        let (mut client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        client.supports_app_heartbeat = supports_app_heartbeat;
        state.write().await.clients.insert("c1".to_string(), client);
        let tasks = crate::tasks::AppTasks::new();
        for _ in 0..4 {
            tokio::time::advance(Duration::from_secs(20)).await;
            let pong = warp::ws::Message::pong(Vec::new());
            assert!(!client_msg("c1", pong, &state, &insecure_jwt_config(), &tasks).await);
        }
        crate::tasks::remove_zombie("c1", &state, &tasks).await;
        let kept = state.read().await.clients.contains_key("c1");
        kept
    }

    #[tokio::test(start_paused = true)]
    async fn pongs_keep_only_clients_without_the_application_heartbeat() {
        assert!(survives_on_pongs_alone(false).await);
        // A proxy can answer the pings of a client that is long gone.
        assert!(!survives_on_pongs_alone(true).await);
    }

    #[tokio::test(start_paused = true)]
    async fn an_answered_application_heartbeat_keeps_the_client_without_a_response() {
        let state = test_helpers::create_state();
        let (mut client, mut rx) = test_helpers::create_client_with_rx("u1", "User", true);
        client.supports_app_heartbeat = true;
        state.write().await.clients.insert("c1".to_string(), client);
        let tasks = crate::tasks::AppTasks::new();
        let answer = serde_json::json!({ "type": "heartbeat", "payload": {}, "ts": 0 }).to_string();
        for _ in 0..4 {
            tokio::time::advance(Duration::from_secs(20)).await;
            let answer = warp::ws::Message::text(answer.clone());
            assert!(!client_msg("c1", answer, &state, &insecure_jwt_config(), &tasks).await);
        }
        crate::tasks::remove_zombie("c1", &state, &tasks).await;

        assert!(state.read().await.clients.contains_key("c1"));
        assert!(rx.try_recv().is_err(), "a heartbeat gets no response");
    }

    #[tokio::test]
    async fn pongs_still_count_against_the_rate_limit() {
        let state = test_helpers::create_state();
        let (mut client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        client.supports_app_heartbeat = true;
        client.message_count = super::super::constants::RATE_LIMIT_MESSAGES;
        state.write().await.clients.insert("c1".to_string(), client);

        let ended = client_msg(
            "c1",
            warp::ws::Message::pong(Vec::new()),
            &state,
            &insecure_jwt_config(),
            &crate::tasks::AppTasks::new(),
        )
        .await;

        assert!(ended);
    }

    #[tokio::test]
    async fn a_join_that_names_its_previous_connection_replaces_it() {
        let state = test_helpers::create_state();
        {
            let mut locked = state.write().await;
            for (id, room) in [("old", Some("room-1")), ("new", None)] {
                let (mut client, _rx) = test_helpers::create_client_with_rx("user", "User", true);
                client.room_id = room.map(str::to_string);
                client.session_expires_at = Some(u64::MAX);
                locked.clients.insert(id.to_string(), client);
            }
            let (mut host, _rx) = test_helpers::create_client_with_rx("user-host", "Host", true);
            host.room_id = Some("room-1".to_string());
            locked.clients.insert("host".to_string(), host);
            let mut room = test_helpers::create_room("room-1", "host");
            room.clients.push("old".to_string());
            locked.rooms.insert("room-1".to_string(), room);
        }
        let join = serde_json::json!({
            "type": "join_room", "room": "room-1",
            "payload": { "previous_client_ids": ["old"] }, "ts": 0
        });

        let ended = client_msg(
            "new",
            warp::ws::Message::text(join.to_string()),
            &state,
            &insecure_jwt_config(),
            &crate::tasks::AppTasks::new(),
        )
        .await;

        assert!(!ended);
        assert_eq!(state.read().await.rooms["room-1"].clients, ["host", "new"]);
    }

    #[tokio::test]
    async fn heartbeat_control_frames_are_not_application_errors() {
        let state = test_helpers::create_state();
        let (client, mut rx) = test_helpers::create_client_with_rx("u1", "User", true);
        state.write().await.clients.insert("c1".to_string(), client);
        let jwt_config = insecure_jwt_config();
        let tasks = crate::tasks::AppTasks::new();

        let before = {
            let state = state.read().await;
            state.clients.get("c1").unwrap().last_seen
        };

        assert!(
            !client_msg(
                "c1",
                warp::ws::Message::pong(Vec::new()),
                &state,
                &jwt_config,
                &tasks,
            )
            .await
        );
        assert!(
            !client_msg(
                "c1",
                warp::ws::Message::ping(Vec::new()),
                &state,
                &jwt_config,
                &tasks,
            )
            .await
        );

        assert!(
            rx.try_recv().is_err(),
            "control frames must not produce an application error"
        );
        let after = {
            let state = state.read().await;
            state.clients.get("c1").unwrap().last_seen
        };
        assert!(after > before, "a pong must refresh the liveness timestamp");
    }

    #[tokio::test]
    async fn invalid_json_binary_and_unknown_messages_have_codes() {
        let state = test_helpers::create_state();
        let (client, mut rx) = test_helpers::create_client_with_rx("u1", "User", true);
        state.write().await.clients.insert("c1".to_string(), client);
        let jwt_config = insecure_jwt_config();
        let tasks = crate::tasks::AppTasks::new();

        assert!(
            !client_msg(
                "c1",
                warp::ws::Message::text("not-json"),
                &state,
                &jwt_config,
                &tasks,
            )
            .await
        );
        assert_error_code(&test_helpers::recv_msg(&mut rx).unwrap(), "INVALID_JSON");

        assert!(
            !client_msg(
                "c1",
                warp::ws::Message::binary(vec![1, 2, 3]),
                &state,
                &jwt_config,
                &tasks,
            )
            .await
        );
        assert_error_code(
            &test_helpers::recv_msg(&mut rx).unwrap(),
            "UNSUPPORTED_MESSAGE_FORMAT",
        );

        assert!(
            !client_msg(
                "c1",
                warp::ws::Message::text(r#"{"type":"future_message","ts":0}"#),
                &state,
                &jwt_config,
                &tasks,
            )
            .await
        );
        assert_error_code(
            &test_helpers::recv_msg(&mut rx).unwrap(),
            "UNKNOWN_MESSAGE_TYPE",
        );
    }

    #[tokio::test]
    async fn full_outbound_queue_makes_policy_close_fail_explicitly() {
        let state = test_helpers::create_state();
        let (client, _rx) = test_helpers::create_client_with_rx("u1", "User", true);
        for _ in 0..100 {
            client
                .sender
                .try_send(Ok(warp::ws::Message::text("queued")))
                .unwrap();
        }
        state.write().await.clients.insert("c1".to_string(), client);

        assert!(!close_with_policy("c1", &state, "Rate limit exceeded").await);
    }
}
