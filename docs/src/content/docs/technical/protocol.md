---
title: "WebSocket Protocol Specification"
---

<span id="websocket-protocol-specification" class="legacy-anchor"></span>

## Overview

WatchTogether uses a JSON-over-WebSocket protocol for real-time communication between clients and the session server.

**Endpoint:** `ws(s)://<host>:3000/ws`

## Protocol Version

The WebSocket protocol has its own version, independent of the product release. The current version is `1`.

| Version | Status | Notes |
|---------|--------|-------|
| `1` | Current | Initial negotiated version. |

**Negotiation:** clients declare their version in the `protocol_version` field of the `auth` message. A missing field is treated as `1`, so clients that predate negotiation keep working. The server echoes `protocol_version` in `auth_success` only when the client declared one, which keeps the previous `auth_success` payload for older clients. The version is also reported by `GET /health` (`protocol_version`) and by the plugin's `/OpenWatchParty/Token` response.

**Mismatch policy:** the server only speaks version `1`. A declared version other than `1`, or a malformed `protocol_version`, is rejected with an `error` whose code is `PROTOCOL_VERSION_UNSUPPORTED`; the WebSocket is then closed with close code `1008`.

**Compatibility rules:**

- Protocol version 1 supports additive, feature-negotiated message extensions. Clients advertise supported features in `auth`; `auth_success.features` acknowledges the server-supported subset. Current extensions include `host_transfer`, `participant_status`, `participant_tracks`, `shared_playback_control`, `room_moderation`, `room_permissions`, `media_queue`, `queue_suggestions`, `queue_stop`, `away`, `start_when_ready`, `chat_history`, `chat_typing`, `user_avatars`, `app_heartbeat`, `room_access` and `direct_invites`.
- The web client validates known message and payload schemas strictly. An unknown server message type or unknown field is warned about and dropped by the client; the session continues. An unknown client request type receives `UNKNOWN_MESSAGE_TYPE`. Do not assume new fields on an existing payload are ignored by every client.
- A server may send an optional extension only to clients that advertised the corresponding feature, or use a new message whose absence leaves legacy behavior intact. Version 1 remains unchanged for these additive extensions; changing an existing field's meaning or removing/retyping it requires a compatibility review and protocol version change.

The minimum supported client protocol version is `1`.

## Message Format

All messages follow this structure:

```json
{
  "type": "message_type",
  "room": "room_id",
  "client": "client_id",
  "payload": { ... },
  "ts": 1678900000000,
  "server_ts": 1678900000100
}
```

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `type` | string | Yes | Message type |
| `room` | string | No | Room ID (if applicable) |
| `client` | string | No | Sender client ID |
| `payload` | object | No | Message-specific data |
| `ts` | number | Yes | Client timestamp (ms since epoch) |
| `server_ts` | number | No | Server timestamp (added by server) |

## Client → Server Messages

### `auth`

Authenticate with a JWT token (if authentication is enabled), declare the client protocol version, and advertise optional features.

