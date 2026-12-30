pub(crate) mod access;
mod admin;
mod administrator;
mod auth;
mod away;
mod chat;
mod create;
mod direct_invites;
mod join;
mod misc;
mod moderation;
mod permissions;
mod playback;
mod queue;
mod queue_suggestions;
pub(in crate::ws) mod saved_sessions;
mod start;
mod status;
mod tracks;

pub(in crate::ws) use admin::handle_admin_close_room;
pub(in crate::ws) use administrator::handle_set_room_administrator;
pub(in crate::ws) use auth::handle_auth;
pub(in crate::ws) use away::handle_set_away;
pub(in crate::ws) use chat::{handle_chat_message, handle_chat_typing};
pub(in crate::ws) use create::handle_create_room;
pub(in crate::ws) use direct_invites::handle_direct_invites;
pub(in crate::ws) use join::{handle_join_room, replace_previous_connections};
pub(in crate::ws) use misc::{
    handle_client_log, handle_close_room, handle_leave_room, handle_ping, handle_ready,
    handle_unknown,
};
pub(in crate::ws) use moderation::handle_remove_participant;
pub(in crate::ws) use permissions::handle_set_room_permissions;
pub(in crate::ws) use playback::handle_playback;
pub(in crate::ws) use queue::handle_queue;
pub(in crate::ws) use queue_suggestions::handle_queue_suggestions;
pub(crate) use queue_suggestions::send_queue_details;
pub(in crate::ws) use start::{handle_readiness, handle_start_now};
pub(in crate::ws) use status::handle_participant_status;
pub(in crate::ws) use tracks::handle_participant_tracks;
