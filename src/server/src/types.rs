use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio::time::Instant;

pub type SharedState = Arc<RwLock<ServerState>>;

#[derive(Debug, Default)]
pub struct ServerState {
    pub clients: HashMap<String, Client>,
    pub rooms: HashMap<String, Room>,
    pub saved_room_store: Option<crate::persistence::SavedRoomStore>,
    pub saved_session_operations: HashMap<String, u64>,
    pub limits: crate::limits::RoomLimits,
    /// Invitations to people outside a room; never saved.
    pub direct_invites: crate::direct_invites::DirectInvites,
}

#[derive(Debug, Clone)]
pub struct Client {
    // Bounded outgoing queue prevents slow clients from accumulating unbounded messages
    pub sender: crate::messaging::ClientSender,
    pub room_id: Option<String>,
    pub user_id: String,
    pub user_name: String,
    pub authenticated: bool, // Whether client has authenticated via auth message
    /// An administrator connection from the plugin page: it sees every room,
    /// joins none and may only close rooms.
    pub admin: bool,
    /// JWT `exp` as Unix seconds. `None` is reserved for insecure no-auth sessions.
    pub session_expires_at: Option<u64>,
    pub authentication_version: u64,
    pub supports_host_transfer: bool,
    pub supports_shared_playback_control: bool,
    pub supports_room_moderation: bool,
    pub supports_room_administrator: bool,
    pub supports_persistent_rooms: bool,
    pub supports_room_permissions: bool,
    pub supports_media_queue: bool,
    pub supports_queue_suggestions: bool,
    pub supports_queue_stop: bool,
    pub supports_away: bool,
    pub supports_start_when_ready: bool,
    pub supports_chat_history: bool,
    pub supports_chat_typing: bool,
    pub supports_user_avatars: bool,
    /// Answers the server's `heartbeat` message. Its pongs are then no sign of
    /// life: a proxy can send them for a client that is gone.
    pub supports_app_heartbeat: bool,
    pub supports_room_access: bool,
    /// May see who is online and be invited: asked for by the client and
    /// allowed by its token.
    pub supports_direct_invites: bool,
    /// From `set_do_not_disturb`. Until it arrives the connection is neither
    /// listed nor invited.
    pub do_not_disturb: Option<bool>,
    /// When this client's last `chat_typing` start was relayed, for its rate limit.
    pub last_typing_ms: u64,
    pub message_count: u32,
    pub last_reset: Instant,
    pub last_seen: Instant, // For zombie connection detection
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomAccess {
    pub approval: bool,
    pub unlisted: bool,
}

#[derive(Debug, Clone)]
pub struct JoinRequest {
    pub id: String,
    pub client_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Room {
    pub access: RoomAccess,
    #[serde(skip)]
    pub join_requests: Vec<JoinRequest>,
    /// Admission survives transport reconnects for the life of the room.
    #[serde(skip)]
    pub admitted_users: HashSet<String>,
    pub room_id: String,
    pub name: String,
    /// When the room was created or resumed (Unix ms), for the active rooms page.
    #[serde(skip)]
    pub opened_at_ms: u64,
    pub host_id: String,
    #[serde(skip)]
    pub administrator_user_id: Option<String>,
    #[serde(skip)]
    pub saved_session_id: Option<String>,
    #[serde(skip)]
    pub saved_owner_user_id: Option<String>,
    #[serde(skip)]
    pub saving: Option<SaveReservation>,
    pub media_id: Option<String>,
    pub clients: Vec<String>,
    pub ready_clients: HashSet<String>,
    pub pending_play: Option<PendingPlay>,
    /// A host whose transport disappeared may reclaim the room with a new
    /// connection id before the grace-period task expires.
    #[serde(skip)]
    pub pending_host_reconnect: Option<PendingHostReconnect>,
    /// Jellyfin user ids that may not rejoin while this room exists.
    #[serde(skip)]
    pub blocked_users: HashSet<String>,
    #[serde(skip)]
    pub permissions: RoomPermissions,
    pub state: PlaybackState,
    #[serde(skip)]
    pub state_server_ts: u64,
    #[serde(skip)]
    pub target_server_ts: Option<u64>,
    #[serde(skip)]
    pub target_at: Option<Instant>,
    #[serde(skip)]
    pub last_state_at: Option<Instant>,
    #[serde(skip)]
    pub command_cooldown_until: Option<Instant>,
    /// Each member's last reported status (`participant_status`), by client id.
    #[serde(skip)]
    pub statuses: HashMap<String, &'static str>,
    #[serde(skip)]
    pub status_broadcast: StatusBroadcast,
    /// Each member's last reported audio and subtitle tracks
    /// (`participant_tracks`), by client id.
    #[serde(skip)]
    pub tracks: HashMap<String, serde_json::Value>,
    /// Until when a guest's play or pause holds against the host's state
    /// updates sent before the host applied it.
    #[serde(skip)]
    pub guest_command_until: Option<Instant>,
    #[serde(skip)]
    pub queue: crate::room::MediaQueue,
    #[serde(skip)]
    pub away: crate::room::Away,
    /// The room's last chat messages, oldest first, for members who join later.
    #[serde(skip)]
    pub chat_history: VecDeque<ChatEntry>,
    /// Why members with `start_when_ready` say they can't play yet, by client
    /// id (see `readiness`). A member is ready once it is in `ready_clients`
    /// and not here.
    #[serde(skip)]
    pub not_ready: HashMap<String, NotReadyReason>,
    /// Whether the next start of the room's item counts down (the room was
    /// created paused, or moved to another item that doesn't go on a series).
    #[serde(skip)]
    pub countdown_pending: bool,
    /// When a member last did something (see `tasks::close_idle_rooms`).
    #[serde(skip)]
    pub last_activity: Instant,
    /// Who has been in the room: coming back isn't activity. Not
    /// `admitted_users`, which a saved session brings back filled.
    #[serde(skip)]
    pub entered_users: HashSet<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RoomPermissions {
    pub seek: bool,
    pub change_media: bool,
    pub edit_queue: bool,
}

/// Why a member can't play yet: `readiness` from its client, or `loading`
/// while it hasn't reported the room media ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotReadyReason {
    Loading,
    Transcoding,
    Buffering,
    AutoplayBlocked,
}

impl NotReadyReason {
    /// Reasons a `ready` for the room media ends: it has loaded.
    pub fn ends_with_ready(self) -> bool {
        matches!(self, Self::Loading | Self::Transcoding)
    }
}

/// A chat message kept in the room's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEntry {
    pub client: String,
    /// The sender's user (JWT subject), never sent: it tells a joiner which
    /// messages are its own from an earlier connection.
    pub user_id: String,
    pub username: String,
    pub text: String,
    pub server_ts: u64,
}

#[derive(Debug, Clone)]
pub struct PendingHostReconnect {
    pub user_id: String,
    pub user_name: String,
    pub generation: u64,
}

/// When the room last got `participant_statuses` for a status change, and the
/// ticket of the one scheduled after it, if any (see `ws::handlers::status`).
#[derive(Debug, Clone, Default)]
pub struct StatusBroadcast {
    pub last_sent_at: Option<Instant>,
    pub scheduled_flush: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlayState {
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaybackAction {
    Play,
    Pause,
    Seek,
    Buffering,
}

#[derive(Debug, Serialize)]
pub(crate) struct ScheduledPlayerEventPayload {
    pub action: PlaybackAction,
    pub position: f64,
    pub play_state: PlayState,
    pub target_server_ts: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackState {
    pub position: f64,
    pub play_state: PlayState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPlay {
    #[serde(skip)]
    pub initiator_id: String,
    pub position: f64,
    #[serde(skip)]
    pub generation: u64,
    pub position_ts: u64,
    /// Until when it waits for the members (server time), then starts anyway.
    #[serde(skip)]
    pub deadline_server_ts: u64,
    /// Whether the member who asked for it shows the start (`start_when_ready`),
    /// as when it asked: only then may it count down.
    #[serde(skip)]
    pub shows_start: bool,
}

pub(crate) fn next_pending_play_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn next_host_reconnect_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// Incoming message types from clients (type-safe enum for dispatch)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClientMessageType {
    SetRoomAccess,
    CancelJoin,
    AnswerJoin,

    Auth,
    ListRooms,
    CreateRoom,
    JoinRoom,
    Ready,
    LeaveRoom,
    RemoveParticipant,
    CloseRoom,
    PlayerEvent,
    StateUpdate,
    Ping,
    Heartbeat,
    ClientLog,
    ChatMessage,
    ChatTyping,
    ParticipantStatus,
    ParticipantTracks,
    QueueAdd,
    QueueRemove,
    QueueMove,
    QueueAdvance,
    QueueCountdown,
    SetQueueStop,
    SetAway,
    SetRoomPermissions,
    SetRoomAdministrator,
    ListSavedSessions,
    SaveRoomSession,
    ResumeSavedSession,
    DiscardSavedSession,
    QueueSuggest,
    QueueDismiss,
    QueueAvailability,
    Readiness,
    StartNow,
    AdminCloseRoom,
    SetDoNotDisturb,
    ListInvitable,
    InviteUser,
    AnswerInvite,
    #[serde(other)]
    Unknown,
}

impl ClientMessageType {
    /// The wire name, as serialized.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::SetRoomAccess => "set_room_access",
            Self::CancelJoin => "cancel_join",
            Self::AnswerJoin => "answer_join",

            Self::ListRooms => "list_rooms",
            Self::CreateRoom => "create_room",
            Self::JoinRoom => "join_room",
            Self::Ready => "ready",
            Self::LeaveRoom => "leave_room",
            Self::RemoveParticipant => "remove_participant",
            Self::CloseRoom => "close_room",
            Self::PlayerEvent => "player_event",
            Self::StateUpdate => "state_update",
            Self::Ping => "ping",
            Self::Heartbeat => "heartbeat",
            Self::ClientLog => "client_log",
            Self::ChatMessage => "chat_message",
            Self::ChatTyping => "chat_typing",
            Self::ParticipantStatus => "participant_status",
            Self::ParticipantTracks => "participant_tracks",
            Self::QueueAdd => "queue_add",
            Self::QueueRemove => "queue_remove",
            Self::QueueMove => "queue_move",
            Self::QueueAdvance => "queue_advance",
            Self::QueueCountdown => "queue_countdown",
            Self::SetQueueStop => "set_queue_stop",
            Self::SetAway => "set_away",
            Self::SetRoomPermissions => "set_room_permissions",
            Self::SetRoomAdministrator => "set_room_administrator",
            Self::ListSavedSessions => "list_saved_sessions",
            Self::SaveRoomSession => "save_room_session",
            Self::ResumeSavedSession => "resume_saved_session",
            Self::DiscardSavedSession => "discard_saved_session",
            Self::QueueSuggest => "queue_suggest",
            Self::QueueDismiss => "queue_dismiss",
            Self::QueueAvailability => "queue_availability",
            Self::Readiness => "readiness",
            Self::StartNow => "start_now",
            Self::AdminCloseRoom => "admin_close_room",
            Self::SetDoNotDisturb => "set_do_not_disturb",
            Self::ListInvitable => "list_invitable",
            Self::InviteUser => "invite_user",
            Self::AnswerInvite => "answer_invite",
            Self::Unknown => "unknown",
        }
    }
}

/// Outgoing message types used by the server envelope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServerMessageType {
    RoomAccess,
    JoinRequests,
    JoinPending,
    JoinRejected,