```json
{
  "type": "auth",
  "payload": {
    "token": "eyJhbGciOiJIUzI1NiIs...",
    "protocol_version": 1,
    "features": ["host_transfer", "participant_status", "participant_tracks", "shared_playback_control", "room_moderation", "room_permissions", "media_queue", "queue_suggestions", "queue_stop", "away", "start_when_ready", "chat_history", "chat_typing", "user_avatars", "app_heartbeat", "room_access", "direct_invites"]
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Required | Description |
|---------------|------|----------|-------------|
| `token` | string | No | JWT issued by the `/OpenWatchParty/Token` endpoint |
| `protocol_version` | number | No | Client protocol version; defaults to `1` when omitted |
| `features` | array of strings | No | Optional client capabilities. The server currently recognizes `host_transfer`, `participant_status`, `participant_tracks`, `shared_playback_control`, `room_moderation`, `room_permissions`, `media_queue`, `queue_suggestions`, `queue_stop`, `away`, `start_when_ready`, `chat_history`, `chat_typing`, `user_avatars`, `app_heartbeat`, `room_access` and `direct_invites` |

On a protocol version mismatch the server answers with `error` (`PROTOCOL_VERSION_UNSUPPORTED`) and closes the connection.
Unknown feature names, non-string array entries, and a non-array `features` value are ignored. A client is eligible to become host only when it declared `host_transfer`, gets participant ids only when it declared `room_moderation`, and gets `queue_state` only when it declared `media_queue`, gets `queue_details` only when it declared `queue_suggestions`, `queue_stop` only when it declared `queue_stop`, and [`away`](#away) only when it declared `away`; the web client sends the [room queue](#room-queue) messages only to a server that acknowledged the corresponding feature. The web client sends `participant_status` to a server that declared `participant_status`, or one that already sent `participant_statuses` for its room. A client gets `start_state` only when it declared `start_when_ready`, and the web client sends `readiness` and `start_now` (see [Start when ready](#start-when-ready)) only to a server that acknowledged it. `direct_invites` is acknowledged only to a signed session whose token allows it (see [Direct invitations](#direct-invitations)).
A joining client gets the last 50 chat messages only when it declared `chat_history`; history is sent before `start_state` so loading it does not replace the new SERVER lines.

### `list_rooms`

Request the list of active rooms.

```json
{
  "type": "list_rooms",
  "ts": 1678900000000
}
```

**Response:** `room_list`

### `create_room`

Create a new watch party room.

```json
{
  "type": "create_room",
  "payload": {
    "name": "Movie Night",
    "start_pos": 0.0,
    "media_id": "abc123def456"
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `name` | string | Room display name |
| `start_pos` | number | Initial position (seconds) |
| `media_id` | string | Jellyfin media ID (optional) |

**Response:** `room_state`

A server with [room limits](/operations/configuration/#room-limits) may answer `error` with `ROOM_LIMIT_REACHED` or `USER_ROOM_LIMIT_REACHED` instead: the client stays where it was and its own room stays open.

**Effects:**
- Client becomes host
- After `room_state`, the host receives `room_capabilities` and `room_permissions` for the features it negotiated, then its `participant_list`, `participant_statuses` and `participant_tracks`
- Members that negotiated `media_queue` receive the initial `queue_state`; members that negotiated `queue_suggestions` then receive their `queue_details`
- A host that negotiated `queue_stop` then receives `queue_stop`; so does one resuming a saved session
- Last, a host that negotiated `away` receives `away` with nobody in it; so does one resuming a saved session
- Broadcast `room_list` to all clients

### `join_room`

Join an existing room.

```json
{
  "type": "join_room",
  "room": "uuid-room-id",
  "ts": 1678900000000
}
```

A client that lost its connection adds `payload.previous_client_ids`, up to 8 ids: the last one the room confirmed and those of later rejoins that were lost before the room answered. The server takes out first, as if it had just dropped, each of those connections that is still in the room, when both were authenticated as the same Jellyfin user, and closes it: the user isn't in the room twice and a host keeps its role. Any other id is ignored, and a join refused for its invite ticket replaces nothing.

**Response:** `room_state`

**Effects:**
- Client added to `room.clients`
- Client removed from `room.ready_clients`
- Broadcast `participants_update` to other participants
- Broadcast `participant_list`, then `participant_statuses` and `participant_tracks`, to everyone in the room, including the new client
- Send `room_capabilities` to negotiated members; this reports whether the current host also supports shared guest playback
- Send `room_permissions` to the new client if it negotiated the feature
- Send the new client `queue_state` if it negotiated `media_queue`, then its `queue_details` if it negotiated `queue_suggestions`
- Send the new client `queue_stop` if it negotiated the feature, whether the mark is set or not
- Send the new client `chat_history` if it negotiated `chat_history` and the room has messages
- Last, send `away` to the new client if it negotiated the feature, or to every member with it when the client is [away again](#set_away)
- Broadcast `room_list` to all clients, with the room's new count (and the previous room's, when the client moved)

### `leave_room`

Leave the current room. If `room` is supplied, it must match the client's current
room; a mismatching leave is ignored. This prevents a late cancellation from
leaving a room the client has since joined or created. Omitting `room` leaves the
current room as before.

```json
{
  "type": "leave_room",
  "room": "uuid-room-id",
  "ts": 1678900000000
}
```

**Effects:**
- If the host leaves and another member declared `host_transfer`: promote the earliest-joined supporting member, preserve media and playback state, clear `pending_play`, and broadcast `client_left`, `host_changed`, then `participant_list`, `participant_statuses` and `participant_tracks`
- If the host leaves and no remaining member supports transfer, or the room is empty: close the room and broadcast `room_closed` as before
- Otherwise: broadcast `client_left`, then `participant_list`, `participant_statuses` and `participant_tracks` (the leaving client's status and tracks are dropped)
- Broadcast `room_list` to all

A non-host WebSocket disconnect has the same room behavior as `leave_room`. When a
transfer-capable host disconnects, the server reserves the host role for 10 seconds,
keyed by the authenticated Jellyfin user ID. A new connection for that user can join
the room during the grace period and reclaim the role with its new client ID. If the
grace period expires first, the server promotes the earliest transfer-capable member,
or closes the room when no such member remains. An explicit `leave_room` still
transfers or closes the room immediately. A disconnect broadcasts `room_list` only
when the client was in a room.

### `remove_participant`

Remove one participant, or remove and block every connection for that participant's
account. The sender's current room is used. The Owner may target guests and the
Administrator; the Administrator may target guests only.

```json
{
  "type": "remove_participant",
  "payload": { "id": "uuid-client-id", "block": true },
  "ts": 1678900000000
}
```

Both `id` (string) and `block` (boolean) are required, and unknown payload fields
are rejected. A plain removal affects only that connection and it may immediately
join again. A block stores the target's non-empty user id for the lifetime of the
room, removes every connection with that user id, cancels a pending host reclaim
for it, and cannot be undone. The host cannot target itself and cannot block an
empty user id or its own account, though another connection of the host's account
may be removed without blocking.

Removed clients receive `room_closed` with reason "The host removed you from the
room"; blocked clients receive "The host removed you from the room and blocked you
from rejoining". Blocking also revokes the account's previous room admission and
prevents it from requesting approval again. A blocked user's `join_room` is refused with `BLOCKED_FROM_ROOM`,
with a valid invite ticket and as a host reclaim too. Rooms that block the authenticated user are omitted from every
`room_list` sent to that user.

In insecure mode the user id is the value declared by the client. A block therefore
holds only for clients that continue to declare the same value.

### `set_room_administrator`

The Owner may assign exactly one authenticated participant whose client negotiated
`room_administrator`, or revoke that participant's role. The role belongs to the
participant's Jellyfin account and applies to its compatible connections. A second
assignment requires revoking the current Administrator first.

```json
{
  "type": "set_room_administrator",
  "payload": { "participant_id": "uuid-client-id", "enabled": true },
  "ts": 1678900000000
}
```

The server checks the participant's current membership and account identity while
changing the room state. Only the Owner may send this action.
If the Administrator is disconnected, the Owner can revoke the stored role with
`{"user_id":"jellyfin-user-id","enabled":false}` instead of `participant_id`.
The server accepts this only when the ID matches the current Administrator account.

### `close_room`

Explicitly close the current room. The message has no payload.

```json
{
  "type": "close_room",
  "ts": 1678900000000
}
```

Only the current host may close a room. Success broadcasts `room_closed` with reason `Host closed the room` and removes every member. A guest receives `HOST_PERMISSION_REQUIRED`; a client outside a room receives `NOT_IN_ROOM`. Either error leaves the room unchanged.

### `ready`

Indicate client is ready to receive playback commands.

```json
{
  "type": "ready",
  "room": "uuid-room-id",
  "payload": {
    "media_id": "abc123def456"
  },
  "ts": 1678900000000
}
```

**Effects:**
- Client added to `room.ready_clients`
- If `pending_play` exists and `all_ready()`: triggers scheduled play
- A `ready` whose `media_id` names another item than the room's was sent before the room moved to another queue item: it is ignored

### `player_event`

Send a playback event. Guests may send `play` and `pause` only when both they and the current host negotiated `shared_playback_control` in `auth`. A guest may send `seek` when the room's `seek` permission is enabled: its position is used, its `play_state` is ignored in favor of the room's current state, and every other member (including the host) receives the event. Guest `buffering` and `state_update` remain host only. Refused guest commands receive `HOST_PERMISSION_REQUIRED`.

The server sends `room_capabilities` with `{ "features": ["shared_playback_control"] }` (or an empty array) only to clients that negotiated this extension. It follows room creation/join, host transfer/reclaim and authentication changes. Legacy clients receive no new fields or message types. A new client uses shared controls only after both the server acknowledgement and the room announcement; otherwise it keeps the guest seek/play lock and private pause behavior.

```json
{
  "type": "player_event",
  "room": "uuid-room-id",
  "payload": {
    "action": "play",
    "position": 120.5
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `action` | string | `"play"`, `"pause"`, `"seek"`, or `"buffering"` |
| `position` | number | Current position (seconds) |

**Behavior by action:**

| Action | Server Behavior |
|--------|-----------------|
| `play` | If `all_ready()`: broadcast with `target_server_ts = now + 1000ms` (`+ 3000ms` when it counts down, see [Start when ready](#start-when-ready)). Otherwise: create `pending_play` |
| `pause` | Broadcast with `target_server_ts = now + 300ms` |
| `seek` | Broadcast with `target_server_ts = now + 300ms` |
| `buffering` | Broadcast with `target_server_ts = now + 300ms` (treat as paused) |

**Effects:**
- Updates `room.state`
- Starts a monotonic command-cooldown deadline (`command_cooldown_until`)
- Broadcasts the canonical event in server order; negotiated play/pause senders receive it too as an acknowledgement. Applying it must suppress playback-event feedback. Legacy host senders retain their previous exclusion behavior.

A guest's `play` or `pause` holds the room's play state: until its cooldown ends, a host `state_update` with the other play state is ignored, since the host sent it before applying the command. For a pending play the hold lasts until it starts, then for the same cooldown. Any host `player_event` ends the hold.

`PendingPlay` retains the initiating client ID. Both readiness completion and the readiness timeout emit the scheduled event under that ID, including the sender in the broadcast. Readiness updates do not turn a guest's play into a host command.

Unless it is a permitted `seek`, a guest command cannot move the room: a guest's `play` or `pause` position is replaced by where the room is (the last position, moved on by the time since it took effect while playing).

### `set_room_permissions`

The current host sets the guest permissions for its current room. The payload is
strict: all three boolean fields are required and unknown fields are rejected.

```json
{
  "type": "set_room_permissions",
  "payload": {
    "seek": true,
    "change_media": false,
    "edit_queue": true
  },
  "ts": 1678900000000
}
```

An unauthenticated client receives `AUTHENTICATION_REQUIRED`, malformed payloads
receive `INVALID_PERMISSIONS_PAYLOAD`, a client outside a room receives
`NOT_IN_ROOM`, and a guest receives `HOST_PERMISSION_REQUIRED`. An unchanged
value is ignored. A change is broadcast as `room_permissions` only to room
members that negotiated the feature.

New rooms start with every permission `false`. The host can always seek, change
media and edit the queue. These settings do not affect `queue_add`,
`queue_countdown`, `set_queue_stop`, `close_room`, `start_now`, invites, or host transfer; their
existing host and readiness rules remain in force.

### `state_update`

Periodic playback state update (host only).

```json
{
  "type": "state_update",
  "room": "uuid-room-id",
  "payload": {
    "position": 125.3,
    "play_state": "playing"
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `position` | number | Current position (seconds) |
| `play_state` | string | `"playing"` or `"paused"` |

**Server filtering:**

- A changed `play_state` is accepted immediately unless it conflicts with an active guest-command hold; the server uses monotonic deadlines for that hold.
- If `play_state` is unchanged, the server ignores updates during the 2-second monotonic command cooldown or within 500 ms of the last accepted state update.
- Unchanged-state position updates that move backward by 0.5–2 seconds or forward by less than 0.5 seconds are filtered as HLS jitter or insignificant movement.

### `ping`

Latency measurement and clock synchronization.

```json
{
  "type": "ping",
  "payload": {
    "client_ts": 1678900000000
  },
  "ts": 1678900000000
}
```

**Response:** `pong`. Pings are available before authentication. Only a
`client_ts` representable as an unsigned 64-bit integer is echoed; extra payload
fields and the request's `room` and `client` fields are not reflected. A missing
or invalid `client_ts` produces a bounded pong without a `payload` field. The web
client discards that pong as a schema error and logs a warning; normal clock-sync
pings always include a valid timestamp.

### `heartbeat`

Answers the server's `heartbeat`, with an empty payload and no response. The web
client sends it from the message handler itself, so a hidden tab's throttled
timers don't delay it.

### `chat_message`

Send a text message to the room.

```json
{
  "type": "chat_message",
  "room": "uuid-room-id",
  "payload": {
    "text": "Hello everyone!"
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `text` | string | Message text (max 500 characters) |

**Effects:**
- Message broadcast to all clients in the room (including sender)
- The room keeps its last 50 messages for members who join later (`chat_history`); they go with the room when it closes
- Rate limited by existing 30 msg/sec limit

**Error responses:**
- `"Chat message cannot be empty"` - Empty or whitespace-only text
- `"Chat message too long (max 500 characters)"` - Text exceeds limit
- `"Room ID required for chat"` - Missing room ID

### `chat_typing`

Says that this member started or stopped typing in the chat. Only accepted from a client that declared `chat_typing`; it is ephemeral, never stored, and anything invalid (not a member, no boolean `active`) is dropped without an error.

```json
{
  "type": "chat_typing",
  "room": "uuid-room-id",
  "payload": { "active": true },
  "ts": 1678900000000
}
```

**Effects:**
- Relayed as `chat_typing` to the other members that declared `chat_typing`
- A start is relayed at most once every 2 s per client; a stop always is. Clients send a start at most every 3 s while typing, and a stop when the field empties or the message is sent

### `participant_status`

Report how this client is doing, for the room's participants list. Informational only: it never changes playback.

```json
{
  "type": "participant_status",
  "payload": {
    "status": "in_sync"
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `status` | string | One of `playing`, `paused` (the host), `in_sync`, `catching_up`, `buffering`, `loading`, `blocked` (autoplay blocked: needs to press Play), `not_watching` |

**Effects:**
- The status is stored for the client's current room; a change is sent to the room as `participant_statuses`
- An unknown status, extra fields, an unchanged status, or a client outside a room are ignored silently (no error)
- A room gets at most one `participant_statuses` every 250 ms for status changes: the first change is sent at once, and later changes within the 250 ms are sent together when they end, with the latest statuses
- The web client sends it only to a server that sent `participant_statuses` for its room (an older server answers unknown types with an error), once a status has held for a second, and again after reconnecting

### `participant_tracks`

Report the audio and subtitle tracks this client plays, for the others to see in the participants list. Informational only: nothing changes anyone's tracks. Sent only to a server that acknowledged the `participant_tracks` feature.

```json
{
  "type": "participant_tracks",
  "payload": {
    "media_id": "09a5f21d9ff1211e52063842163eb2e0",
    "audio": { "title": "Español (doblaje)", "language": "spa" },
    "subtitle": { "language": "spa", "forced": true }
  },
  "ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `media_id` | string | The Jellyfin item the tracks belong to (32 hexadecimal digits) |
| `audio`, `subtitle` | object or null | The track, or `null` for none (subtitles off). Each one has only these optional fields: `title` (the stream's title, 1 to 100 characters, no control characters; trimmed), `language` (its language code, 1 to 16 letters, digits or hyphens) and `forced` (boolean) |

**Effects:**
- The tracks are stored for the client's current room; a change is sent to the room as `participant_tracks`
- A malformed payload, an unchanged report, or a client outside a room are ignored silently (no error)
- The web client reads its own tracks from its Jellyfin session (`GET /Sessions?deviceId=`) every 5 seconds at most, and at once for a new item, and sends them when they change, once per room and connection

### Room queue

`queue_add`, `queue_remove`, `queue_move`, `queue_advance` and `queue_countdown` change the server-authoritative room queue, bounded by count to `MAX_QUEUE_ITEMS` items (20 by default, at most 100), watched ones included. This count limit is not a byte-size or process-memory bound. The host may send every command. A guest may send `queue_advance` when `change_media` is enabled, and `queue_remove` or `queue_move` when `edit_queue` is enabled. Guest `queue_add` and `queue_countdown` remain host-only, as does `set_queue_stop` (below), which the room's Administrator may also send. Other members get `HOST_PERMISSION_REQUIRED`, a client outside a room `NOT_IN_ROOM`, and a malformed payload `INVALID_QUEUE_PAYLOAD`. A command that changes nothing (an item already queued, an unknown id, the room's own item, a countdown already running) is ignored without an error. Members that declared `media_queue` get the result as `queue_state` (see below).

`queue_suggest`, `queue_dismiss` and `queue_availability` may be sent by any authenticated room member, without a feature check. Malformed payloads receive `INVALID_QUEUE_PAYLOAD`, and a member outside a room receives `NOT_IN_ROOM`.

```json
{
  "type": "queue_add",
  "payload": {
    "items": [{ "id": "0123456789abcdef0123456789abcdef", "title": "S1:E2 · The Storm" }]
  },
  "ts": 1678900000000
}
```

| Message | Payload | Effect |
|---------|---------|--------|
| `queue_add` | `items`: 1 to `MAX_QUEUE_ITEMS`, or to 20 when that is lower, `{ id, title, series? }`. `id` is a Jellyfin item id like `media_id` (32 hexadecimal characters); `title` is cleaned like a name and cut to 100 characters; `series`, optional, is the Jellyfin id of an episode's series. The server keeps it to tell whether the next item goes on the same series and never sends it back in `queue_state` | Appends the items not queued yet. A full queue evicts its oldest watched item for each new item; the current and upcoming items are not evicted. Items that still do not fit are left out. Each item actually appended drops a suggestion with the same id |
| `queue_remove` | `id` | Removes an item other than the room's own |
| `queue_move` | `id`, `to` (the item's new index) | Moves an upcoming item to another upcoming place; the room's item and the watched ones keep theirs |
| `queue_advance` | `id` | Moves the room to that queued item |
| `queue_countdown` | `start` (boolean) | Starts a 10-second countdown toward the next item, or cancels it |
| `set_queue_stop` | `stop` (boolean), no other fields | Sets or clears the room's [stop mark](#queue_stop), which keeps the room on its current item |
| `queue_suggest` | `{ id, title, series? }`, validated like one `queue_add` item | Appends a suggestion with the sender's current display name, unless the id is queued or suggested already or there are already 10 suggestions |
| `queue_dismiss` | `id` | Removes a suggestion when sent by the host or by the member who suggested it; otherwise it is ignored |
| `queue_availability` | `missing`: 0 to 110 item ids | Replaces this member's report of queued or suggested items their Jellyfin user cannot open; the report is forgotten when they leave |

**Moving to another item** (`queue_advance`, or a countdown that ends):
- The room's `media_id` becomes the item's; the position goes back to 0, paused, and the ready set is cleared
- A pending play at 0, started by the host, plays the room once every member sent `ready` for the new item, or when the usual wait for them ends (see [Start when ready](#start-when-ready)); it counts down unless the previous and the new item have the same `series`
- Every member gets `room_state` with the new `media_id`, so clients without `media_queue` follow it as on joining; members with `media_queue` then get `queue_state`, and every client gets `room_list`
- The stop mark is cleared; if it was set, members with `queue_stop` get `queue_stop` with `stop: false` after `room_state` and `queue_state`
- Until that pending play starts, the host's position updates and play events don't move it, because they may still describe the previous item; a pause still cancels it

**Countdown:** the deadline and its timer live on the server, so a host tab that the browser slows down in the background doesn't delay the move. A generation identifies each scheduled countdown; canceling, replacing or ending it invalidates its task, so an older timer cannot move the room later. It starts only toward a next item and never while the stop mark is set. It ends when the host cancels it, when the stop mark is set (`queue_state` and then `queue_stop` are sent), on any move to another item, when the next item is removed, or when the server accepts a `pause` from the host or a guest (members with `media_queue` then get `queue_state` right after that `player_event`). The host's web client starts it when its video reaches the credits (Jellyfin's `Outro` media segment) or, at the latest, 15 seconds before the end: Jellyfin closes the player when a video ends, which takes the member out of the room, so the room moves on while the video still plays. It cancels it when its video pauses or the host seeks back before the credits, and doesn't start it while a room play or pause is on its way to its player. Clearing the stop mark starts no countdown: the host asks for it.

### `set_away`

"Be right back": the member steps out, or is back. Any room member may send it, without permissions.

```json
{
  "type": "set_away",
  "payload": { "away": true },
  "ts": 1678900000000
}
```

The payload takes `away` (boolean) and no other fields; otherwise the server answers `INVALID_AWAY_PAYLOAD`, and a client outside a room gets `NOT_IN_ROOM`. The same value again, or a second change by the same member within a second, is ignored without an error. A change counts as room activity, but being away doesn't stop an idle room from being closed. While the session is being saved it gets `ROOM_SAVE_IN_PROGRESS`, and who is away is not saved.

The host, the room's Administrator, and a guest that shares playback control with the host pause and resume the room by it; anyone else is only marked as away, and nothing is paused or played.

- **Stepping out** from a playing room, or one with a pending play, pauses it for everyone, as a `pause` does: it ends the pending play and the up-next countdown. The `player_event` has no `client` and also reaches the sender. The host's `state_update` sent before it applied the pause doesn't start the room again.
- **Coming back:** when nobody is away any more and the room was playing (or about to) as the first one left, it plays from its position for everyone, with the countdown, waiting for members that aren't ready as any play does. A room that was already paused stays paused.
- **Any play** (an accepted `player_event` `play`, the host's `state_update` turning to `playing`, `start_now` on a pending play, or a move to another item) ends the wait: nobody is away any more.
- **Leaving**, being removed or blocked forgets the member, and the room stays paused. A member whose **connection drops** (the host too) is taken off the list the same way, but if that user joins again before anyone plays, it is away again.

### Direct invitations

The host, or the room's Administrator, sees who has Jellyfin Web open and invites them to the room. It is the only message a person can send to another outside a room.

The `direct_invites` feature is acknowledged only when the client asked for it, the server requires authentication, and the session token carries the boolean claim `direct_invites: true` (the plugin's setting; absent or `false` is off, and administrator tokens don't carry it). It is decided again on every `auth`. A client without it is never listed or invited, and any of these four messages from it gets `INVALID_INVITE_PAYLOAD`. So does a payload that isn't an object with exactly the fields shown.

```json
{ "type": "set_do_not_disturb", "payload": { "on": false }, "ts": 1678900000000 }
{ "type": "list_invitable", "payload": {}, "ts": 1678900000000 }
{ "type": "invite_user", "payload": { "user_id": "jellyfin-user-id" }, "ts": 1678900000000 }
{ "type": "answer_invite", "payload": { "id": "uuid-invite-id", "accept": true }, "ts": 1678900000000 }
```

- **`set_do_not_disturb`:** each connection sends it after every `auth_success`, and when it changes. Until then the connection is neither listed nor invited (a "do not disturb" already on stays on when the same account authenticates again). Turning it on closes the account's unanswered invitations with `invite_closed`.
- **Who is listed:** an account with at least one connection that has the feature, a valid session and "do not disturb" off; with no connection in "do not disturb"; with no connection in the room, and not the host whose return the room waits for; not blocked from the room; and not the one asking. Administrator connections of the plugin page don't count. Members of another room are listed.
- **`list_invitable` and `invite_user`:** only the host or the Administrator; a guest gets `HOST_PERMISSION_REQUIRED`, and a client outside a room `NOT_IN_ROOM`. `invite_user` counts as room activity, `list_invitable` doesn't. While the session is being saved, `invite_user` gets `ROOM_SAVE_IN_PROGRESS`.
- **`USER_NOT_INVITABLE`** is the one answer for someone offline, blocked, in "do not disturb", already in the room, oneself or unknown, so it tells these apart for nobody.
- **`INVITE_TOO_SOON`:** the same account was invited less than 60 seconds ago from this room, or by this person from any room; or this person, or this room, sent 10 invitations in the last minute. Closing the room or answering doesn't reset this.
- **Expiry:** an invitation lasts 2 minutes. Inviting again replaces it: `invite_closed` for the old one, then a new `room_invite`.
- **`answer_invite`:** `INVITE_EXPIRED` is the one answer for an unknown, expired or already answered id, another account's invitation, a room that is closed or being saved, an invited account that was blocked, or an inviter who is no longer the host or the Administrator. Accepting admits the account, so its `join_room` skips the [room approval](#join_room); nothing else changes, and a full room stays full. The client sends `join_room` only after `invite_closed` with `join: true`.
- An invitation is closed with `invite_closed` (`join: false`) when its account joins the room by any way or is blocked from it, and when the room closes. Invitations are kept in memory only.

### Start when ready

With `start_when_ready`, a play waits until every member can play, and the clients show who the room waits for and why.

- **A member is ready** once it sent `ready` for the room's media and its last `readiness` didn't say otherwise. A member without the feature counts as before: `ready` only.
- **How long a play waits:** 20 seconds when the member who asked for it negotiated the feature, 2 seconds otherwise (an older client would show nothing while it waits). Then it starts without the members still not ready. A member that leaves stops being awaited, and a pending play starts as soon as the others are ready. A pause cancels the wait; the host leaving does too.
- **Countdown:** the play that starts the room's item is scheduled 3 seconds ahead instead of 1, when the member who asked for it negotiated the feature: the room's first play when it was created paused (a host state update that reports playing starts the item too), and after a move to another queued item, unless that item goes on the same `series` as the previous one. Members without the feature start at the same `target_server_ts`, without a countdown.
- **Position:** nobody's video moves during such a wait or countdown, so the `player_event` carries `server_ts` equal to its `target_server_ts`, and members play on from `position` at that moment. When the member who asked doesn't have the feature, `server_ts` is when it asked, as for any other play: its video kept playing.

#### `readiness`

Why this client can't play yet, or that it can. Sent when it changes.

```json
{ "type": "readiness", "room": "uuid-room-id", "payload": { "ready": false, "reason": "transcoding" }, "ts": 1678900000000 }
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `ready` | boolean | Whether the client can play now |
| `reason` | string | Only when `ready` is `false`: `loading` (the room's media isn't shown yet), `transcoding` (it comes through the server's HLS), `buffering` (the video stalls or seeks) or `autoplay_blocked` (the browser stopped the last play) |

A `ready` for the room's media ends `loading` and `transcoding`. A malformed payload gets `INVALID_READY`, and a client outside a room `NOT_IN_ROOM`.

#### `start_now`

Starts a waiting play at once, without the members not ready yet. Payload `{}`. Members who may play send it: the host, or a guest when the host and the guest negotiated `shared_playback_control`; others get `HOST_PERMISSION_REQUIRED`, a non-member `NOT_ROOM_MEMBER`, and any other payload `INVALID_PLAYBACK_PAYLOAD`. With nothing waiting it does nothing.

## Server → Client Messages

### `client_hello`

Sent immediately after WebSocket connection, before the client authenticates.
Its envelope `server_ts` lets the web client establish an initial clock offset
while JWT token acquisition or authentication is still in progress.

```json
{
  "type": "client_hello",
  "client": "uuid-client-id",
  "payload": {
    "client_id": "uuid-client-id"
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `auth_success`

Sent after a successful `auth` with a JWT, and for feature-aware clients in insecure mode.

```json
{
  "type": "auth_success",
  "client": "uuid-client-id",
  "payload": {
    "user_name": "Alice",
    "protocol_version": 1,
    "features": ["host_transfer", "participant_status", "participant_tracks", "shared_playback_control", "room_moderation", "room_permissions", "media_queue", "queue_suggestions", "queue_stop", "away", "start_when_ready", "chat_history", "chat_typing", "user_avatars", "app_heartbeat", "room_access", "direct_invites"]
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

`protocol_version` is present only when the client declared it in `auth`; the server echoes the negotiated version.
`features` is present only when the client declared the field. It contains the subset supported by the server, so malformed or unknown declarations produce an empty array. Feature-aware insecure clients receive the same acknowledgement after identity handling.

### `room_list`

List of active rooms.

```json
{
  "type": "room_list",
  "payload": [
    {
      "id": "uuid-room-id",
      "name": "Movie Night",
      "count": 3,
      "media_id": "abc123def456"
    }
  ],
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

Rooms that block the receiving user's id are omitted.

| Field | Type | Description |
|-------|------|-------------|
| `approval` | boolean | Whether joining needs the host's approval; only for clients that negotiated `room_access` |
| `host_user_id` | string | The host's Jellyfin user id, for its avatar; only for clients that negotiated `user_avatars`, and only while the host is connected |
| `host_name` | string | The host's name, under the same conditions as `host_user_id` |

### `room_state`

Full room state. Sent after `create_room` or `join_room`, and to every member when the room moves to another [queue](#room-queue) item.

```json
{
  "type": "room_state",
  "room": "uuid-room-id",
  "client": "uuid-client-id",
  "payload": {
    "name": "Movie Night",
    "host_id": "uuid-host-id",
    "participant_count": 3,
    "media_id": "abc123def456",
    "state_server_ts": 1678900000000,
    "target_server_ts": null,
    "state": {
      "position": 120.5,
      "play_state": "playing"
    }
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `room_capabilities`

Room-specific capabilities for clients that advertised
`shared_playback_control`. Sent after room creation or join, after the host
changes or reclaims the role, and when authentication changes negotiated
capabilities. `features` contains `shared_playback_control` only when the
current host also supports it; otherwise it is an empty array. The server does
not send this message to legacy clients or clients that did not advertise the
feature. This announcement is additive in protocol version 1.

```json
{
  "type": "room_capabilities",
  "room": "uuid-room-id",
  "payload": { "features": ["shared_playback_control"] },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `room_permissions`

The room's current guest permissions, sent only to clients that advertised
`room_permissions`: after they create or join a room, after a host changes to a
client without the feature and the permissions reset, and after the host changes
them. It is a separate message so strictly validating legacy `room_state`
payloads remain unchanged.

```json
{
  "type": "room_permissions",
  "room": "uuid-room-id",
  "payload": {
    "seek": false,
    "change_media": false,
    "edit_queue": false
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `participants_update`

Participant count update.

```json
{
  "type": "participants_update",
  "room": "uuid-room-id",
  "payload": {
    "participant_count": 4
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `participant_list`

Display names of the room's participants, in join order. Sent to the host when the room is created, and to everyone in the room after a client joins or leaves.

```json
{
  "type": "participant_list",
  "room": "uuid-room-id",
  "payload": {
    "participants": [
      { "id": "uuid-client-id", "name": "Alice", "is_host": true },
      { "id": "uuid-client-id", "name": "Bob", "is_host": false }
    ]
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `participants[].id` | string | Participant client id (the same id used by `client_left` and `host_changed`); present only for recipients that negotiated `room_moderation` |
| `participants[].name` | string | Display name of the participant |
| `participants[].is_host` | boolean | Whether the participant is the room host |
| `participants[].user_id` | string | Participant's Jellyfin user id, for its avatar (`/Users/{id}/Images/Primary`); present only for recipients that negotiated `user_avatars` and for authenticated members |

Recipients that did not negotiate `room_moderation` receive the legacy entries with
only `name` and `is_host`, because older clients reject unknown fields. It is a
separate message so that `room_state`, `participants_update` and `client_left` keep
their payloads: clients validate those strictly. A client that does not know
`participant_list` ignores it, and the web client keeps showing the participant
count until it receives one.

### `host_changed`

Sent before the updated `participant_list` when host transfer succeeds or when the
same authenticated host reclaims the role after reconnecting.

```json
{
  "type": "host_changed",
  "room": "uuid-room-id",
  "payload": {
    "host_id": "uuid-new-host-id",
    "host_name": "Bob"
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

Clients from 0.6.0 treat an unknown message type as an invalid schema and stop processing that message, so they safely ignore `host_changed`. They are never selected as the new host because they did not declare `host_transfer`.

### `room_administrator`

Sent only to clients that negotiated `room_administrator`, after joining and whenever
the role or the matching connections change. `participant_ids` lists the active
connections of the Administrator's account; `user_id` is `null` when the slot is free.
Legacy `participant_list` payloads remain unchanged.

```json
{
  "type": "room_administrator",
  "room": "uuid-room-id",
  "payload": { "user_id": "jellyfin-user-id", "participant_ids": ["uuid-client-id"] },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

On voluntary departure or after the Owner's reconnection grace expires, a connected
Administrator with `host_transfer` takes ownership before the normal successor.

### `participant_statuses`

Each participant's last reported `participant_status`, in the same order as the latest `participant_list`. Sent right after every `participant_list` and to the whole room whenever a status change.

```json
{
  "type": "participant_statuses",
  "room": "uuid-room-id",
  "payload": {
    "statuses": ["playing", null]
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `statuses[]` | string or null | The participant's status, or `null` if they have not reported one (an older client, say) |

It is a separate message because `participant_list` rejects unknown fields: clients that do not know `participant_statuses` ignore it. The web client ignores a list of statuses whose length does not match its participants list.

### `participant_tracks`

Each participant's last reported `participant_tracks`, in the same order as the latest `participant_list`. Sent right after every `participant_statuses` that follows a `participant_list`, and to the whole room whenever a member's tracks change.

```json
{
  "type": "participant_tracks",
  "room": "uuid-room-id",
  "payload": {
    "tracks": [
      { "media_id": "09a5f21d9ff1211e52063842163eb2e0", "audio": { "title": "Español (doblaje)", "language": "spa" }, "subtitle": null },
      null
    ]
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `tracks[]` | object or null | The participant's report, as it sent it (title trimmed, `media_id` in lowercase), or `null` if they have not sent one |

Clients that do not know it ignore it, as for `participant_statuses`. The web client ignores a list whose length does not match its participants list, and shows only reports for the room's current item.

### `queue_state`

The room's authoritative [queue](#room-queue), sent only to members that declared `media_queue`: after each change, on creating the room and on joining it (after `room_state`, participant list/statuses, `room_capabilities` and `room_permissions`), and after a move to another item (after `room_state`).

```json
{
  "type": "queue_state",
  "room": "uuid-room-id",
  "payload": {
    "items": [
      { "id": "0123456789abcdef0123456789abcdef", "title": "S1:E1 · Pilot" },
      { "id": "fedcba9876543210fedcba9876543210", "title": "S1:E2 · The Storm" }
    ],
    "current": 0,
    "last_added": "fedcba9876543210fedcba9876543210",
    "countdown_until": 1678900010000
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `items` | array | Up to 100 `{ id, title }` (the server keeps at most `MAX_QUEUE_ITEMS`, unless a saved session held more), watched ones first |
| `current` | number or null | Index of the room's `media_id` in `items`, or `null` when it isn't queued |
| `last_added` | string or null | The last item `queue_add` appended, or `null` before the first. It stays after that item is removed: the host's web client fills the queue on from it, so an episode the host removed doesn't come back after a reload or a host change |
| `countdown_until` | number or null | Server time (ms) at which the room moves to the next item, or `null` |

### `queue_stop`

The room's stop mark ("finish after this one"), sent only to members that declared `queue_stop`: when it changes, and always, set or not, to a member creating, joining or resuming the room (after `queue_state`). It is a message of its own because older clients reject unknown fields in `queue_state`.

```json
{
  "type": "queue_stop",
  "room": "uuid-room-id",
  "payload": { "stop": true },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

The host or the room's Administrator sets it with `set_queue_stop` (see [Room queue](#room-queue)); a guest receives `HOST_PERMISSION_REQUIRED` whatever its permissions. Setting the value it already has is ignored. The mark survives a host change, is cleared when the room moves to another item (by `queue_advance` too), and is not part of a saved session.

### `away`

Who is away (see [`set_away`](#set_away)), in the order they left, sent only to members that declared `away`: when it changes, and always, empty or not, to a member creating, joining or resuming the room, at the end of its initial messages. `returned` is the name of the member who came back with this change, and `null` otherwise.

```json
{
  "type": "away",
  "room": "uuid-room-id",
  "payload": { "members": [{ "client": "uuid-client-id", "name": "Ana" }], "returned": null },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `invitable`

The accounts that can be invited (see [Direct invitations](#direct-invitations)), one entry each, sorted by name, at most 100. It answers `list_invitable`, and goes to the host and the Administrator that have the feature after an invitation or its answer. `status` is `"invited"` while an invitation to this room waits for an answer, `"declined"` after a refusal until 2 minutes after it was sent, and `null` otherwise. `can_invite` is `false` when `invite_user` would get `INVITE_TOO_SOON` from this recipient.

```json
{
  "type": "invitable",
  "room": "uuid-room-id",
  "payload": { "users": [{ "user_id": "jellyfin-user-id", "name": "Ana", "status": null, "can_invite": true }] },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `room_invite`

An invitation, sent to every connection of the invited account that has the feature and "do not disturb" off. `from` is the name in the inviter's signed token.

```json
{
  "type": "room_invite",
  "room": "uuid-room-id",
  "payload": {
    "id": "uuid-invite-id",
    "room_name": "Alice's room",
    "from": "Alice",
    "from_user_id": "jellyfin-user-id",
    "media_id": "32-hex-item-id",
    "expires_in_ms": 120000
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

`media_id` is `null` when the room has no item.

### `invite_closed`

The invitation is over, sent to every connection of the invited account that has the feature. `join` is `true` only for the connection that accepted it. An invitation that just expires sends nothing: the client counts `expires_in_ms`.

```json
{
  "type": "invite_closed",
  "room": "uuid-room-id",
  "payload": { "id": "uuid-invite-id", "join": false },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `queue_details`

Suggestions and item availability, sent only to members that declared `queue_suggestions`. It follows every `queue_state`, is sent after a suggestion is added or dismissed, after a visible availability change, and after a reporting member leaves. The payload is built for each recipient.

```json
{
  "type": "queue_details",
  "room": "uuid-room-id",
  "payload": {
    "suggestions": [{ "id": "0123456789abcdef0123456789abcdef", "title": "The Storm", "by": "Ana", "mine": false }],
    "unavailable": [{ "id": "0123456789abcdef0123456789abcdef", "names": ["Ana"], "you": false }]
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

`suggestions` keeps suggestion order; optional `series` is present only when supplied, and `mine` uses the suggester's stable user id (or client id when no user id exists). `unavailable` follows queue order and then suggestion order and omits items nobody currently reports. It lists each other reporting account once in room join order, using the user id to deduplicate rather than the display name. If any connection of the recipient's account reports an item missing, `you` is true and that account is excluded from `names`. Connections without a user id remain distinct by client id. Reports for ids no longer queued or suggested are ignored.

### `start_state`

A play the room holds for its members ([Start when ready](#start-when-ready)), sent only to members that declared `start_when_ready`.

```json
{
  "type": "start_state",
  "room": "uuid-room-id",
  "payload": {
    "state": "waiting",
    "position": 1300.5,
    "waiting_for": [{ "client": "uuid-client-id", "name": "Ana", "reason": "transcoding" }],
    "deadline_server_ts": 1678900020000
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| `state` | Other fields | Sent |
|---------|--------------|------|
| `waiting` | `position` (where the play starts), `waiting_for` (the members not ready, in the room's order, with their `reason`), `deadline_server_ts` (when it starts anyway) | When a play starts waiting, and again when the list or a reason changes, a member joins or a member leaves |
| `starting` | `target_server_ts`, `countdown` (boolean), `without` (the members still not ready, as in `waiting_for`) | When a waiting play is scheduled, before its `player_event`; and after the `player_event` of a play that counts down without waiting |
| `idle` | none | When a pause or the host leaving ends the wait |

### `player_event`

Playback command relayed from host.

```json
{
  "type": "player_event",
  "room": "uuid-room-id",
  "payload": {
    "action": "play",
    "position": 120.5,
    "target_server_ts": 1678900001000
  },
  "ts": 1678900000000,
  "server_ts": 1678900001000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `action` | string | `"play"`, `"pause"`, `"seek"`, or `"buffering"` |
| `position` | number | Reference position (seconds) |
| `target_server_ts` | number | Target server timestamp for execution |

**Client processing:**
1. Enable `isSyncing` lock (2s)
2. Calculate adjusted position with elapsed time
3. Schedule action at `target_server_ts`

### `state_update`

Periodic state update relayed from host.

```json
{
  "type": "state_update",
  "room": "uuid-room-id",
  "payload": {
    "position": 125.3,
    "play_state": "playing"
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

### `room_closed`

Room was closed because the host explicitly closed it, a Jellyfin administrator
closed it from the plugin page (reason `Server administrator closed the room`), it stayed
paused and unused for `ROOM_IDLE_TIMEOUT_MINUTES` (reason `The room was closed because nobody used it`), no
transfer-capable member remained after the host left or after its reconnect grace
period expired, or the room became empty. A participant removed by the host gets it too, alone, with one of
the exact moderation reasons documented under [`remove_participant`](#remove_participant).

```json
{
  "type": "room_closed",
  "ts": 1678900000000
}
```

### `client_left`

A participant left the room.

```json
{
  "type": "client_left",
  "room": "uuid-room-id",
  "client": "uuid-left-client-id",
  "payload": {
    "participant_count": 2
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `participant_count` | number | Updated participant count after the client left |

### `heartbeat`

Sent every 20 s, with an empty payload, to clients that declared
`app_heartbeat`, instead of a WebSocket ping. They answer it with a `heartbeat`.
For them only application messages count as activity: a proxy can answer a
WebSocket ping for a client that is already gone.

### `pong`

Response to ping. The optional payload contains only an unsigned 64-bit
`client_ts` copied from the request; `server_ts` in the envelope is the server
clock sample. If `client_ts` is missing, malformed or outside that range, the
server omits the payload entirely. The web client's strict schema validator
warns and drops such a pong, so it is not used as a clock sample. The server
never reflects arbitrary payload fields or request `room`/`client` identifiers.

```json
{
  "type": "pong",
  "payload": {
    "client_ts": 1678900000000
  },
  "ts": 1678900000050,
  "server_ts": 1678900000050
}
```

**Client-side RTT calculation:**
```javascript
const rtt = Date.now() - payload.client_ts;
const serverOffset = server_ts + (rtt / 2) - Date.now();
```

### `chat_message`

Chat message broadcast from server.

```json
{
  "type": "chat_message",
  "room": "uuid-room-id",
  "client": "uuid-sender-id",
  "payload": {
    "username": "Alice",
    "text": "Hello everyone!"
  },
  "ts": 1678900000000,
  "server_ts": 1678900000050
}
```

| Payload Field | Type | Description |
|---------------|------|-------------|
| `username` | string | Sender's display name |
| `text` | string | Message text |
| `user_id` | string | Sender's Jellyfin user id, only for clients that declared `user_avatars` (absent without authentication) |

Text such as `@Alice` is a mention: clients highlight it and, when the mention names the reader, show it as such. The server does not interpret it.

**Client processing:**
1. Add message to local chat history (max 100 messages)
2. If chat panel not visible, increment unread badge
3. Render message in chat UI

### `chat_typing`

Someone else in the room started (`active: true`) or stopped typing. Sent only to clients that declared `chat_typing`; `client` is the typing member. Clients hide a start that is not renewed within 5 s.

```json
{
  "type": "chat_typing",
  "room": "uuid-room-id",
  "client": "uuid-sender-id",
  "payload": { "username": "Alice", "active": true },
  "ts": 1678900000000,
  "server_ts": 1678900000050
}
```

### `chat_history`

The room's last chat messages (up to 50, oldest first), sent once to a member that declared `chat_history`, right after it joins (after `room_state`, the participant list and statuses, `room_capabilities` and `queue_state`). Not sent when the room has none.

```json
{
  "type": "chat_history",
  "room": "uuid-room-id",
  "payload": {
    "messages": [
      { "client": "uuid-client-id", "username": "Franco", "text": "Starting in a minute", "server_ts": 1678899990000, "own": false }
    ]
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

| Entry Field | Type | Description |
|-------------|------|-------------|
| `client` | string | The sender's client id when it sent the message (a reconnection gives it a new one) |
| `username` | string | The sender's name, as in `chat_message` |
| `text` | string | The message |
| `server_ts` | number | When the server relayed it |
| `own` | boolean | Whether the joiner's user sent it, from this or an earlier connection (the server compares Jellyfin user ids) |
| `user_id` | string | The sender's Jellyfin user id, only for a joiner that negotiated `user_avatars` |

### `error`

Error response.

```json
{
  "type": "error",
  "payload": {
    "code": "ROOM_NOT_FOUND",
    "message": "Error description"
  },
  "ts": 1678900000000,
  "server_ts": 1678900000000
}
```

`payload.code` is a stable machine-readable identifier in `SCREAMING_SNAKE_CASE`.
`payload.message` remains present for display and compatibility with existing clients.

| Code | Meaning |
|------|---------|
| `AUTHENTICATION_REQUIRED` | Authentication is required or the token is missing |
| `AUTHENTICATION_FAILED` | Token validation failed |
| `AUTHENTICATION_EXPIRED` | The authenticated session expired; the WebSocket is then closed |
| `AUTHENTICATION_TIMEOUT` | Authentication was not completed in time; the WebSocket is then closed |
| `PROTOCOL_VERSION_UNSUPPORTED` | The declared `protocol_version` is unsupported or malformed; the WebSocket is then closed |
| `RATE_LIMITED` | The message rate limit was exceeded; the WebSocket is then closed |
| `MESSAGE_TOO_LARGE` | The WebSocket message exceeds the protocol size limit |
| `UNSUPPORTED_MESSAGE_FORMAT` | The client sent a non-text message, including a binary message |
| `INVALID_JSON` | The text message is not a valid protocol JSON envelope |
| `UNKNOWN_MESSAGE_TYPE` | The message `type` is unknown |
| `ROOM_ID_REQUIRED` | A room-scoped operation omitted `room` |
| `ROOM_NOT_FOUND` | The requested room does not exist |
| `ROOM_FULL` | The requested room reached its participant limit |
| `ROOM_LIMIT_REACHED` | `create_room` or `resume_saved_session` (as `saved_session_error`) with the server at `MAX_ROOMS` open rooms; nothing changes |
| `USER_ROOM_LIMIT_REACHED` | The same, with the account hosting `MAX_ROOMS_PER_USER` rooms |
| `NOT_ROOM_MEMBER` | The client is not a member of the requested room |
| `HOST_PERMISSION_REQUIRED` | A non-host client sent a `seek`, a `buffering` event, a `state_update`, `close_room`, `remove_participant` or a queue message |
| `INVALID_PLAYBACK_PAYLOAD` | A playback payload is absent, malformed, or outside accepted bounds |
| `NOT_IN_ROOM` | `leave_room`, `close_room`, `remove_participant`, `set_away` or a queue message was sent while the client had no room |
| `INVALID_READY` | A `ready` transition is missing required room context |
| `INVALID_CHAT_PAYLOAD` | The chat payload does not contain a string `text` field |
| `CHAT_MESSAGE_EMPTY` | Chat text is empty |
| `CHAT_MESSAGE_TOO_LONG` | Chat text exceeds the configured limit |
| `INVALID_QUEUE_PAYLOAD` | A queue message's payload is absent, malformed, or outside accepted bounds |
| `INVALID_AWAY_PAYLOAD` | A `set_away` payload is absent, malformed, or has unknown fields |
| `INVALID_INVITE_PAYLOAD` | A [direct invitation](#direct-invitations) message is malformed, or the client doesn't have `direct_invites` |
| `USER_NOT_INVITABLE` | `invite_user` named an account that can't be invited now; the reason isn't given |
| `INVITE_TOO_SOON` | The account was invited too recently, or too many invitations were sent |
| `INVITE_EXPIRED` | The invitation answered is no longer available |
| `INVALID_MODERATION_PAYLOAD` | A `remove_participant` payload is missing, malformed, or has unknown fields |
| `INVALID_ADMINISTRATOR_PAYLOAD` | A `set_room_administrator` payload is missing or malformed |
| `ADMINISTRATOR_ALREADY_ASSIGNED` | The room already has an Administrator |
| `PARTICIPANT_NOT_FOUND` | The requested participant is no longer a room member |
| `INVALID_MODERATION_TARGET` | The host targeted itself or tried to block an empty or host-owned user id |
| `BLOCKED_FROM_ROOM` | The authenticated user's id is blocked from the requested room |
| `ADMIN_PERMISSION_REQUIRED` | A connection that did not authenticate with an administrator token sent `admin_close_room` |
| `ADMIN_CONNECTION_RESTRICTED` | An administrator connection sent anything other than `auth`, `ping` or `admin_close_room` |

## Sequence Diagram: Complete Session

```
Client A                    Server                    Client B
    │                          │                          │
    ├── WebSocket connect ────►│                          │
    │◄─── client_hello ────────┤                          │
    │◄─── room_list ───────────┤                          │
    │                          │                          │
    ├── create_room ──────────►│                          │
    │◄─── room_state ──────────┤                          │
    │                          ├─── room_list (broadcast) │
    │                          │                          │
    │                          │◄── WebSocket connect ────┤
    │                          ├─── client_hello ────────►│
    │                          ├─── room_list ───────────►│
    │                          │                          │
    │                          │◄── join_room ────────────┤
    │◄─ participants_update ───┤─── room_state ──────────►│
    │◄─ participant_list ──────┼─── participant_list ────►│
    │◄─── room_list ───────────┼─── room_list ───────────►│
    │                          │                          │
    │                          │◄── ready ────────────────┤
    │                          │                          │
    ├── player_event (play) ──►│                          │
    │                          │   all_ready() = true     │
    │◄─ player_event ──────────┼─── player_event ────────►│
    │   target_ts = T+1000     │   target_ts = T+1000     │
    │                          │                          │
    │   [T+1000ms]             │                [T+1000ms]│
    │   video.play()           │              video.play()│
    │                          │                          │
    ├── state_update ─────────►│                          │
    │                          ├─── state_update ────────►│
    │                          │                          │
    ├── ping ─────────────────►│                          │
    │◄─── pong ────────────────┤                          │
    │                          │                          │
    ├── close_room ───────────►│                          │
    │                          ├─── room_closed ─────────►│
    │◄─── room_list ───────────┼─── room_list ───────────►│
    │                          │                          │
```

## Invite Links

A host can share a short-lived invite link instead of asking guests to pick the room from the room list. The link carries a room-scoped **invite ticket**; it never contains the Jellyfin API token or the session JWT.

### Minting a ticket

The session server exposes an HTTP endpoint beside `/health`:

```http
POST /invite
Authorization: Bearer <session JWT>
Content-Type: application/json

{ "room_id": "uuid-room-id", "ttl_seconds": 3600 }
```

| Field | Type | Description |
|-------|------|-------------|
| `room_id` | string | Room the ticket is scoped to; the caller must be its host |
| `ttl_seconds` | number | Requested lifetime; optional. Clamped to 60-86400 seconds, default 3600 |

The endpoint is rate limited per authenticated user. Responses:

| Status | Body | Description |
|--------|------|-------------|
| 200 | `{ "ticket": "...", "expires_at": 1678903600 }` | Ticket minted; `expires_at` is Unix seconds |
| 401 | `{ "error": "Authentication required" }` | Missing or invalid session JWT |
| 403 | `{ "error": "Only the room host can create invite links" }` | The caller is not the room host |
| 404 | `{ "error": "Room not found" }` | The room does not exist (or has closed) |
| 429 | `{ "error": "Rate limit exceeded" }` | Too many ticket requests from this user, or 1024 other users are already within their 60-second windows |
| 503 | `{ "error": "..." }` | Invite links require a shared JWT secret |

The ticket is an HS256 JWT signed with the session server's shared secret:

| Claim | Description |
|-------|-------------|
| `room` | Room the ticket is scoped to |
| `typ` | Token marker: `invite` (a session token is rejected as an invite and vice versa) |
| `nonce` | Unique ticket identifier |
| `aud`, `iss`, `iat`, `exp` | Standard claims; the ticket expires at `exp` and cannot be extended |

### Joining with a ticket

`join_room` accepts an optional `invite_ticket` payload field:

```json
{
  "type": "join_room",
  "room": "uuid-room-id",
  "payload": {
    "user_name": "Ana",
    "invite_ticket": "eyJhbGciOiJIUzI1NiIs..."
  },
  "ts": 1678900000000
}
```

The session server validates the signature, the expiry **and** the room before joining. Failures use the existing error codes and leave the client's membership untouched:

| Condition | Error code | Message |
|-----------|------------|---------|
| Malformed, tampered or unverifiable ticket | `AUTHENTICATION_FAILED` | `Invalid invite ticket` |
| Ticket minted for a different room | `AUTHENTICATION_FAILED` | `Invite ticket does not match this room` |
| Expired ticket | `AUTHENTICATION_EXPIRED` | `Invite ticket has expired` |
| Room closed after minting | `ROOM_NOT_FOUND` | `Room not found` (normal join path) |

A valid ticket does not bypass the normal join rules: a full room still answers `ROOM_FULL`, and a closed room is still rejected by the room lookup.

### Client link format

The web client opens the Jellyfin Web root with the ticket in a query parameter:

```
https://jellyfin.example/web/?owp_invite=<ticket>
```

The client reads `owp_invite` on load, waits for the WebSocket authentication to finish, then sends `join_room` for the room named in the ticket and removes the parameter from the URL. Invalid or expired tickets show a toast and leave the client on the normal room list.

## Room access (`room_access`)

Clients advertise `room_access` in `auth.features`; supporting servers echo it in
`auth_success.features`. Both settings default to false and are independent.
Access settings are never logged. This extension adds these client payloads:

| Message | Payload | Authorization |
| --- | --- | --- |
| `create_room` | Existing fields, optional `access: {"approval": true, "unlisted": false}` | Authenticated; access ignored without negotiation |
| `set_room_access` | `{"approval": true, "unlisted": false}` | Negotiated host |
| `cancel_join` | `{}` | Negotiated requester, withdraws its request anywhere |
| `answer_join` | `{"id": "request UUID", "admit": true}` | Negotiated host; unknown id ignored |

Both access keys must be booleans, both are required, and no other access keys
are accepted. Invalid create access creates no room. Invalid access settings
return `INVALID_ACCESS_PAYLOAD`; non-host updates return
`HOST_PERMISSION_REQUIRED`, and updates outside a room return `NOT_IN_ROOM`.
The three new request types are ignored without negotiation.

| Server message | Payload | Recipient |
| --- | --- | --- |
| `room_access` | `{"approval": true, "unlisted": false}` | Negotiated members |
| `join_requests` | `{"requests": [{"id": "UUID v4", "name": "Guest"}]}` | Negotiated host only, including empty lists |
| `join_pending` | `{"host_name": "Host"}` | Requester |
| `join_rejected` | `{"reason": "rejected", "host_name": "Host"}` | Requester |

All four messages have the room id in the envelope's `room` field.
`room_access` follows `room_state` on create/join, and is also sent on changes
and host changes. Hosts receive `join_requests` on create, promotion, reclaim,
and every request list change. Requests remain in arrival order, at most 20;
repeat joins resend `join_pending` without duplicating. A Jellyfin account has
one request per room: a newer connection takes it over, keeping its id and
place, and the older one gets reason `unavailable`. A request in another room is
withdrawn first. With authentication the name is always the token's;
`user_name` in `join_room` and `create_room` only counts without it. Too many
waiting requests return `ROOM_FULL`.

Approval defers membership until admitted. The room remembers the non-empty
Jellyfin user id of everyone who becomes a member for its lifetime. Returning
admitted users, existing members, valid invite tickets and reclaiming hosts
bypass approval. Empty user ids are never remembered. Legacy clients receive
`ROOM_APPROVAL_REQUIRED`: "This room asks the host's approval to join. Update
WatchTogether to ask to join." Admission uses normal joining, including
capacity checks, leaving an earlier room and normal join messages. Turning
off approval admits the waiting list in order; overflow receives `ROOM_FULL`.
Rejection removes the request and sends reason `rejected`. Closing a room by
any path sends reason `closed`; disconnecting requesters are removed. When a
host without this feature takes over, approval turns off, waiting requests get
reason `unavailable`, and members receive updated access. Unlisted stays set.

Room lists exclude unlisted rooms for everyone, including members. An unlisted
room can still be joined by id. Lists are built per negotiated recipient group:
feature clients receive an extra boolean `approval` on each entry; legacy
clients receive exactly the previous schema. Only authenticated clients receive
lists. Changes to room access rebroadcast lists, including appearance/removal.

<span id="persistent-room-sessions-178" class="legacy-anchor"></span>

## Persistent room sessions

The optional `persistent_rooms` feature is advertised only when the server has
configured storage and JWT authentication is enabled. Every operation is private
to the verified Jellyfin account, independent of socket IDs. Insecure identities
and clients that did not negotiate the feature cannot use it. Legacy room,
participant and error messages retain their existing payloads.

Client requests have strict payloads and a nonempty `request_id` of at most 64
bytes. Listing and saving accept only `request_id`; resuming and discarding also
require `id`, an opaque saved-session UUID:

```json
{"type":"list_saved_sessions","payload":{"request_id":"request-1"},"ts":0}
{"type":"save_room_session","payload":{"request_id":"request-2"},"ts":0}
{"type":"resume_saved_session","payload":{"request_id":"request-3","id":"saved-session-uuid"},"ts":0}
{"type":"discard_saved_session","payload":{"request_id":"request-4","id":"saved-session-uuid"},"ts":0}
```

`saved_sessions` returns `{request_id, sessions}`. Each entry contains `id`,
`name`, `media_id`, `media_title`, `position`, `queue_count`, `saved_at_ms`,
`expires_at_ms` (nullable) and `active`. It never includes account IDs, admission
lists or signing material. An active entry cannot be resumed or discarded.

`saved_session_result` confirms `{request_id, action, id}` after a mutation
completes; a successful resume additionally includes `room_id`. The saved-session
ID is stable, while a resumed room has a fresh live room ID and fresh invites.

`saved_session_error` contains `{request_id, code, message}`. Codes include
`INVALID_SAVED_SESSION_PAYLOAD`, `SAVED_SESSION_UNAVAILABLE`,
`SAVED_SESSION_NOT_FOUND`, `SAVED_SESSION_CAPACITY`, `SAVED_SESSION_BUSY`,
`SAVED_SESSION_PERMISSION_REQUIRED` and `SAVED_SESSION_ALREADY_IN_ROOM`.
Clients must correlate request IDs and discard responses belonging to previous
connection/account generations. A transport loss after a committed mutation is
resolved by listing again, not by assuming that an unacknowledged save failed.

For clients negotiating `persistent_rooms`, a successful explicit `leave_room`
also returns `room_left` with the departed live room in the envelope and an empty
payload. This acknowledgement lets the client leave an existing room before
requesting resume without treating local UI reset as proof of server departure.
Legacy clients receive no new departure acknowledgement.

<span id="active-rooms-for-administrators-186" class="legacy-anchor"></span>

## Active rooms for administrators

The plugin page shows Jellyfin administrators the open rooms and lets them close
any of them. It uses the same `/ws` endpoint as the players, so it works behind
a proxy that only forwards `/ws` and `/invite`.

### Administrator token

`GET /OpenWatchParty/AdminToken` (Jellyfin elevation required) returns a token
with the session claims plus `"typ": "admin"`, valid for 300 seconds. It is
signed like session tokens (HS256 secret or the active RS256 pairing key). The
session server accepts it only as an administrator token, and session tokens
never carry `typ`, so neither can stand in for the other. Without
authentication (insecure development mode) there are no administrator
connections: an `auth` that declares `room_dashboard` gets
`AUTHENTICATION_REQUIRED`.

The page sends a normal `auth` with that token and declares the
`room_dashboard` feature:

```json
{"type":"auth","payload":{"token":"<admin token>","protocol_version":1,"features":["room_dashboard"]},"ts":0}
```

`auth_success.features` echoes `["room_dashboard"]` only to administrator
connections; a server without this feature does not echo it. A connection does
not change kind: an administrator token on a session connection, or a session
token on an administrator connection, fails with `AUTHENTICATION_FAILED`. The
page refreshes the token with another `auth` before it expires, like players do.

An administrator connection never joins a room and does not receive
`room_list`. It may send only `auth`, `ping` and `admin_close_room`; anything
else returns `ADMIN_CONNECTION_RESTRICTED`.

### `admin_rooms` (server → administrator)

Sent right after the administrator's `auth_success`, after each
`admin_close_room`, and every 2 seconds when the rooms changed.

```json
{
  "type": "admin_rooms",
  "payload": {
    "server_now_ms": 1678900000000,
    "rooms": [
      {
        "room_id": "room-uuid",
        "name": "Movie night",
        "opened_at_ms": 1678896100000,
        "owner": { "user_id": "jellyfin-user-id", "name": "Ana" },
        "participants": [
          { "user_id": "jellyfin-user-id", "name": "Ana" },
          { "user_id": "other-user-id", "name": "Luz" }
        ],
        "media_id": "jellyfin-item-id",
        "playing": true
      }
    ]
  },
  "ts": 1678900000000
}
```

| Field | Type | Description |
|-------|------|-------------|
| `server_now_ms` | number | Server time when the snapshot was built, to show how long each room has been open |
| `rooms[]` | array | Every open room, oldest first |
| `opened_at_ms` | number | When the room was created or resumed (Unix ms) |
| `owner` | object or null | The host's account; while the host reconnects, the account the room waits for |
| `participants` | array | Members in order of arrival |
| `media_id` | string or null | The room's Jellyfin item |
| `playing` | boolean | Whether the room is playing |

### `admin_close_room` (administrator → server)

```json
{"type":"admin_close_room","payload":{"room_id":"room-uuid"},"ts":0}
```

Closes the room like the host's `close_room`: members receive `room_closed`
with reason `Server administrator closed the room`, everyone gets the new
`room_list`, and administrators get the new `admin_rooms`. A missing `room_id`
returns `ROOM_ID_REQUIRED`, an unknown room `ROOM_NOT_FOUND`, and a room being
saved `ROOM_SAVE_IN_PROGRESS` (the room stays). A saved session is not touched.
A non-administrator connection gets `ADMIN_PERMISSION_REQUIRED`.
