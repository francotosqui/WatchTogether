---
title: "User Guide"
---

<span id="user-guide" class="legacy-anchor"></span>

New here? Start with the [illustrated first watch-party tutorial](/product/first-watch-party/)
for installation, screenshots and a complete two-user example.

WatchTogether is for Jellyfin 12 and is tested on Jellyfin 12.1 and 12.4. See the [compatibility matrix](/operations/compatibility/)
for other release lines. The Jellyfin plugin and session server are separate
components: update both to the same version.

## Getting Started

Before using WatchTogether, ensure your Jellyfin administrator has:
1. Installed the WatchTogether plugin
2. Started the session server
3. Confirmed that the plugin dashboard reports the client and session server as ready

## Creating a Watch Party

1. **Start playing a video** - Open any movie or TV episode in Jellyfin
2. **Find the Watch Party button** - Move the pointer over the video to reveal the player header, then select the **Watch Party** icon (a screen with two viewers) next to **Cast**
3. **Click to open the panel** - A slide-out panel appears
4. **Click "Create Room"** - The room is created and named after you (`<you>'s room`)
5. **Wait for participants** - The room appears in everyone's "Available rooms" list and on the Jellyfin home page, with your profile picture

The Watch Party button in the Jellyfin header opens the same panel, but **Create Room** stays disabled, with a hint, until something is playing: a room always starts from the video you are watching.

The **?** next to the panel's close button shows a short help. On the first run in a browser, the panel opens below the header button with this help; it is not shown again in that browser.

As the host, you control playback for everyone. When you play, pause, or seek, all participants follow; that includes Jellyfin's own **Skip Intro** prompt (or credits, recap), which takes the whole room past the segment. Guests can play and pause too, for the whole room.

![The room bar during an active session](/assets/images/watch-party-panel.png)

## Joining a Watch Party

### From the Header
1. **Click the Watch Party button in the Jellyfin header** - Next to SyncPlay and Cast, with Search on the pages that show the app bar; nothing needs to be playing
2. **Find the room** - Rooms appear in the list with participant counts
3. **Click "Join"** - WatchTogether starts the room's movie and syncs you to the host's position

A room marked **No media** has no video to join yet. Ask the host to start a video and create a room from the player.

### From the Player
1. **Open any video** - The same video the host is watching
2. **Click the Watch Party button** - Opens the panel
3. **Find the room** - Rooms appear in the list with participant counts
4. **Click "Join"** - You'll automatically sync to the host's position

### From the Homepage

The Jellyfin homepage displays active watch parties in a dedicated "Watch Parties" section, making it easy to discover and join ongoing sessions.

![Active watch parties on the Jellyfin home page](/assets/images/watch-parties-home.png)

**How it works:**

