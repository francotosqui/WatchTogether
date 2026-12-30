//! `set_do_not_disturb`, `list_invitable`, `invite_user` and `answer_invite`
//! (see `crate::direct_invites`).

use super::super::dispatch::{is_authenticated, send_error, ErrorCode};
use crate::direct_invites::{
    send_closed, send_invitable, send_invitable_to_room, send_invite, takes_part,
};
use crate::types::{Client, ClientMessageType, IncomingMessage, Room, ServerState, SharedState};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::HashMap;
use tokio::time::Instant;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DoNotDisturb {
    on: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteUser {
    user_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerInvite {
    id: String,
    accept: bool,
}

type Refusal = (ErrorCode, &'static str);

const NOT_IN_ROOM: Refusal = (ErrorCode::NotInRoom, "Client is not in a room");
const NOT_ALLOWED: Refusal = (
    ErrorCode::HostPermissionRequired,
    "Only the room host or Administrator can invite",
);
const NOT_INVITABLE: Refusal = (
    ErrorCode::UserNotInvitable,
    "That person cannot be invited right now",
);
const TOO_SOON: Refusal = (ErrorCode::InviteTooSoon, "Wait before inviting again");
const EXPIRED: Refusal = (
    ErrorCode::InviteExpired,
    "That invitation is no longer available",
);
const INVALID: Refusal = (ErrorCode::InvalidInvitePayload, "Invalid invite payload");

/// An object with exactly the fields of `T`.
fn payload<T: DeserializeOwned>(parsed: &IncomingMessage) -> Result<T, Refusal> {
    parsed
        .payload
        .clone()
        .filter(serde_json::Value::is_object)
        .and_then(|value| serde_json::from_value(value).ok())
        .ok_or(INVALID)
}

/// The room of a member who may invite to it.
fn inviting_room(client_id: &str, state: &ServerState) -> Result<String, Refusal> {
    let client = state.clients.get(client_id).ok_or(NOT_IN_ROOM)?;
    let room = client
        .room_id
        .as_ref()
        .and_then(|id| state.rooms.get(id))
        .ok_or(NOT_IN_ROOM)?;
    if !crate::room::can_control(room, client_id, client) {
        return Err(NOT_ALLOWED);
    }
    Ok(room.room_id.clone())
}

/// Whether the account that invited is still the host, also one the room waits
/// for, or the Administrator.
fn may_still_invite(room: &Room, clients: &HashMap<String, Client>, user_id: &str) -> bool {
    let waited = room.pending_host_reconnect.as_ref();
    room.administrator_user_id.as_deref() == Some(user_id)
        || waited.is_some_and(|host| host.user_id == user_id)
        || clients
            .get(&room.host_id)
            .is_some_and(|host| host.user_id == user_id)
}

fn set_do_not_disturb(client_id: &str, on: bool, state: &mut ServerState) {
    let ServerState {
        clients,
        direct_invites,
        ..
    } = state;
    let Some(client) = clients.get_mut(client_id) else {
        return;
    };
    client.do_not_disturb = Some(on);
    if !on {
        return;
    }
    let user_id = client.user_id.clone();
    for invite in direct_invites.take(|invite| invite.to_user == user_id && !invite.declined) {
        send_closed(&invite, clients, None);
    }
}

fn list_invitable(client_id: &str, state: &mut ServerState) -> Result<(), Refusal> {
    let room_id = inviting_room(client_id, state)?;
    state.direct_invites.prune(Instant::now());
    send_invitable(
        &state.clients[client_id],
        &state.rooms[&room_id],
        &state.clients,
        &state.direct_invites,
    );
    Ok(())
}

fn invite_user(client_id: &str, to_user: &str, state: &mut ServerState) -> Result<(), Refusal> {
    let room_id = inviting_room(client_id, state)?;
    let ServerState {
        clients,
        rooms,
        direct_invites,
        ..
    } = state;
    let now = Instant::now();
    direct_invites.prune(now);
    let from = &clients[client_id];
    let room = rooms.get_mut(&room_id).ok_or(NOT_IN_ROOM)?;
    // Before looking at the target: the answer depends only on what was sent.
    if direct_invites.too_soon(&room_id, &from.user_id, to_user) {
        return Err(TOO_SOON);
    }
    if to_user == from.user_id
        || !crate::direct_invites::invitable_accounts(clients, room).contains_key(to_user)
    {
        return Err(NOT_INVITABLE);
    }
    let (invite, replaced) = direct_invites.add(&room_id, &from.user_id, to_user, now);
    room.touch();
    if let Some(replaced) = replaced {
        send_closed(&replaced, clients, None);
    }
    send_invite(&invite, room, &from.user_name, clients);
    send_invitable_to_room(room, clients, direct_invites);
    Ok(())
}

fn answer_invite(
    client_id: &str,
    answer: &AnswerInvite,
    state: &mut ServerState,
) -> Result<(), Refusal> {
    let ServerState {
        clients,
        rooms,
        direct_invites,
        ..
    } = state;
    let user_id = &clients.get(client_id).ok_or(EXPIRED)?.user_id;
    direct_invites.prune(Instant::now());
    let invite = direct_invites.pending(&answer.id, user_id).ok_or(EXPIRED)?;
    let room = rooms
        .get_mut(&invite.room_id)
        .filter(|room| {
            !crate::room::is_saving(room)
                && !room.blocked_users.contains(&invite.to_user)
                && may_still_invite(room, clients, &invite.from_user)
        })
        .ok_or(EXPIRED)?;
    if answer.accept {
        // The `join_room` that follows skips the approval, and nothing else.
        room.admitted_users.insert(invite.to_user.clone());
        let invite = invite.clone();
        direct_invites.remove(&invite.id);
        send_closed(&invite, clients, Some(client_id));
    } else {
        invite.declined = true;
        send_closed(invite, clients, None);
    }
    send_invitable_to_room(room, clients, direct_invites);
    Ok(())
}

pub(in crate::ws) async fn handle_direct_invites(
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
    let result = {
        let mut state = state.write().await;
        if !state.clients.get(client_id).is_some_and(takes_part) {
            // Without the feature there is nothing to say about anyone.
            Err(INVALID)
        } else {
            match parsed.msg_type {
                ClientMessageType::SetDoNotDisturb => payload::<DoNotDisturb>(parsed)
                    .map(|p| set_do_not_disturb(client_id, p.on, &mut state)),
                ClientMessageType::ListInvitable => {
                    payload::<Empty>(parsed).and_then(|_| list_invitable(client_id, &mut state))
                }
                ClientMessageType::InviteUser => match payload::<InviteUser>(parsed) {
                    Ok(invite) => {
                        if crate::room::reject_saving(client_id, parsed.room.as_deref(), &state) {
                            return;
                        }
                        invite_user(client_id, &invite.user_id, &mut state)
                    }
                    Err(refusal) => Err(refusal),
                },
                ClientMessageType::AnswerInvite => payload::<AnswerInvite>(parsed)
                    .and_then(|answer| answer_invite(client_id, &answer, &mut state)),
                _ => Ok(()),
            }
        }
    };
    if let Err((code, message)) = result {
        send_error(client_id, state, code, message).await;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{handle_join_room, handle_remove_participant};
    use super::*;
    use crate::auth::JwtConfig;
    use crate::messaging::OutboundMessage;
    use crate::test_helpers;
    use crate::types::{PlayState, SaveReservation, ServerMessageType, WsMessage};
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc::Receiver;

    struct Fixture {
        state: SharedState,
        rx: HashMap<String, Receiver<OutboundMessage>>,
    }

    fn message(msg_type: ClientMessageType, room: &str, payload: Value) -> IncomingMessage {
        IncomingMessage {
            msg_type,
            room: Some(room.to_string()),
            client: None,
            payload: Some(payload),
            ts: 1,
            server_ts: None,
        }
    }

    fn jwt_config() -> Arc<JwtConfig> {
        Arc::new(JwtConfig {
            secret: "test-secret-with-at-least-32-characters".to_string(),
            audience: "OpenWatchParty".to_string(),
            issuer: "Jellyfin".to_string(),
            enabled: true,
        })
    }

    impl Fixture {
        /// The host in room `r1`, and `ana` and `bea` outside of it.
        async fn new() -> Self {
            let mut fixture = Self {
                state: test_helpers::create_state(),
                rx: HashMap::new(),
            };
            fixture.connect("host", "host").await;
            fixture.connect("ana", "ana").await;
            fixture.connect("bea", "bea").await;
            fixture.open("r1", "host").await;
            fixture
        }

        /// A connection of `user` that negotiated the feature and is not in
        /// "do not disturb".
        async fn connect(&mut self, id: &str, user: &str) {
            let (mut client, rx) =
                test_helpers::create_client_with_rx(user, &user.to_uppercase(), true);
            client.supports_direct_invites = true;
            client.supports_room_access = true;
            client.supports_room_moderation = true;
            client.supports_room_administrator = true;
            client.do_not_disturb = Some(false);
            client.session_expires_at = Some(crate::utils::now_ms() / 1000 + 3600);
            self.state
                .write()
                .await
                .clients
                .insert(id.to_string(), client);
            self.rx.insert(id.to_string(), rx);
        }

        async fn open(&self, room_id: &str, host: &str) {
            let mut state = self.state.write().await;
            state.clients.get_mut(host).unwrap().room_id = Some(room_id.to_string());
            state.rooms.insert(
                room_id.to_string(),
                test_helpers::create_room(room_id, host),
            );
        }

        async fn enter(&self, id: &str, room_id: &str) {
            let mut state = self.state.write().await;
            state.clients.get_mut(id).unwrap().room_id = Some(room_id.to_string());
            let room = state.rooms.get_mut(room_id).unwrap();
            room.clients.push(id.to_string());
        }

        async fn send(&self, id: &str, msg_type: ClientMessageType, payload: Value) {
            let parsed = message(msg_type, "r1", payload);
            handle_direct_invites(id, &parsed, &self.state).await;
        }

        async fn invite(&self, id: &str, user: &str) {
            self.send(
                id,
                ClientMessageType::InviteUser,
                json!({ "user_id": user }),
            )
            .await;
        }

        async fn answer(&self, id: &str, invite: &str, accept: bool) {
            self.send(
                id,
                ClientMessageType::AnswerInvite,
                json!({ "id": invite, "accept": accept }),
            )
            .await;
        }

        async fn join(&self, id: &str, room_id: &str) {
            let parsed = message(ClientMessageType::JoinRoom, room_id, json!({}));
            handle_join_room(id, &parsed, &self.state, &jwt_config()).await;
        }

        fn drain(&mut self, id: &str) -> Vec<WsMessage> {
            let rx = self.rx.get_mut(id).unwrap();
            std::iter::from_fn(|| test_helpers::recv_msg(rx)).collect()
        }

        fn drain_all(&mut self) {
            let ids: Vec<String> = self.rx.keys().cloned().collect();
            for id in ids {
                self.drain(&id);
            }
        }

        /// The payloads of the `msg_type` messages waiting for `id`.
        fn got(&mut self, id: &str, msg_type: ServerMessageType) -> Vec<Value> {
            self.drain(id)
                .into_iter()
                .filter(|m| m.msg_type == msg_type)
                .map(|m| m.payload.unwrap())
                .collect()
        }

        fn error(&mut self, id: &str) -> Option<String> {
            self.got(id, ServerMessageType::Error)
                .first()
                .map(|p| p["code"].as_str().unwrap().to_string())
        }

        async fn list(&mut self, id: &str) -> Vec<Value> {
            self.drain(id);
            self.send(id, ClientMessageType::ListInvitable, json!({}))
                .await;
            let mut lists = self.got(id, ServerMessageType::Invitable);
            assert_eq!(lists.len(), 1);
            lists.remove(0)["users"].as_array().unwrap().clone()
        }

        async fn listed(&mut self, id: &str) -> Vec<String> {
            self.list(id)
                .await
                .iter()
                .map(|u| u["user_id"].as_str().unwrap().to_string())
                .collect()
        }

        /// Invites `user` from the host and returns the invitation's id.
        async fn invited(&mut self, user: &str) -> String {
            self.drain(user);
            self.invite("host", user).await;
            let invites = self.got(user, ServerMessageType::RoomInvite);
            assert_eq!(invites.len(), 1);
            invites[0]["id"].as_str().unwrap().to_string()
        }
    }

    #[tokio::test]
    async fn the_list_has_one_entry_per_account_outside_the_room() {
        let mut f = Fixture::new().await;
        f.connect("ana-2", "ana").await;
        // Another tab of the host's account, and someone in another room.
        f.connect("host-2", "host").await;
        f.open("r2", "bea").await;

        assert_eq!(
            f.list("host").await,
            vec![
                json!({"user_id": "ana", "name": "ANA", "status": null, "can_invite": true}),
                json!({"user_id": "bea", "name": "BEA", "status": null, "can_invite": true}),
            ]
        );
        f.enter("ana-2", "r1").await;
        assert_eq!(f.listed("host").await, ["bea"]);
    }

    #[tokio::test]
    async fn hidden_accounts_are_neither_listed_nor_invited_and_look_the_same() {
        let cases: [fn(&mut ServerState); 7] = [
            |s| s.clients.get_mut("ana").unwrap().do_not_disturb = Some(true),
            |s| s.clients.get_mut("ana").unwrap().do_not_disturb = None,
            |s| s.clients.get_mut("ana").unwrap().supports_direct_invites = false,
            |s| s.clients.get_mut("ana").unwrap().session_expires_at = Some(1),
            |s| s.clients.get_mut("ana").unwrap().admin = true,
            |s| {
                let room = s.rooms.get_mut("r1").unwrap();
                room.blocked_users.insert("ana".into());
            },
            |s| {
                s.clients.remove("ana");
            },
        ];
        for hide in cases {
            let mut f = Fixture::new().await;
            hide(&mut *f.state.write().await);
            assert_eq!(f.listed("host").await, ["bea"]);
            f.invite("host", "ana").await;
            let errors = f.got("host", ServerMessageType::Error);
            assert_eq!(
                errors,
                vec![json!({"code": NOT_INVITABLE.0, "message": NOT_INVITABLE.1})]
            );
            assert!(f.drain("ana").is_empty());
        }
        for user in ["host", "nobody"] {
            let mut f = Fixture::new().await;
            f.invite("host", user).await;
            assert_eq!(f.error("host").as_deref(), Some("USER_NOT_INVITABLE"));
        }
    }

    #[tokio::test]
    async fn a_host_waiting_to_return_is_not_invitable() {
        let mut f = Fixture::new().await;
        f.state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .pending_host_reconnect = Some(crate::types::PendingHostReconnect {
            user_id: "ana".into(),
            user_name: "ANA".into(),
            generation: 1,
        });
        assert_eq!(f.listed("host").await, ["bea"]);
    }

    #[tokio::test]
    async fn do_not_disturb_in_one_connection_hides_the_account() {
        let mut f = Fixture::new().await;
        f.connect("ana-2", "ana").await;
        f.send(
            "ana-2",
            ClientMessageType::SetDoNotDisturb,
            json!({"on": true}),
        )
        .await;
        assert_eq!(f.listed("host").await, ["bea"]);
        f.send(
            "ana-2",
            ClientMessageType::SetDoNotDisturb,
            json!({"on": false}),
        )
        .await;
        assert_eq!(f.listed("host").await, ["ana", "bea"]);
    }

    #[tokio::test]
    async fn turning_on_do_not_disturb_closes_the_invitation() {
        let mut f = Fixture::new().await;
        let id = f.invited("ana").await;
        f.send(
            "ana",
            ClientMessageType::SetDoNotDisturb,
            json!({"on": true}),
        )
        .await;
        assert_eq!(
            f.got("ana", ServerMessageType::InviteClosed),
            vec![json!({"id": id, "join": false})]
        );
        f.answer("ana", &id, true).await;
        assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));
    }

    #[tokio::test]
    async fn only_the_host_or_the_administrator_may_list_and_invite() {
        let mut f = Fixture::new().await;
        f.enter("bea", "r1").await;
        for (id, code) in [("ana", "NOT_IN_ROOM"), ("bea", "HOST_PERMISSION_REQUIRED")] {
            f.send(id, ClientMessageType::ListInvitable, json!({}))
                .await;
            assert_eq!(f.error(id).as_deref(), Some(code));
            f.invite(id, "ana").await;
            assert_eq!(f.error(id).as_deref(), Some(code));
        }
        f.state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .administrator_user_id = Some("bea".into());
        assert_eq!(f.listed("bea").await, ["ana"]);
        f.drain_all();
        f.invite("bea", "ana").await;
        let invite = f.got("ana", ServerMessageType::RoomInvite).remove(0);
        assert_eq!(invite["from"], "BEA");
        assert_eq!(invite["from_user_id"], "bea");
        // Both the one who invited and the host see the new status.
        for id in ["host", "bea"] {
            let list = f.got(id, ServerMessageType::Invitable).remove(0);
            assert_eq!(list["users"][0]["status"], "invited");
            assert_eq!(list["users"][0]["can_invite"], false);
        }
    }

    #[tokio::test]
    async fn the_invitation_reaches_every_connection_that_takes_invitations() {
        let mut f = Fixture::new().await;
        f.connect("ana-2", "ana").await;
        f.connect("ana-3", "ana").await;
        f.state
            .write()
            .await
            .clients
            .get_mut("ana-3")
            .unwrap()
            .do_not_disturb = None;
        f.invite("host", "ana").await;

        for id in ["ana", "ana-2"] {
            let got = f.drain(id);
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].msg_type, ServerMessageType::RoomInvite);
            assert_eq!(got[0].room.as_deref(), Some("r1"));
            let mut payload = got[0].payload.clone().unwrap();
            assert!(payload.as_object_mut().unwrap().remove("id").is_some());
            assert_eq!(
                payload,
                json!({"room_name": "host's room", "from": "HOST", "from_user_id": "host",
                    "media_id": null, "expires_in_ms": 120_000})
            );
        }
        assert!(f.drain("ana-3").is_empty());
        assert!(f.drain("bea").is_empty());
    }

    #[tokio::test]
    async fn an_accepted_invitation_skips_the_approval_and_only_then() {
        let mut f = Fixture::new().await;
        f.connect("ana-2", "ana").await;
        f.state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .access
            .approval = true;
        let id = f.invited("ana").await;

        f.join("ana", "r1").await;
        assert!(!f.got("ana", ServerMessageType::JoinPending).is_empty());
        f.drain_all();

        f.answer("ana", &id, true).await;
        assert_eq!(
            f.got("ana", ServerMessageType::InviteClosed),
            vec![json!({"id": id, "join": true})]
        );
        assert_eq!(
            f.got("ana-2", ServerMessageType::InviteClosed),
            vec![json!({"id": id, "join": false})]
        );
        assert!(!f.got("host", ServerMessageType::Invitable).is_empty());

        f.answer("ana", &id, true).await;
        assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));

        f.join("ana", "r1").await;
        assert!(!f.got("ana", ServerMessageType::RoomState).is_empty());
        assert_eq!(f.listed("host").await, ["bea"]);
    }

    #[tokio::test]
    async fn a_full_room_stays_full() {
        let mut f = Fixture::new().await;
        f.state.write().await.limits.participants_per_room = 1;
        let id = f.invited("ana").await;
        f.answer("ana", &id, true).await;
        f.drain("ana");
        f.join("ana", "r1").await;
        assert_eq!(f.error("ana").as_deref(), Some("ROOM_FULL"));
    }

    #[tokio::test]
    async fn a_declined_invitation_shows_until_it_expires() {
        tokio::time::pause();
        let mut f = Fixture::new().await;
        let id = f.invited("ana").await;
        f.drain("host");
        f.answer("ana", &id, false).await;
        assert_eq!(
            f.got("ana", ServerMessageType::InviteClosed),
            vec![json!({"id": id, "join": false})]
        );
        let list = f.got("host", ServerMessageType::Invitable).remove(0);
        assert_eq!(list["users"][0]["status"], "declined");
        assert!(!f.state.read().await.rooms["r1"]
            .admitted_users
            .contains("ana"));
        f.answer("ana", &id, true).await;
        assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));

        tokio::time::advance(Duration::from_secs(120)).await;
        assert_eq!(f.list("host").await[0]["status"], Value::Null);
    }

    #[tokio::test]
    async fn another_account_or_an_unknown_id_is_expired() {
        let mut f = Fixture::new().await;
        let id = f.invited("ana").await;
        for invite in [id.as_str(), "unknown"] {
            f.drain("bea");
            f.answer("bea", invite, true).await;
            assert_eq!(f.error("bea").as_deref(), Some("INVITE_EXPIRED"));
        }
        assert!(f.state.read().await.rooms["r1"].admitted_users.is_empty());
    }

    #[tokio::test]
    async fn invitations_expire_after_two_minutes() {
        tokio::time::pause();
        let mut f = Fixture::new().await;
        let id = f.invited("ana").await;
        tokio::time::advance(Duration::from_secs(120)).await;
        f.drain("ana");
        f.answer("ana", &id, true).await;
        assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));
    }

    #[tokio::test]
    async fn a_saving_room_a_block_or_a_lost_role_refuses_the_answer() {
        let cases: [fn(&mut ServerState); 3] = [
            |s| {
                s.rooms.get_mut("r1").unwrap().saving = Some(SaveReservation {
                    generation: 1,
                    captured_at_ms: 0,
                    play_state: PlayState::Paused,
                    pending_play: None,
                    countdown: None,
                    countdown_pending: false,
                    deferred_disconnects: Default::default(),
                })
            },
            |s| {
                let room = s.rooms.get_mut("r1").unwrap();
                room.blocked_users.insert("ana".into());
            },
            |s| {
                // Whoever invited has lost the room.
                s.rooms.get_mut("r1").unwrap().host_id = "bea".into();
            },
        ];
        for change in cases {
            let mut f = Fixture::new().await;
            let id = f.invited("ana").await;
            change(&mut *f.state.write().await);
            f.drain("ana");
            f.answer("ana", &id, true).await;
            assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));
            assert!(f.state.read().await.rooms["r1"].admitted_users.is_empty());
        }
    }

    #[tokio::test]
    async fn closing_the_room_closes_its_invitations() {
        let mut f = Fixture::new().await;
        let id = f.invited("ana").await;
        crate::room::close_room_as_admin("r1", &f.state)
            .await
            .unwrap();
        assert_eq!(
            f.got("ana", ServerMessageType::InviteClosed),
            vec![json!({"id": id, "join": false})]
        );
        f.answer("ana", &id, true).await;
        assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));
    }

    #[tokio::test]
    async fn joining_by_any_way_closes_the_invitation() {
        let mut f = Fixture::new().await;
        f.connect("ana-2", "ana").await;
        let id = f.invited("ana").await;
        f.drain("ana-2");
        f.join("ana-2", "r1").await;
        for connection in ["ana", "ana-2"] {
            assert_eq!(
                f.got(connection, ServerMessageType::InviteClosed),
                vec![json!({"id": id, "join": false})]
            );
        }
    }

    #[tokio::test]
    async fn blocking_the_account_closes_its_invitation() {
        let mut f = Fixture::new().await;
        let id = f.invited("ana").await;
        // In the room, so the host can block it.
        f.enter("ana", "r1").await;
        let parsed = message(
            ClientMessageType::RemoveParticipant,
            "r1",
            json!({"id": "ana", "block": true}),
        );
        handle_remove_participant("host", &parsed, &f.state).await;
        assert_eq!(
            f.got("ana", ServerMessageType::InviteClosed),
            vec![json!({"id": id, "join": false})]
        );
    }

    #[tokio::test]
    async fn the_same_account_waits_a_minute_whoever_room_it_is() {
        tokio::time::pause();
        let mut f = Fixture::new().await;
        f.connect("host-2", "host").await;
        f.open("r2", "host-2").await;
        f.enter("bea", "r1").await;
        f.state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .administrator_user_id = Some("bea".into());
        let first = f.invited("ana").await;

        // The same person from another room, and another one in the same room.
        for id in ["host-2", "bea"] {
            f.drain(id);
            f.invite(id, "ana").await;
            assert_eq!(f.error(id).as_deref(), Some("INVITE_TOO_SOON"));
        }
        // Still so after the room is closed and another one opened.
        crate::room::close_room_as_admin("r1", &f.state)
            .await
            .unwrap();
        f.open("r1", "host").await;
        f.drain("host");
        f.invite("host", "ana").await;
        assert_eq!(f.error("host").as_deref(), Some("INVITE_TOO_SOON"));

        tokio::time::advance(Duration::from_secs(60)).await;
        let second = f.invited("ana").await;
        assert_ne!(first, second);
    }

    #[tokio::test]
    async fn inviting_again_replaces_the_invitation() {
        tokio::time::pause();
        let mut f = Fixture::new().await;
        let first = f.invited("ana").await;
        tokio::time::advance(Duration::from_secs(60)).await;
        f.drain("ana");
        f.invite("host", "ana").await;
        let got = f.drain("ana");
        assert_eq!(got[0].payload, Some(json!({"id": first, "join": false})));
        assert_eq!(got[1].msg_type, ServerMessageType::RoomInvite);
        f.answer("ana", &first, true).await;
        assert_eq!(f.error("ana").as_deref(), Some("INVITE_EXPIRED"));
    }

    #[tokio::test]
    async fn one_person_and_one_room_send_ten_invitations_a_minute() {
        let mut f = Fixture::new().await;
        for n in 0..11 {
            f.connect(&format!("u{n}"), &format!("u{n}")).await;
        }
        for n in 0..10 {
            f.invited(&format!("u{n}")).await;
        }
        f.drain("host");
        f.invite("host", "u10").await;
        assert_eq!(f.error("host").as_deref(), Some("INVITE_TOO_SOON"));
        let list = f.list("host").await;
        assert!(list.iter().all(|u| u["can_invite"] == false));

        // Neither the room through another person, nor the person through
        // another room.
        f.enter("bea", "r1").await;
        f.connect("host-2", "host").await;
        f.open("r2", "host-2").await;
        f.state
            .write()
            .await
            .rooms
            .get_mut("r1")
            .unwrap()
            .administrator_user_id = Some("bea".into());
        for id in ["bea", "host-2"] {
            f.drain(id);
            f.invite(id, "u10").await;
            assert_eq!(f.error(id).as_deref(), Some("INVITE_TOO_SOON"));
        }
    }

    #[tokio::test]
    async fn inviting_is_activity_and_listing_is_not() {
        tokio::time::pause();
        let mut f = Fixture::new().await;
        let before = f.state.read().await.rooms["r1"].last_activity;
        tokio::time::advance(Duration::from_secs(5)).await;
        f.list("host").await;
        assert_eq!(f.state.read().await.rooms["r1"].last_activity, before);
        f.invite("host", "ana").await;
        assert!(f.state.read().await.rooms["r1"].last_activity > before);
    }

    #[tokio::test]
    async fn malformed_payloads_and_clients_without_the_feature_are_refused() {
        let mut f = Fixture::new().await;
        for (msg_type, payload) in [
            (ClientMessageType::SetDoNotDisturb, json!({"on": "true"})),
            (ClientMessageType::SetDoNotDisturb, json!([true])),
            (ClientMessageType::ListInvitable, json!({"all": true})),
            (ClientMessageType::ListInvitable, json!([])),
            (ClientMessageType::InviteUser, json!({"user_id": 1})),
            (
                ClientMessageType::InviteUser,
                json!({"user_id": "ana", "from": "x"}),
            ),
            (ClientMessageType::AnswerInvite, json!({"id": "x"})),
        ] {
            f.send("host", msg_type, payload).await;
            assert_eq!(f.error("host").as_deref(), Some("INVALID_INVITE_PAYLOAD"));
        }
        f.state
            .write()
            .await
            .clients
            .get_mut("host")
            .unwrap()
            .supports_direct_invites = false;
        f.invite("host", "ana").await;
        assert_eq!(f.error("host").as_deref(), Some("INVALID_INVITE_PAYLOAD"));
        assert!(f.drain("ana").is_empty());
    }
}