    RoomCapabilities,
    RoomPermissions,
    RoomAdministrator,
    SavedSessions,
    SavedSessionResult,
    SavedSessionError,
    ParticipantList,
    ParticipantStatuses,
    ParticipantTracks,
    ClientHello,
    AuthSuccess,
    Error,
    RoomList,
    RoomState,
    ParticipantsUpdate,
    PlayerEvent,
    StateUpdate,
    Pong,
    Heartbeat,
    ClientLeft,
    HostChanged,
    RoomClosed,
    RoomLeft,
    ChatMessage,
    ChatTyping,
    QueueState,
    QueueStop,
    Away,
    QueueDetails,
    StartState,
    ChatHistory,
    AdminRooms,
    Invitable,
    RoomInvite,
    InviteClosed,
}

impl ServerMessageType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RoomCapabilities => "room_capabilities",
            Self::RoomAccess => "room_access",
            Self::JoinRequests => "join_requests",
            Self::JoinPending => "join_pending",
            Self::JoinRejected => "join_rejected",

            Self::RoomPermissions => "room_permissions",
            Self::RoomAdministrator => "room_administrator",
            Self::SavedSessions => "saved_sessions",
            Self::SavedSessionResult => "saved_session_result",
            Self::SavedSessionError => "saved_session_error",
            Self::ClientHello => "client_hello",
            Self::AuthSuccess => "auth_success",
            Self::Error => "error",
            Self::RoomList => "room_list",
            Self::RoomState => "room_state",
            Self::ParticipantsUpdate => "participants_update",
            Self::PlayerEvent => "player_event",
            Self::StateUpdate => "state_update",
            Self::Pong => "pong",
            Self::Heartbeat => "heartbeat",
            Self::ClientLeft => "client_left",
            Self::HostChanged => "host_changed",
            Self::RoomClosed => "room_closed",
            Self::RoomLeft => "room_left",
            Self::ChatMessage => "chat_message",
            Self::ChatTyping => "chat_typing",
            Self::ParticipantList => "participant_list",
            Self::ParticipantStatuses => "participant_statuses",
            Self::ParticipantTracks => "participant_tracks",
            Self::QueueState => "queue_state",
            Self::QueueStop => "queue_stop",
            Self::Away => "away",
            Self::QueueDetails => "queue_details",
            Self::StartState => "start_state",
            Self::ChatHistory => "chat_history",
            Self::AdminRooms => "admin_rooms",
            Self::Invitable => "invitable",
            Self::RoomInvite => "room_invite",
            Self::InviteClosed => "invite_closed",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct QueueDetails {
    pub suggestions: Vec<QueueSuggestionDetails>,
    pub unavailable: Vec<QueueUnavailableDetails>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct QueueSuggestionDetails {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    pub by: String,
    pub mine: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct QueueUnavailableDetails {
    pub id: String,
    pub names: Vec<String>,
    pub you: bool,
}

impl std::fmt::Display for ServerMessageType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Incoming WebSocket message from client
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct IncomingMessage {
    #[serde(rename = "type")]
    pub msg_type: ClientMessageType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    pub ts: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_ts: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WsMessage {
    #[serde(rename = "type")]
    pub msg_type: ServerMessageType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    pub ts: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_ts: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outgoing_envelopes_preserve_every_wire_name_and_optional_field() {
        for name in [
            "client_hello",
            "auth_success",
            "error",
            "room_list",
            "room_state",
            "participants_update",
            "player_event",
            "state_update",
            "pong",
            "client_left",
            "host_changed",
            "room_closed",
            "chat_message",
            "participant_list",
            "participant_statuses",
            "participant_tracks",
            "room_capabilities",
            "room_permissions",
            "queue_state",
            "queue_details",
            "start_state",
            "invitable",
            "room_invite",
            "invite_closed",
        ] {
            for fixture in [
                serde_json::json!({"type":name,"ts":0}),
                serde_json::json!({"type":name,"room":"r1","client":"c1",
                    "payload":{"text":"hello", "nested":[null, true]},"ts":u64::MAX,"server_ts":42}),
            ] {
                let message: WsMessage = serde_json::from_value(fixture.clone()).unwrap();
                assert_eq!(message.msg_type.as_str(), name);
                assert_eq!(serde_json::to_value(message).unwrap(), fixture);
            }
        }
    }

    #[test]
    fn canonical_playback_states_preserve_the_wire_contract() {
        for name in ["playing", "paused"] {
            let fixture = serde_json::json!({"position":123.5,"play_state":name});
            let state: PlaybackState = serde_json::from_value(fixture.clone()).unwrap();
            assert_eq!(serde_json::to_value(state).unwrap(), fixture);
        }
    }

    #[test]
    fn test_client_message_type_deserialize() {
        // Known types should deserialize correctly
        let json = r#""auth""#;
        let msg_type: ClientMessageType = serde_json::from_str(json).unwrap();
        assert_eq!(msg_type, ClientMessageType::Auth);

        let json = r#""player_event""#;
        let msg_type: ClientMessageType = serde_json::from_str(json).unwrap();
        assert_eq!(msg_type, ClientMessageType::PlayerEvent);

        let json = r#""state_update""#;
        let msg_type: ClientMessageType = serde_json::from_str(json).unwrap();
        assert_eq!(msg_type, ClientMessageType::StateUpdate);
    }

    #[test]
    fn test_client_message_type_unknown() {
        // Unknown types should deserialize to Unknown variant (not error)
        let json = r#""unknown_type""#;
        let msg_type: ClientMessageType = serde_json::from_str(json).unwrap();
        assert_eq!(msg_type, ClientMessageType::Unknown);

        let json = r#""typo_in_type""#;
        let msg_type: ClientMessageType = serde_json::from_str(json).unwrap();
        assert_eq!(msg_type, ClientMessageType::Unknown);
    }

    #[test]
    fn test_client_message_type_serialize() {
        // Serialization should produce snake_case
        let json = serde_json::to_string(&ClientMessageType::PlayerEvent).unwrap();
        assert_eq!(json, r#""player_event""#);

        let json = serde_json::to_string(&ClientMessageType::StateUpdate).unwrap();
        assert_eq!(json, r#""state_update""#);

        let json = serde_json::to_string(&ClientMessageType::CreateRoom).unwrap();
        assert_eq!(json, r#""create_room""#);

        let json = serde_json::to_string(&ClientMessageType::CloseRoom).unwrap();
        assert_eq!(json, r#""close_room""#);
    }

    #[test]
    fn client_message_type_names_match_the_wire_and_the_metric_labels() {
        for name in crate::metrics::CLIENT_MESSAGE_TYPES {
            let parsed: ClientMessageType =
                serde_json::from_value(serde_json::json!(name)).unwrap();
            assert_eq!(parsed.as_str(), name);
            if parsed != ClientMessageType::Unknown {
                assert_eq!(serde_json::to_value(&parsed).unwrap(), name);
            }
        }
    }

    #[test]
    fn test_incoming_message_deserialize() {
        let json = r#"{"type": "ping", "ts": 12345}"#;
        let msg: IncomingMessage = serde_json::from_str(json).unwrap();
        assert_eq!(msg.msg_type, ClientMessageType::Ping);
        assert_eq!(msg.ts, 12345);
    }

    #[test]
    fn test_incoming_message_with_payload() {
        let json = r#"{"type": "player_event", "room": "room-123", "payload": {"action": "play"}, "ts": 12345}"#;
        let msg: IncomingMessage = serde_json::from_str(json).unwrap();
        assert_eq!(msg.msg_type, ClientMessageType::PlayerEvent);
        assert_eq!(msg.room, Some("room-123".to_string()));
        assert!(msg.payload.is_some());
    }

    #[test]
    fn test_incoming_message_rejects_unknown_envelope_fields() {
        let json = r#"{"type":"player_event","room":"room-123","payload":{"action":"play"},"ts":12345,"extra":true}"#;
        assert!(serde_json::from_str::<IncomingMessage>(json).is_err());
    }

    #[test]
    fn test_playback_state() {
        let state = PlaybackState {
            position: 123.45,
            play_state: PlayState::Playing,
        };
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("123.45"));
        assert!(json.contains("playing"));
    }

    #[test]
    fn room_serialization_skips_internal_timing_and_pending_identity() {
        let mut room = crate::test_helpers::create_room("r1", "host");
        room.pending_play = Some(PendingPlay {
            initiator_id: "host".to_string(),
            position: 12.0,
            generation: next_pending_play_generation(),
            position_ts: 1_700_000_000_000,
            deadline_server_ts: 1_700_000_020_000,
            shows_start: true,
        });

        let json = serde_json::to_value(room).unwrap();

        assert!(json.get("state_server_ts").is_none());
        assert!(json.get("target_server_ts").is_none());
        assert!(json.get("target_at").is_none());
        assert!(json.get("last_state_at").is_none());
        assert!(json.get("command_cooldown_until").is_none());
        assert!(json.get("guest_command_until").is_none());
        assert!(json["pending_play"].get("generation").is_none());
        assert!(json["pending_play"].get("deadline_server_ts").is_none());
        assert!(json.get("not_ready").is_none());
        assert!(json.get("countdown_pending").is_none());
        assert!(json.get("blocked_users").is_none());
        assert!(json.get("permissions").is_none());
        assert_eq!(json["pending_play"]["position_ts"], 1_700_000_000_000_u64);
    }

    #[test]
    fn client_message_type_names_match_the_wire_format() {
        use ClientMessageType::*;
        for message_type in [
            Auth,
            ListRooms,
            CreateRoom,
            JoinRoom,
            Ready,
            LeaveRoom,
            RemoveParticipant,
            CloseRoom,
            PlayerEvent,
            StateUpdate,
            Ping,
            Heartbeat,
            ClientLog,
            ChatMessage,
            ChatTyping,
            ParticipantStatus,
            ParticipantTracks,
            QueueAdd,
            QueueRemove,
            QueueMove,
            QueueAdvance,
            QueueCountdown,
            SetQueueStop,
            SetAway,
            SetRoomPermissions,
            QueueSuggest,
            QueueDismiss,
            QueueAvailability,
            Readiness,
            StartNow,
            AdminCloseRoom,
            SetDoNotDisturb,
            ListInvitable,
            InviteUser,
            AnswerInvite,
        ] {
            let wire = serde_json::to_string(&message_type).unwrap();
            assert_eq!(wire, format!("\"{}\"", message_type.as_str()));
            // The metrics count every client message type under its own label.
            assert!(
                crate::metrics::CLIENT_MESSAGE_TYPES.contains(&message_type.as_str()),
                "{} has no metrics label",
                message_type.as_str()
            );
        }
        assert_eq!(Unknown.as_str(), "unknown");
    }
}

#[derive(Debug, Clone)]
pub struct SaveReservation {
    pub generation: u64,
    pub captured_at_ms: u64,
    pub play_state: PlayState,
    pub pending_play: Option<PendingPlay>,
    pub countdown: Option<crate::room::Countdown>,
    pub countdown_pending: bool,
    pub deferred_disconnects: HashSet<String>,
}

impl Room {
    pub(crate) fn new(
        room_id: String,
        host_id: String,
        name: String,
        media_id: Option<String>,
        position: f64,
        now: u64,
    ) -> Self {
        Self {
            room_id,
            name,
            opened_at_ms: now,
            clients: vec![host_id.clone()],
            ready_clients: HashSet::from([host_id.clone()]),
            host_id,
            administrator_user_id: None,
            saved_session_id: None,
            saved_owner_user_id: None,
            saving: None,
            media_id,
            pending_play: None,
            access: Default::default(),
            join_requests: Vec::new(),
            admitted_users: HashSet::new(),
            pending_host_reconnect: None,
            blocked_users: HashSet::new(),
            permissions: Default::default(),
            state: PlaybackState {
                position,
                play_state: PlayState::Paused,
            },
            state_server_ts: now,
            target_server_ts: None,
            target_at: None,
            last_state_at: Some(Instant::now()),
            command_cooldown_until: None,
            statuses: HashMap::new(),
            status_broadcast: Default::default(),
            tracks: HashMap::new(),
            guest_command_until: None,
            queue: Default::default(),
            away: Default::default(),
            not_ready: HashMap::new(),
            countdown_pending: true,
            chat_history: Default::default(),
            last_activity: Instant::now(),
            entered_users: HashSet::new(),
        }
    }

    /// Someone did something in the room: it isn't unused.
    pub(crate) fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    /// Only an account's first entry is activity, not its reconnections.
    pub(crate) fn enter(&mut self, client_id: &str, user_id: &str) {
        let account = if user_id.is_empty() {
            client_id
        } else {
            user_id
        };
        if self.entered_users.insert(account.to_string()) {
            self.touch();
        }
    }
}
