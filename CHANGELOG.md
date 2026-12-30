# Changelog

## [Unreleased]

## [1.1.0] - 2026-12-30

Invite people who have Jellyfin open, pause the room while someone steps away,
and stop after the current item. Tested on Jellyfin 12.1 and 12.4, with target
ABI `12.0.0.0`; the WebSocket protocol remains version 1. Update the plugin and
the session server together. From this version on, 1.0 gets no more fixes.

### Added

- **Direct invitations:** the host or the room Administrator selects Share,
  sees who has Jellyfin Web open and invites them. The person gets a card with
  **Join** and **Not now**, and joins without waiting for approval. Anyone can
  turn on **Do not disturb**, and the server administrator can turn the feature
  off. Update the plugin and the session server together.
- **Be right back:** anyone can pause the room for everyone while they step
  away. A notice stays up saying who the room waits for, and the room starts
  again with a countdown when the last one returns. Update the plugin and the
  session server together.
- **Finish after this one:** the host or the room Administrator can set the room
  to stop when the current item ends. Everyone stays in the room, paused, with
  the option to play one more.
- Saved sessions are on in new installations: `owpctl`, the production Compose
  file and the documented commands keep them in a Docker volume. `owpctl
  uninstall` leaves that volume in place.
- `owpctl --help` explains every command and option.
- The guides say on which devices and apps the rooms work, how to install at
  home without a reverse proxy, what a room Administrator can do and how to
  save a session and resume it.

### Changed

- The room bar widens to show the room's whole name. On phones the name has a
  row of its own, above the buttons, and the start countdown no longer gets cut.
- When the plugin is not connected yet, people see a plain notice instead of a
  technical error, and the plugin page links to the installation guide.
- A release no longer waits for a free Mac at GitHub. The macOS programs are
  added when there is one, with automatic retries.

### Fixed

- The guides' Docker examples set `TRUSTED_PROXIES`, the nginx example sends
  the viewer's address, and the troubleshooting page names the real containers
  and log messages.

## [1.0.0] - 2026-12-30

A guided installation, configurable room limits and minutes in the chat that
take the room there. Tested on Jellyfin 12.1 and 12.4, with target ABI
`12.0.0.0`; the WebSocket protocol remains version 1. Update the plugin and the
session server together. From this version on, 0.9 gets no more fixes.

### Added

- A guided setup in `owpctl setup --web`: it signs in to Jellyfin with an
  administrator's name and password (no API key), asks how viewers reach it,
  installs the plugin and the session server with their progress shown, gives
  the text for Caddy, nginx or Traefik and checks the public address. It works
  with a proxy in a Docker container and without a proxy, backs up an existing
  installation first and does not take over one made by hand. The session
  server it sets up also accepts the Jellyfin address used in the house, besides
  the public one. It is a tab next to the dashboard of `owpctl ui`.
- A time such as `1:12` in the chat can now be clicked to take the whole room
  there, after a confirmation. The host, a room administrator and guests who
  may seek see it as a link. Based on the work of Aman Singh (amansingh498).
- The session server's room limits can be configured: people per room, items in
  the queue, open rooms in all and per account, and closing a paused room that
  nobody uses. With nothing set, everything works as before. `owpctl` sets them
  too, and `GET /health` reports them. A session saved with more than 20 queue
  items can't be resumed by an older server. The plugin's diagnostics show the
  limits the session server is using.

### Changed

- The documentation says which Jellyfin versions are tested (12.1 and 12.4),
  why the plugin does not update by itself and how to update both parts, and
  which versions get security fixes: the latest one.

### Security

- Behind a proxy on the same machine, `owpctl` now sets `TRUSTED_PROXIES`, and
  the installation commands do too. Without it all viewers counted as one
  address, so one person without an account could use up its 32 connections and
  keep everyone else out. An installation made by hand needs the variable added.
- `owpctl setup --web` and `owpctl ui` no longer start the browser when they run
  as root: other users of the machine could read the one-time link.

### Fixed

- `owpctl doctor` no longer fails with "unexpected /health response" behind a
  reverse proxy: a session server that `owpctl` runs is asked where it listens.
- An installation no longer takes an unreachable Jellyfin plugin for a missing
  one.
- Checking a public address that drops the connection gives up after 10
  seconds instead of several minutes.

## [0.9.2] - 2026-12-29

A security fix in the session server. The plugin, the web client and `owpctl`
have no other changes than the version. Update the plugin and the session
server together.

### Security

- A signed-in Jellyfin user with a modified client could appear in a room, in
  its chat or in a request to join under another person's name. The name is now
  always the Jellyfin account's.
- One account with many tabs could fill a room's waiting list. An account now
  has one place in it, and its newest tab keeps it.

### Changed

- Updated dependencies.

## [0.9.1] - 2026-12-25

A fix in the web client. The session server and `owpctl` have no other changes
than the version. Update the plugin and the session server together.

### Fixed

