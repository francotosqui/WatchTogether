//! Who is away from the room (`set_away`) and whether it goes on once they are
//! all back. Not saved with the session.

use crate::types::{Client, Room, ServerMessageType, WsMessage};
use crate::utils::now_ms;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::time::Instant;

/// One `set_away` change per member in this time; the others are ignored.
const CHANGE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default)]
pub(crate) struct Away {
    /// The away members' client ids, in the order they left.
    members: Vec<String>,
    /// Whether the room plays again once nobody is away.
    pub resume: bool,
    /// Users whose connection dropped while away: they are away again if they
    /// come back before anyone plays.
    dropped: HashSet<String>,
    /// When each member last changed, by client id.
    pub last_change: HashMap<String, Instant>,
}

impl Away {
    pub fn contains(&self, client_id: &str) -> bool {
        self.members.iter().any(|id| id == client_id)
    }

    pub fn members(&self) -> &[String] {
        &self.members
    }

    /// Nobody is away, not even someone who lost the connection.
    pub fn is_clear(&self) -> bool {
        self.members.is_empty() && self.dropped.is_empty()
    }

    /// Records a member's change, unless its last one was too recent.
    pub fn allow_change(&mut self, client_id: &str, now: Instant) -> bool {
        if self
            .last_change
            .get(client_id)
            .is_some_and(|last| crate::utils::elapsed_saturating(now, *last) < CHANGE_INTERVAL)
        {
            return false;
        }
        self.last_change.insert(client_id.to_string(), now);
        true
    }

    pub fn add(&mut self, client_id: &str) {
        if !self.contains(client_id) {
            self.members.push(client_id.to_string());
        }
    }

    pub fn back(&mut self, client_id: &str) {
        self.members.retain(|id| id != client_id);
    }

    /// Forgets a connection that left the room. Whether it was away.
    pub fn remove(&mut self, client_id: &str) -> bool {
        self.last_change.remove(client_id);
        let was_away = self.contains(client_id);
        self.back(client_id);
        was_away
    }

    /// Before an away member's lost connection is removed.
    pub fn keep_user(&mut self, client_id: &str, user_id: &str) {
        if self.contains(client_id) && !user_id.is_empty() {
            self.dropped.insert(user_id.to_string());
        }
    }

    /// A user joined: away again if it was when its connection dropped.
    pub fn restore(&mut self, client_id: &str, user_id: &str) -> bool {
        let restored = self.dropped.remove(user_id);
        if restored {
            self.add(client_id);
        }
        restored
    }

    /// The room goes on: nobody is waited for. Whether someone was away.
    pub fn clear(&mut self) -> bool {
        let had_members = !self.members.is_empty();
        self.members.clear();
        self.dropped.clear();
        self.resume = false;
        had_members
    }
}

/// Sends `away` to the members that negotiated it, or only to `only` when
/// given. `returned` names the member who is back.
pub(crate) fn send_away(
    room: &Room,
    clients: &HashMap<String, Client>,
    only: Option<&str>,
    returned: Option<&str>,
) {
    let senders: Vec<_> = room
        .clients
        .iter()
        .filter(|id| only.is_none_or(|only| only == id.as_str()))
        .filter_map(|id| clients.get(id))
        .filter(|client| client.supports_away)
        .map(|client| client.sender.clone())
        .collect();
    if senders.is_empty() {
        return;
    }
    let members: Vec<_> = room
        .away
        .members()
        .iter()
        .map(|id| {
            let name = clients.get(id).map(|client| client.user_name.as_str());
            serde_json::json!({ "client": id, "name": name.unwrap_or_default() })
        })
        .collect();
    let message = WsMessage {
        msg_type: ServerMessageType::Away,
        room: Some(room.room_id.clone()),
        client: None,
        payload: Some(serde_json::json!({ "members": members, "returned": returned })),
        ts: now_ms(),
        server_ts: Some(now_ms()),
    };
    crate::messaging::send_to_senders(&senders, &message, "away");
}
