//! Direct invitations: the host or the Administrator sees who has Jellyfin
//! Web open and invites them to the room. It is the one way a person reaches
//! another outside a room, so only signed accounts that accept invitations
//! are ever listed, and nothing tells the other cases apart.

use crate::messaging::{send_message, send_to_senders};
use crate::types::{Client, Room, ServerMessageType, ServerState, SharedState, WsMessage};
use crate::utils::now_ms;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;
use tokio::time::Instant;

pub(crate) const INVITE_LIFETIME: Duration = Duration::from_secs(120);
/// How long until the same account can be invited again, and the window of
/// `INVITES_PER_WINDOW`.
const INVITE_COOLDOWN: Duration = Duration::from_secs(60);
/// Invitations per window, both for who invites and for the room.
const INVITES_PER_WINDOW: usize = 10;
const MAX_LISTED: usize = 100;

#[derive(Debug, Clone)]
pub(crate) struct Invite {
    pub id: String,
    pub room_id: String,
    pub from_user: String,
    pub to_user: String,
    pub sent_at: Instant,
    pub declined: bool,
}

/// An invitation that was sent, for the rate limits. It outlives the
/// invitation, so answering it or closing the room doesn't reset them.
#[derive(Debug)]
struct Sent {
    room_id: String,
    from_user: String,
    to_user: String,
    at: Instant,
}

#[derive(Debug, Default)]
pub struct DirectInvites {
    invites: Vec<Invite>,
    sent: Vec<Sent>,
}

impl DirectInvites {
    pub(crate) fn prune(&mut self, now: Instant) {
        self.invites
            .retain(|invite| now.duration_since(invite.sent_at) < INVITE_LIFETIME);
        self.sent
            .retain(|sent| now.duration_since(sent.at) < INVITE_COOLDOWN);
    }

    /// Call after `prune`.
    pub(crate) fn too_soon(&self, room_id: &str, from_user: &str, to_user: &str) -> bool {
        let same_account = self.sent.iter().any(|sent| {
            sent.to_user == to_user && (sent.room_id == room_id || sent.from_user == from_user)
        });
        let by_person = self.sent.iter().filter(|s| s.from_user == from_user);
        let by_room = self.sent.iter().filter(|s| s.room_id == room_id);
        same_account
            || by_person.count() >= INVITES_PER_WINDOW
            || by_room.count() >= INVITES_PER_WINDOW
    }

    /// Records a new invitation and returns it with the one it replaces.
    pub(crate) fn add(
        &mut self,
        room_id: &str,
        from_user: &str,
        to_user: &str,
        now: Instant,
    ) -> (Invite, Option<Invite>) {
        let replaced = self
            .invites
            .iter()
            .position(|i| i.room_id == room_id && i.to_user == to_user)
            .map(|index| self.invites.remove(index));
        let invite = Invite {
            id: uuid::Uuid::new_v4().to_string(),
            room_id: room_id.to_string(),
            from_user: from_user.to_string(),
            to_user: to_user.to_string(),
            sent_at: now,
            declined: false,
        };
        self.invites.push(invite.clone());
        self.sent.push(Sent {
            room_id: room_id.to_string(),
            from_user: from_user.to_string(),
            to_user: to_user.to_string(),
            at: now,
        });
        (invite, replaced)
    }

    /// The unanswered invitation `id`, if it was sent to `to_user`.
    pub(crate) fn pending(&mut self, id: &str, to_user: &str) -> Option<&mut Invite> {
        self.invites
            .iter_mut()
            .find(|i| i.id == id && i.to_user == to_user && !i.declined)
    }

    pub(crate) fn remove(&mut self, id: &str) {
        self.invites.retain(|invite| invite.id != id);
    }

    /// Takes out every invitation for which `matches` holds.
    pub(crate) fn take(&mut self, mut matches: impl FnMut(&Invite) -> bool) -> Vec<Invite> {
        let (taken, kept) = std::mem::take(&mut self.invites)
            .into_iter()
            .partition(|invite| matches(invite));
        self.invites = kept;
        taken
    }

    fn status(&self, room_id: &str, to_user: &str) -> Option<&'static str> {
        self.invites
            .iter()
            .find(|i| i.room_id == room_id && i.to_user == to_user)
            .map(|i| if i.declined { "declined" } else { "invited" })
    }
}

/// A signed session that negotiated the feature and is still valid.
pub(crate) fn takes_part(client: &Client) -> bool {
    client.supports_direct_invites
        && client.authenticated
        && !client.admin
        && !client.user_id.is_empty()
        && client
            .session_expires_at
            .is_some_and(|expiration| expiration.saturating_mul(1000) > now_ms())
}

fn accepts_invites(client: &Client) -> bool {
    takes_part(client) && client.do_not_disturb == Some(false)
}