1. **Go to Jellyfin home** - Active watch parties appear in a dedicated section below your media libraries
2. **Browse party cards** - Each card shows:
   - Media cover image (movie poster or episode thumbnail)
   - Room name (generated from the host's username)
   - Participant count (e.g., "2 watching")
   - Play button overlay for quick join
3. **Join options:**
    - **Select the Join button (play icon)** on the card - Opens the room's media and joins automatically
    - **Select the card itself** - Opens the media details without joining; start the video, then join from the player panel

**What happens when you click:**

1. The Join button starts the room's current media and attempts to join automatically. If you opened the media details instead, start playback there.
2. In the player, open **Watch Party** and select **Join** if you are not already in the room
3. Your playback syncs to the host's current position after a brief catch-up period

**Notes:**
- The Watch Parties section only appears when there are active rooms
- Cards refresh automatically every 5 seconds
- If a room closes while you're viewing the homepage, the card disappears
- You must be logged into Jellyfin to see and join watch parties

## Inviting People with a Link

As the host, the room bar has an **Invite** button (share icon) next to Chat. Selecting it asks the session server for a short-lived ticket, builds a link to your Jellyfin server, and copies it to the clipboard with an "Invite link copied to the clipboard" toast.

1. **Click Invite** - The link is ready on your clipboard
2. **Send it** to a friend (chat, email, anything)
3. **They open it** - Jellyfin Web loads, joins your room automatically once they are signed in, and syncs to your position

The link looks like `https://your-jellyfin/web/?owp_invite=<ticket>`. The ticket is scoped to that one room, expires after the configured **Invite TTL** (1 hour by default, 60 seconds to 24 hours), and stops working when the room closes. It never contains your Jellyfin password, API token, or session token.

Guests do not see the Invite button, except the room Administrator when [direct invitations](#inviting-someone-directly) are on. If an invite is invalid or expired, the client shows a toast and leaves you on the normal room list.

> Invite links require JWT authentication (a configured plugin secret). In insecure development mode the button reports that invites are unavailable.

## Inviting Someone Directly

Instead of sending a link, select the **Invite** button (share icon) and pick a person under **Online now**. The same menu has **Copy** for the link. The [room Administrator](#room-administrator) can invite too.

They get a card that says who invites them and what you are watching. **Join** takes them straight into the room, even if it asks for approval; **Not now** tells you so. An invitation lasts 2 minutes, and you can invite the same person again after a minute.

- **Do not disturb:** turn it on at the bottom of the Watch Party panel, outside a room. Nobody sees you online or can invite you. It is kept in that browser.
- **Who is not listed:** only people with Jellyfin Web open (or an app that shows it, such as Jellyfin Desktop). TV apps and other native apps do not get invitations. Someone already in your room, or blocked from it, is not listed either.
- The server administrator can turn direct invitations off. They also need authentication.

## Host Controls

As the host, your actions control everyone:

| Action | Effect |
|--------|--------|
| Play | All clients start playing |
| Pause | All clients pause |
| Seek | All clients jump to that position |
| Invite | Copies a short-lived room invite link, or [invites someone directly](#inviting-someone-directly) |
| Close panel | Room stays active |
| Leave the player | Host role passes to the earliest compatible participant; the room stays open |
| Connection drops | Your host role is held for 10 seconds while the client reconnects; after that it passes to a compatible participant |
| Leave room | When another participant can take over, leaves while the room stays open with that participant as host |
| Close for everyone | Room closes for everyone |

The leave confirmation names the participant who will take over before you
leave. The promoted participant then sees the **Owner** badge in the room's
participant list.

### Room Administrator

The **Owner** badge marks the host of the room. The host can name one other person as **Administrator** to help run it: open **Participants** (people icon), select the **...** button beside the person, choose **Make administrator** and confirm. The same menu has **Remove administrator role**.

The Administrator can seek, manage the queue (add, move and remove items, go to another one, accept or dismiss suggestions, cancel the up-next countdown), start a waiting room right away, and remove or block guests. Sharing the invite link, guest permissions, room access, join requests, appointing an Administrator, saving the room and closing it for everyone stay with the host. If the host leaves, the Administrator is the first in line to take over.

The role belongs to the person's Jellyfin account, so it stays if they rejoin the room. It needs a session server and clients that support it.

### Removing someone

The host, or the [room Administrator](#room-administrator), can open **Participants**, select the three-dot button beside a person, and choose **Remove** or **Block**. Remove takes only that browser out of the room; the person sees why they were removed and can join again immediately. Block removes every connection signed in with that Jellyfin account, hides the room from that account, and prevents it from rejoining until the room closes. There is no unblock action for a live room.

The three-dot controls appear only when the server and host client support moderation. In insecure mode, blocking uses the `user_id` declared by the client, so it holds only while clients continue to declare that same id.

![Host leave confirmation naming testclient1 as the next host](/assets/images/watch-party-host-transfer.png)

![Participant list after transfer, with testclient1 marked Host](/assets/images/watch-party-host-role.png)

## Starting together

A play waits until everyone can play: until each one's video has loaded (the server may still be converting it) and isn't stalled. Meanwhile the room bar says **Waiting for Ana** in place of the room's name; hover it to see why each one isn't ready. The room starts on its own when everyone is ready, or after 20 seconds without the ones still loading. The host, or a guest sharing the controls, can select **Waiting for…**, or press Play again, to start right away.

The first play of a room created paused, and of an episode or video the room moves to that doesn't go on the same series, counts down: **Starting in 3, 2, 1** shows in the same place, then everyone starts together. The next episodes of a series go on without it. With the panel closed, the same shows on its own where the bar would be.

The chat says, as **SERVER**, who the room waits for and why, who got ready and after how long, and who the room started without. Only that last one counts as unread.

This needs a session server and clients with the feature. With an older client or server, a play waits for the others for 2 seconds at most, without a countdown.

## Be right back

Need a minute? Press the cup button in the room bar. The room pauses for everyone and they see that you will be right back.

When you are back, press **I'm back**. If nobody else is away, the room starts again after a 3-2-1. If somebody presses play before that, the room goes on without waiting. If the room was already paused when you left, it stays paused.

The notice stays on screen until you return, also with the panel closed. If the host uses an app too old to let guests pause, a guest who steps away is shown as away but the room is not paused.

## Saved sessions

The host can save a room, close it and continue another day. This needs a session server with saving turned on and signed sessions (a JWT secret or paired key); the documented Docker commands turn it on, and so does the guided setup in versions after 1.0.0. When it is off, the **Saved sessions** button (bookmark icon) does not appear.

**Save:** in the room, select **Saved sessions**, then **Save and close this room** and confirm. The room ends for everyone. The save keeps what is playing, the position, the queue and the room's settings. Only the host can save.

**Resume:** open the panel, select **Saved sessions**, then **Resume** on the one you want. A new room opens paused at the saved position, with you as host, and the others join it as usual. If you are in another room, you are asked to leave it first. Saving the resumed room again updates the same entry; closing it without saving keeps the earlier save.

- Only the Jellyfin account that saved a session sees it.
- While its room is open, a session shows **In progress** and cannot be resumed or discarded.
- The **X** on a session discards it.
- Sessions are kept until you discard them, unless the administrator sets an expiry. The default limits are 20 per account and 1000 on the server; at the limit, a new save is refused and nothing is removed. See [Saved room sessions](/operations/configuration/#saved-room-sessions).

## Participant Experience

As a participant, Play and Pause are shared: your pause pauses the whole room, the host included, and anyone's play resumes everyone. Only while the room waits for the host's stream (after a track change, for example) is the play control dimmed and does nothing.

### Guest controls

Open **Participants** to see the room's guest controls. The host can allow guests to seek (the timeline, chapters, rewind and fast-forward), change what is playing from the room queue, and remove or reorder upcoming queue items. Changes take effect immediately for everyone. Previous/Next item controls in Jellyfin itself remain host-only, as do invites, host transfer and closing the room. Adding items and cancelling the up-next countdown are for the host and the [room Administrator](#room-administrator).

Guests see **What guests can do** with a Yes/No value for each permission. Without seek permission, the timeline and seeking controls stay dimmed and seek keys are ignored. Without either queue permission, the queue remains read-only. Rooms on an older client or server keep the previous host-only behavior and do not show this section.

Shared play/pause requires a compatible server and host. With an older host or server, your pause stays local and Play is locked while the room is paused. Resuming your local pause catches you up to the room. Guest permissions never allow closing the room.

| What Happens | What You See |
|--------------|--------------|
| Host or a guest plays | Video starts automatically |
| Host or a guest pauses | Video pauses automatically |
| Host, or an allowed guest, seeks | Video jumps to new position |
| Host leaves | A compatible participant becomes host; otherwise the room closes |
| Host reloads or briefly loses connection | The same signed-in user remains host when they reconnect within 10 seconds |
| Host removes you | You leave the room with a notice and may join it again |
| Host blocks you | You leave with a notice; the room disappears and cannot be joined again while it exists |
| Drift detected | Playback speed adjusts (0.90x-1.15x) to catch up |

## The Panel Interface

The panel follows the Jellyfin display language; English, Spanish, French and German (`en`, `es`, `fr`, `de`) are included.

Over the player, the room bar, its drop-downs, the lobby panel, the up-next strip and the notifications are semi-transparent, so the video shows through them, blurred. The administrator sets their theme (Glass, Solid dark, Light, High contrast or Jellyfin), opacity and text size under **Web Client** in the plugin settings (Glass, 55 % and 14 px by default). If your system asks apps to reduce transparency, they stay opaque.

![Close-up of the room bar with its chat composer open](/assets/images/watch-party-panel-closeup.png)

### Lobby View (Not in a room)
- **Room list** - Active watch parties with names and participant counts; rooms without media are marked "No media"
- **Create room** - "Create Room" button; the room is named after you. Disabled until something is playing
- **Connection status** - Online/Offline indicator
- **Close (X)** - Hides the panel; open it again from the header or the player button

### In-Room View

In a room the panel becomes a single bar at the top right (below the header when opened from it). From left to right:

- **Sync dot** - Your sync status; hover it for the details (the host's is always green)
- **Latency** - Round-trip time from you to the session server, in milliseconds
- **Room name** - Current watch party name; hover it if it is cut short
- **Participants** (people icon and count) - Opens the list of who is watching, with an **Owner** badge on the host, each person's status, and the [guest controls](#guest-controls)
- **Chat** (chat icon) - Opens the chat; a red badge counts unread messages
- **Sync adjustment** (circular arrows, guests only, when the administrator enables it) - Shows how far you are from the host and lets you nudge your video toward them; see [Sync adjustment](#sync-adjustment)
- **Queue** (list icon) - Opens the room's queue and library search; see [Using the room queue](#using-the-room-queue)
- **Invite** (share icon, host and room Administrator) - Opens the invite link and who is online; see [Inviting someone directly](#inviting-someone-directly). Without direct invitations it is for the host only and copies the link at once
- **Leave** (exit icon) - Guests confirm leaving normally. On a compatible server, a host with other participants can choose **Leave** to pass the room to the named next host or **Close for everyone** to end it. A host who is alone, or connected to an older server, sees the existing **Close room** confirmation.
- **Close (X)** - Only hides the bar: you stay in the room

Participants, chat, the sync adjustment, the queue and the leave confirmation open one at a time below the bar; select the same icon again to close it.

Clicking or tapping outside the panel closes it, like **Close (X)**. On the video itself a click or double click only closes the panel, so it does not pause the room. In the player, the panel hides and comes back with Jellyfin's controls, as it was; it stays while you type in the chat or while the up-next countdown of the queue shows.

The participants list shows how each person is doing, with a colored dot:

| Status | Color | Meaning |
|--------|-------|---------|
| Playing / Paused | green / grey | The host, with the room's playback |
| In sync | green | A guest following the host |
| Catching up | amber | A guest adjusting their speed to catch up |
| Buffering | amber | Waiting for the video to load |
| Loading | blue | Joining, or waiting for the room's media |
| Needs to press Play | red | The browser blocked autoplay: tell them to press Play |
| Not watching | grey | In the room without the video open |

A status changes after it has held for about a second. People on an older version of the plugin show no status.

The arrow at the end of a person's row shows which **Audio** and **Subtitles** they have on (for example "Español (doblaje)" and "Spanish (forced)", or **Off**). It is only to see them: everyone chooses their own tracks in the player. Select the arrow again, or anywhere else in the panel, to close it. People on an older version show no arrow.

## Using the room queue

The room queue can contain any movie, series episode or video in the host's Jellyfin library, up to 20 items including the current one. Select **Add to the queue** and search by title; choosing a series adds the next episode for your Jellyfin user, or its first episode when you have no next one. If the current room item is not in the queue yet, it is added first.

Guests on a compatible client can use **Suggest something for the queue**. A suggestion waits below the queue with the name of the person who made it. The guest can withdraw their own suggestion; the host sees a badge and notice, then can add or dismiss it. A room keeps up to 10 suggestions, and the host always decides what enters the queue.

When an item is not present in one or more current members' Jellyfin libraries, a **Not available for…** warning appears under that queued item or suggestion. The warning names you first when it affects you, then the other affected members. It does not remove the item; it lets the host choose something everyone can open.

While the room plays an episode, the host's player also fills the queue with the next episodes of the series, in Jellyfin's order across seasons, up to five episodes ahead, and tops it up each time the room moves to the next one. Episodes missing from the host's library are skipped, and one the host removes doesn't come back, even after the host reloads the page or someone else becomes the host.

- **Queue** (list icon in the bar) opens the list: watched episodes dimmed with a check, the one playing highlighted as **Watching**, and the upcoming ones numbered.
- The host can go to the **Previous** or **Next** item, and play, move up, move down or remove an upcoming one. Guests get the matching controls only when the host allows changing what is playing or editing the queue.
- **Up next:** when the host's video reaches the credits (an *Outro* segment, as Intro Skipper marks them), or 15 seconds before the end of an episode without them, everyone sees the next title and a 10-second countdown: below the bar, or on its own over the video while the panel is closed. The host can **Cancel** it or go to the **Next** item at once; a guest allowed to change what is playing gets **Next**, but not **Cancel**. Pausing the room or seeking back before the credits cancels it; it starts again if the room plays on in the credits, unless the host cancelled it on that episode.
- When the room moves to another episode, everyone loads it and starts from the beginning together, as when joining a room.
- **Finish after this one:** for a last episode before bed. The host or the [room Administrator](#room-administrator) turns it on below the queue; everyone sees the current item marked **Last one**. The room then pauses just before the end, everyone stays in it and sees **That's it for today**. Whoever can change what is playing gets **Play one more**. It turns off by itself when the room moves to another item. With a host on an older version the room does not pause at the end.

![WatchTogether episode queue with the current and next episodes](/assets/images/watch-party-queue.png)

![Live up-next countdown with Cancel and Next controls above the episode queue](/assets/images/watch-party-up-next.png)

The queue needs a session server and clients with this feature. People on an older version still follow the room to the next episode, without seeing the queue.

## Using Chat

The chat feature allows you to communicate with other watch party participants in real-time.

### Sending Messages
1. Type your message in the chat input field
2. Press **Enter** or click the send icon
3. Your message appears for all participants

### Chat Features
- **Username display** - Messages show the sender's Jellyfin username
- **Timestamps** - Hover a message to see when it was sent
- **Unread badge** - A red badge on the chat icon counts messages that arrived while the chat was closed
- **SERVER lines** - WatchTogether's own notes about [starting together](#starting-together), with a tag and in italics; only "Started without…" counts as unread
- **Earlier messages** - Joining a room shows its last 50 messages, without counting them as unread
- **Message limit** - Messages are limited to 500 characters
- **Emoji picker** - Choose from categorized emojis or type shortcodes like `:smile:` with autocomplete suggestions
- **Profile pictures** - Messages and the participant list show each member's Jellyfin profile picture, or their initial when they have none
- **Typing indicator** - "Alice is typing…" shows above the input while someone writes
- **Mentions** - Type `@` to pick a participant; a message that mentions you is highlighted, and while the chat is closed its toast says "Mentioned you" and the badge turns to the accent color
- **Minutes** - A time such as `1:12` in a message is a link for the host, a room administrator and guests who may seek, while the video is longer than that. It asks before moving the whole room there
- **Notifications** - The bell next to the emoji button chooses which messages show a toast while the chat is closed: all messages (default) or mentions only. Every message still counts in the badge. The choice is kept per Jellyfin user in this browser

### Notes
- The room keeps its last 50 messages in memory for late joiners; they disappear when the room closes or the server restarts. SERVER lines are local to each client and are not part of this history.
- The chat input doesn't interfere with video player controls

## Sync Indicator

Participants see a sync status dot in the room bar that shows how well their playback is aligned with the host. Hover it for the status name.

| Status | Indicator | Meaning |
|--------|-----------|---------|
| In sync | Green dot | Your playback matches the host |
| Out of sync | Yellow pulsing dot | Catching up via playback speed adjustment |
| Waiting for sync | Spinner | Synchronized play is being scheduled |

The "Out of sync" state is normal for a few seconds after joining or after the host seeks. The system automatically adjusts your playback speed to catch up.

![The participant room bar with the green In sync dot](/assets/images/watch-party-sync.png)

### Sync adjustment

When the administrator enables **Show the sync adjustment button in rooms**, guests get a circular-arrows icon in the room bar. It opens a drop-down that shows:

- how far you are from the host, for example **1.2 s behind the host**, or **In sync with the host**;
- what the automatic correction is doing, for example **Automatic correction: 1.15× speed for 8 s.**;
- a **Move ahead** or **Move back** button.

The button moves your video up to 0.5 s toward the host, never past them. Use it when the automatic correction keeps you out of sync for a long time (a slow network, a background tab), instead of leaving and rejoining. It only moves your own video: the host still controls playback, and nobody else is affected.

The button does nothing while you are in sync, while the room is paused or loading, or while a command from the host is being applied (the drop-down then says **Following the host...**). It also stays within the part of the video already loaded, so it never makes you wait for more video.

The administrator enables the control under **Dashboard → Plugins →
WatchTogether → Settings → Web Client**. This setting is off by default.

![WatchTogether Web Client settings with guest sync adjustment enabled and room appearance values](/assets/images/plugin-configuration.png)

## Notifications

WatchTogether displays toast notifications to keep you informed about room activity.

### System Notifications (Center)

These appear briefly in the center of the screen:
- **"Host resumed playback"** - The host started playing
- **"Host paused playback"** - The host paused
- **"The host skipped the intro"** (or the recap, the credits) - The host used Jellyfin's Skip button on a segment Intro Skipper marked
- **"A guest resumed playback"** / **"A guest paused playback"** - A guest played or paused the room
- **"A participant joined the room"** - Someone joined
- **"A participant left the room"** - Someone left
- **"You are now the host"** / **"<name> is now the host"** - Host control passed to another participant
- **"Room closed"** - The host explicitly closed the room, or nobody with a compatible client could become host
- **"Invite link copied to the clipboard"** - The host's invite link is ready to share

### Chat Notifications (Bottom-Right)

When the chat is closed, or out of sight because the player's controls are hidden, incoming messages appear as toasts in the bottom-right corner, so they do not cover the room bar:
- Shows the sender's username and message
- Sits above the player's controls, and moves down to the corner while they are hidden
- Stacks up to 5 messages
- Click to dismiss, or they fade after 5 seconds

## Tips for Best Experience

### For Hosts
- **Wait for everyone** - Check participant count before starting
- **Announce pauses** - Use external chat to communicate
- **Avoid rapid seeking** - Give clients time to sync

### For Participants
- **Same media** - Make sure you're watching the same title
- **Stable connection** - WiFi or wired connection recommended
- **Let it sync** - Wait a few seconds after joining before judging sync

### Network Considerations
- **Session URL** - Each browser must reach the configured WebSocket URL. For guests outside your network, publish it as `wss://` through a reverse proxy; never expose raw port 3000 to the internet
- **WebSocket support** - Some firewalls block WebSocket connections
- **HTTPS** - Use WSS (secure WebSocket) in production

## Troubleshooting

### "Watch Party button not visible"
- Open Dashboard > Plugins > WatchTogether and verify client injection
- Restart Jellyfin after installing or upgrading the plugin
- Try refreshing the page (Ctrl+F5)

### "Cannot connect to server"
- Check that the session server is running
- Verify the WebSocket URL is correct
- For remote guests, check that the reverse proxy routes `/ws` to the session server

### "Out of sync with others"
- This is normal for a few seconds after joining
- If persistent and your administrator enabled it, use the [sync adjustment](#sync-adjustment); otherwise try leaving and rejoining the room
- Check your network connection quality

### "Room closed unexpectedly"
- The host closed the room, or left when no participant had a compatible client for host transfer
- A Jellyfin administrator closed it from the plugin page ("The server administrator closed the room")
- Server may have restarted
- Create a new room to continue

### "Invite link expired or invalid"
- Invite links only live for the configured **Invite TTL** and stop working when the room closes
- Ask the host for a fresh link; opening an expired link leaves you on the normal room list with a toast
- The Invite button is unavailable in insecure development mode

For more troubleshooting, see [Troubleshooting Guide](/operations/troubleshooting/).


## Active rooms (administrators)

Jellyfin administrators see every open room in **Dashboard → Plugins →
WatchTogether**, under **Active rooms**, right below the diagnostics. The list
updates by itself while the page is open (the green **Live** dot) and shows, for
each room, the Owner's photo, the room name, the Owner, how many people are in
it and their names, whether it is playing or paused, what it is watching and how
long it has been open.

**Close room** asks for confirmation, then closes that room without restarting
the session server. The people inside leave it and see "The server
administrator closed the room". A saved session (the host's **Save and close this room**) is not
deleted; a room that is being saved at that moment stays open until the save
ends.

The section needs authentication (a JWT secret or an active pairing key): in
insecure development mode it only says so. Regular users never see this list.

## Private rooms

When creating a room, or later in **People → Room access**, the host can turn
on **Ask to join** and **Hide from the room list** independently. Both start off.
Ask to join lets the host accept or reject each guest. Guests select **Ask to
join**, see a waiting message and can cancel; a rejected request shows a message
and can be tried again. Leave your current room before asking to join another
approval room. The host sees requests below the room bar or in People.

Hidden rooms appear neither in the room list nor on the home row. Share the
existing invite link to bring people in. A valid invite link always enters
directly, including when approval is required. People using an older version
cannot ask to join and must update WatchTogether or use an invite link.

Jellyfin’s native **Skip Intro**, **Skip Recap** and **Skip Credits** buttons follow the room seek permission. Guests without that permission remain with the room, including when Jellyfin is configured to skip automatically.

Operators can also use `owpctl rooms list` and `owpctl rooms close <room-id>`
with a Jellyfin administrator's access token or a server API key. The close command asks for
confirmation (or requires `--yes` for automation). See
[Active rooms in owpctl](/operations/owpctl/#active-rooms).