- Seeking many times in a row could disconnect you from the room for about a
  second. Reconnecting after a while offline could do the same.

## [0.9.0] - 2026-12-25

This release targets Jellyfin 12.0 and 12.1 with target ABI
`12.0.0.0`. The WebSocket protocol remains version 1. Rust source
builds now require 1.100.1. Plugin automatic updates remain disabled by
default.

OpenWatchParty continues under the name WatchTogether, with a new plugin
catalog (`https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json`)
and session server image (`ghcr.io/francotosqui/watchtogether-session-server`).
The plugin GUID, settings and routes are unchanged; see
[moving from OpenWatchParty](docs/src/content/docs/operations/plugin-updates.md#moving-from-openwatchparty).

### Added

- Host controls over guests: allow them to seek, change what is playing or edit
  the queue (all off by default), and remove or block a participant.
- A room Administrator: the host can give one participant control of playback
  and the queue and the ability to remove or block guests. That person is first
  in line to take over if the host leaves.
- Private rooms: "Ask to join" lets the host accept or reject each guest, and
  "Hide from the room list" leaves the invite link as the only way in.
- Saved sessions: the host can save and close a room, then resume it later,
  paused, with its content, position and queue, even after a server restart.
  Saves are visible only to the account that made them.
- A library search in the queue to add any movie, series episode or video, and
  queue suggestions from guests. The queue warns when a member cannot open an
  item.
- Each participant's current audio and subtitle tracks, shown in the
  participants list.
- Chat: earlier messages for people who join later, Jellyfin profile pictures
  (also in room lists), typing notices, `@` mentions and a choice between
  notifications for all messages or for mentions only.
- Watch parties from Jellium Desktop and Jellyfin Desktop, which play video
  with mpv.
- An **Active rooms** section on the plugin page, where Jellyfin administrators
  see open rooms live and can close them; `owpctl rooms list` and
  `owpctl rooms close` do the same from the command line.
- More checks in `owpctl doctor` (readiness, versions, authentication, mixed
  content and the reason a WebSocket check fails) and `owpctl ui`, a local
  read-only diagnostics dashboard.
- Appearance themes: Glass (the default), Solid dark, Light, High contrast and
  Jellyfin.

### Changed

- Jellyfin's **Skip Intro**, **Skip Recap** and **Skip Credits** buttons now
  follow the room: the host's press is announced to guests, and a guest without
  seek permission stays with the room, even when Jellyfin skips automatically.
- To show profile pictures, room members now receive each other's Jellyfin user
  ids, and room lists include the host's user id and name.
- Updated dependencies with published security advisories.

### Fixed

- `owpctl` waits until the restarted Jellyfin runs the installed plugin. It
  could continue too early and end with "installation did not complete"; the
  setup page now also shows the reason of a failure.
- Token requests failing with a 500 error every second time when the RSA
  signing key was active
  ([#259](https://github.com/mhbxyz/OpenWatchParty/issues/259)).
- RSA signing setups: an unreadable or invalid key is now reported as a
  configuration error, a working key without a shared secret no longer shows as
  blocked or insecure, and the settings page can be saved without a secret.
- Ghost participants: a client that reconnects replaces its lost connection,
  and lost clients are detected behind proxies that answer pings themselves,
  such as Cloudflare.
- Diagnostics no longer report a working session server as unreachable behind a
  reverse proxy that forwards only `/ws` and `/invite`, and no longer fail on an
  unexpected `/health` response.
- A guest no longer stops for a moment, with a notice that only the host controls
  playback, a couple of seconds after a start that waited for someone.
- Diagnostics no longer report a working session server as blocked when the
  proxy answers `/health` with an error status.
- Starting a room no longer makes guests skip ahead by the countdown, or the
  whole room by the time it waited for someone to be ready.
- The client downloads all its modules at once, so the first load is much
  faster over a slow connection.
- A connection that died without closing (a router restart, a sleeping phone) is
  noticed in a minute or so and joins the room again, instead of looking
  connected for up to 15 minutes. Back online or back on the page, the client
  reconnects at once instead of waiting up to 30 seconds.
- Playback synchronization: guests who join while a video loads follow the
  latest room state, drift correction waits for seeks and scheduled commands,
  blocked autoplay waits for the viewer to press play, and a guest changing
  audio or subtitle tracks no longer sends the reload to the room.
- A rejected sign-in no longer makes the client retry every few seconds with an
  error each time, and a failed queue fill is retried.
- Interface: clicking or scrolling in the emoji picker no longer closes the
  panel or changes the volume, chat messages that arrive while the player
  controls are hidden are no longer counted as read, and the lobby buttons stay
  inside narrow screens.

### Upgrade notes

- Update the plugin and the session server together, then reload Jellyfin Web.
  Most new features appear only when the server and the client both support
  them, and ghost detection also needs both.
- Saved sessions are disabled by default. To enable them, set
  `PERSISTENT_ROOMS_DIR` on the session server to a persistent directory (for
  the server image, a volume or bind mount at `/data/openwatchparty`, writable
  by user 1000) and keep JWT authentication enabled. Include that directory in
  backups. Optional limits: `MAX_SAVED_ROOMS_PER_USER` (20),
  `MAX_SAVED_ROOMS` (1000) and `SAVED_ROOMS_RETENTION_DAYS` (0, no expiry).
- The **Active rooms** section and `owpctl rooms` need authentication (a JWT
  secret or an active pairing key) on both the plugin and the session server.

Thanks to @adamvalt for reporting the RSA token error, and to @iammanish17 for
the emoji picker fixes.

## [0.8.0] - 2026-10-25

This release targets Jellyfin 12.0 and 12.1 with target ABI
`12.0.0.0`. The WebSocket protocol remains version 1. Rust builds retain the
1.88 minimum supported toolchain. Plugin automatic updates remain disabled by
default pending the project's official publication and upgrade-path checks.

### Added

- A chat emoji picker and `:shortcode:` autocomplete, with keyboard
  navigation, focus trapping, ARIA combobox semantics and descriptive
  accessible names.
- Synchronized session starts: a play can wait for every participant's media
  to be ready, count down before starting and explain the wait in the chat,
  with the server starting the play once the room is ready.
- The queue panel stays in sight while an up-next countdown runs, hides with
  the player controls and closes on an outside press.

### Changed

- Migrated the documentation and promotional site to Astro and Starlight at
  [openwatchparty.com](https://openwatchparty.com), with an animated product
  homepage, refreshed guides and click-to-enlarge screenshots.

### Fixed

- Playback synchronization: align a pause to its position, send the last seek
  of a quick burst, tell the host's own confirmation apart from a new
  command, project the room position from its state timestamp, reopen the
  room media only when it does not show up, and ignore a `room_state` that
  arrives after leaving the room.
- Session resilience: keep the session when a token renewal fails for a
  moment, treat an unmapped 4xx token response as a refusal, defer a room
  join until the connection authenticates, and report a rejoining host's
  media as ready.
- Chat: close the emoji picker and autocomplete on escape without closing the
  chat, replace shortcodes case-insensitively, position the cursor with
  UTF-16 code unit lengths, scale with dynamic text sizes, and register the
  autocomplete outside-click listener once.

Thanks to @francotosqui for the synchronized start feature and the playback
and token-renewal fixes, and to @iammanish17 for the emoji picker, the
shortcode autocomplete and their accessibility work.

## [0.7.0] - 2026-10-22

This release targets Jellyfin 12.0 and 12.1 with target ABI
`12.0.0.0`. The WebSocket protocol remains version 1. Rust builds retain the
1.88 minimum supported toolchain. Plugin automatic updates remain disabled by
default pending the project's official publication and upgrade-path checks.

### Added

- Host-controlled room media queues, with up to 20 items, optional episode
  autofill, synchronized advancement and cancellable up-next countdowns.
- Configurable Watch Party opacity and text size, with proportional controls
  and a reduced-transparency fallback.
- A Watch Party entry point in the player's header, next to Cast.
- Shared guest play/pause controls, while seeking remains host-controlled.
- Host transfer, a reconnect recovery window and participant playback status.
- Manual guest synchronization adjustment, first-run help and localized UI
  strings.
- Prometheus metrics, readiness checks, WebSocket ingress fuzzing and
  authenticated room-lifecycle browser tests.

### Changed

- Reduced unnecessary client work outside rooms, capped rendered chat at 100
  messages and reduced server room-list broadcasts.
- Kept small Jellyfin index-injection responses in memory.
- Improved lobby, home-card and enabled-control presentation.
- Limited ordinary guest catch-up playback speed to 1.15x.

### Fixed

- Preserve room membership across stream reloads and player-based joins.
- Recheck zombie activity under the removal lock before disconnecting a client.
- Prevent an authentication-secret sequence check from overflowing on a byte
  value of `0xff`.
- Preserve plugin settings not managed by owpctl and route invite requests
  correctly in reverse-proxy examples.

### Security

- Bound application pong responses to a validated timestamp instead of
  reflecting arbitrary payload, room or client fields. This removes the large
  queued-pong response path before and after authentication. Valid clock-sync
  timestamps remain unchanged. Tracked as GHSA-fjpr-3g28-27r9.
- Enforce the inviter bookkeeping cap after pruning expired entries, while
  preserving existing inviters' rate-limit windows.
- Serialize per-IP permit acquisition and cleanup under the same map mutex,
  reclaiming idle entries without weakening connection limits.
- Keep chat contents out of diagnostic logs.
- Update affected TLS dependencies in owpctl and refresh Alpine runtime
  packages during image builds.

Thanks to @francotosqui for the private security report, review and hardening
fixes.

Earlier releases and their assets remain listed in
[GitHub Releases](https://github.com/mhbxyz/OpenWatchParty/releases).