/// The accounts that can be invited to `room`, by user id, with their names.
/// The caller leaves itself out.
pub(crate) fn invitable_accounts<'a>(
    clients: &'a HashMap<String, Client>,
    room: &Room,
) -> BTreeMap<&'a str, &'a str> {
    let mut accounts: BTreeMap<&str, &str> = clients
        .values()
        .filter(|client| accepts_invites(client))
        .map(|client| (client.user_id.as_str(), client.user_name.as_str()))
        .collect();
    for (id, client) in clients {
        // One connection is enough to hide the whole account.
        if client.do_not_disturb == Some(true)
            || client.room_id.as_deref() == Some(room.room_id.as_str())
            || room.clients.contains(id)
        {
            accounts.remove(client.user_id.as_str());
        }
    }
    if let Some(host) = &room.pending_host_reconnect {
        accounts.remove(host.user_id.as_str());
    }
    for user_id in &room.blocked_users {
        accounts.remove(user_id.as_str());
    }
    accounts
}

fn message(room_id: &str, msg_type: ServerMessageType, payload: serde_json::Value) -> WsMessage {
    WsMessage {
        msg_type,
        room: Some(room_id.to_string()),
        client: None,
        payload: Some(payload),
        ts: now_ms(),
        server_ts: Some(now_ms()),
    }
}

/// Sends `invitable` to a connection, as that connection's account sees it.
pub(crate) fn send_invitable(
    viewer: &Client,
    room: &Room,
    clients: &HashMap<String, Client>,
    invites: &DirectInvites,
) {
    let mut accounts: Vec<(&str, &str)> = invitable_accounts(clients, room)
        .into_iter()
        .filter(|(user_id, _)| *user_id != viewer.user_id)
        .collect();
    accounts.sort_by_cached_key(|(user_id, name)| (name.to_lowercase(), user_id.to_string()));
    accounts.truncate(MAX_LISTED);
    let users: Vec<_> = accounts
        .into_iter()
        .map(|(user_id, name)| {
            serde_json::json!({
                "user_id": user_id,
                "name": name,
                "status": invites.status(&room.room_id, user_id),
                "can_invite": !invites.too_soon(&room.room_id, &viewer.user_id, user_id),
            })
        })
        .collect();
    send_message(
        Some(viewer.sender.clone()),
        &message(
            &room.room_id,
            ServerMessageType::Invitable,
            serde_json::json!({ "users": users }),
        ),
        None,
    );
}

/// The new list for the host and the Administrator, after an invitation or
/// its answer.
pub(crate) fn send_invitable_to_room(
    room: &Room,
    clients: &HashMap<String, Client>,
    invites: &DirectInvites,
) {
    for id in &room.clients {
        if let Some(client) = clients
            .get(id)
            .filter(|c| takes_part(c) && crate::room::can_control(room, id, c))
        {
            send_invitable(client, room, clients, invites);
        }
    }
}

/// `room_invite` to every connection of the invited account that accepts it.
pub(crate) fn send_invite(
    invite: &Invite,
    room: &Room,
    from_name: &str,
    clients: &HashMap<String, Client>,
) {
    let senders: Vec<_> = clients
        .values()
        .filter(|c| c.user_id == invite.to_user && accepts_invites(c))
        .map(|c| c.sender.clone())
        .collect();
    let payload = serde_json::json!({
        "id": invite.id,
        "room_name": room.name,
        "from": from_name,
        "from_user_id": invite.from_user,
        "media_id": room.media_id,
        "expires_in_ms": INVITE_LIFETIME.as_millis() as u64,
    });
    send_to_senders(
        &senders,
        &message(&invite.room_id, ServerMessageType::RoomInvite, payload),
        "room invite",
    );
}

/// `invite_closed` to every connection of the invited account. Only
/// `joins`, the connection that accepted, is told to join.
pub(crate) fn send_closed(invite: &Invite, clients: &HashMap<String, Client>, joins: Option<&str>) {
    for (id, client) in clients {
        if client.user_id != invite.to_user || !client.supports_direct_invites {
            continue;
        }
        let payload = serde_json::json!({ "id": invite.id, "join": joins == Some(id.as_str()) });
        send_message(
            Some(client.sender.clone()),
            &message(&invite.room_id, ServerMessageType::InviteClosed, payload),
            Some(id),
        );
    }
}

/// Closes the invitations to a room that is gone, and those of an account
/// that is now in the room or blocked from it.
pub(crate) async fn close_stale(state: &SharedState) {
    if state.read().await.direct_invites.invites.is_empty() {
        return;
    }
    let mut state = state.write().await;
    let ServerState {
        clients,
        rooms,
        direct_invites,
        ..
    } = &mut *state;
    direct_invites.prune(Instant::now());
    let stale = direct_invites.take(|invite| {
        rooms.get(&invite.room_id).is_none_or(|room| {
            room.blocked_users.contains(&invite.to_user)
                || clients.values().any(|client| {
                    client.user_id == invite.to_user
                        && client.room_id.as_deref() == Some(invite.room_id.as_str())
                })
        })
    });
    for invite in &stale {
        send_closed(invite, clients, None);
    }
}
