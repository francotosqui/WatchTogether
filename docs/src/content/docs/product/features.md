---
title: "Features"
---

<span id="features" class="legacy-anchor"></span>

WatchTogether adds synchronized rooms to Jellyfin, with shared playback controls, guest permissions, private rooms, chat, a queue and saved sessions. It runs wherever Jellyfin Web does, which includes Jellium Desktop, Jellyfin Desktop and the web player of Jellyfin's official phone app; TV apps and other native clients do not show it. See [Devices and apps](/operations/compatibility/#devices-and-apps).

## Rooms and playback

- Create a room from the video player. The host's current media starts the room.
- Join from the Watch Party panel, an invite link, or a Watch Parties home row when available.
- Play and pause are shared by the host and guests. Seeking is host-only unless the host allows it for guests.
- Clients correct playback drift automatically. The host can leave a room open for a compatible participant to take over; a short disconnect gives the same host 10 seconds to reconnect first.
- Hosts can create short-lived, room-specific invite links. The invite ticket does not contain a Jellyfin password, API token, or session token. Invites require configured JWT authentication.
- The room bar shows connection and synchronization state, participant names and (with a compatible session server) participant playback status.

## Direct invitations

The host or the room Administrator selects **Share** in the room bar to copy the invite link or to invite someone who has Jellyfin Web open. The person gets a card with **Join** and **Not now**, and joins without waiting for approval, even if the room asks for it. Anyone can turn on **Do not disturb**, and the server administrator can turn the feature off for everyone. It needs authentication and an updated plugin, session server and clients.

## Series queue

When the room is watching a TV episode, the host's client can fill a shared queue with the current episode and up to five following episodes. The room queue supports up to 20 items. The host can start an upcoming episode, move or remove upcoming items, and use Previous or Next; guests can view the queue. Missing episodes are skipped. A removed item is not restored by a page reload or host change.

Near an episode's outro, or near its end when no outro segment is available, the room shows a 10-second **Up next** countdown. The host can cancel it or advance immediately. Pausing or seeking back before the outro cancels the countdown. This feature requires a session server and clients that support the queue; older clients can still follow a room when it advances.

The host or the room Administrator can turn on **Finish after this one**. The room then stays on the current item: there is no countdown, it pauses just before the end without closing anyone's player, and **Play one more** goes on to the next item. It needs an updated session server and clients.

## Be right back

Anyone can press the cup button in the room bar to pause the room for everyone and say they will be right back. A notice stays on everyone's screen until they return. When the last one away presses **I'm back**, the room starts with a countdown; anyone pressing play before that goes on without waiting. A room that was already paused stays paused. It needs an updated session server and clients.

## Interface and accessibility

- Watch Party is available in the Jellyfin app bar beside SyncPlay and Cast, and in the video player's controls beside Cast. The player control is available while media is playing.
- The slide-out panel lists active rooms and contains the room bar, chat, participant list, queue and invite controls when applicable.
- First-run help appears once per browser and can be reopened from the panel's **?** control.
- Administrators can hide Jellyfin's native SyncPlay control and choose the room interface's theme (Glass, Solid dark, Light, High contrast or Jellyfin) and adjust its opacity (40 to 100 percent, default 55) and base text size (12 to 18 px, default 14) under **Web Client** in plugin settings. Changes apply after Jellyfin Web reloads. If the operating system requests reduced transparency, the interface stays opaque.
- Controls have accessible names, and the participant, chat, queue and leave sections can be operated with the keyboard. The panel follows the Jellyfin display language; English, Spanish, French and German are included.

## Compatibility

WatchTogether is for Jellyfin 12. Every change is tested on Jellyfin **12.1**, the oldest supported version, and on **12.4**. It does not run on Jellyfin 10.11.

See the [Compatibility Matrix](/operations/compatibility/) for release-specific details. Client features are negotiated with the session server, so older servers or clients may not show newer controls.

## Security and updates

The Jellyfin plugin and session server are separate components. Update both to the same version: updating only the plugin does not fix an older session server. Keep the plugin version compatible with your Jellyfin line. Follow the [installation guide](/operations/installation/) and [security guide](/operations/security/) for upgrade steps.

## Other capabilities

- Real-time WebSocket messaging for playback, room activity and chat
- Clock synchronization and playback drift correction
- Optional JWT authentication, origin validation, bounded messages and rate limiting
- HLS and direct-play media support

See the [User Guide](/product/user-guide/) for the room controls and the [First Watch Party walkthrough](/product/first-watch-party/) for an illustrated two-account example.
