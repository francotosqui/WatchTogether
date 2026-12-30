---
title: "Your First Watch Party: Illustrated Walkthrough"
---

<span id="your-first-watch-party-illustrated-walkthrough" class="legacy-anchor"></span>

This walkthrough takes you from a working Jellyfin server to a room with two
people watching together. Follow **one** setup path, then continue with the
shared host-and-guest steps. The walkthrough screenshots show Jellyfin 12.1
with WatchTogether 0.9.0, and the setup ones Jellyfin 12.2 with 0.9.2. The
plugin is for Jellyfin 12. Check the [compatibility matrix](/operations/compatibility/)
before installing on another server version.

## Choose a setup path

| Your situation | Start here |
| --- | --- |
| I want to try it on this computer | [Local development demo](#path-a-local-demo) |
| I already run Jellyfin | [Install into existing Jellyfin](#path-b-existing-jellyfin) |

In both cases, use **two different Jellyfin accounts in separate browser
profiles or devices**. Two tabs sharing one browser profile are still one user.

## Path A: local demo

You need Docker, Docker Compose, `just`, Node.js 20+, Python 3, `jq`, `curl`
and `unzip`. Allow about 176 MB for the films plus space for Docker images
and build caches. In a terminal:

```bash
git clone https://github.com/francotosqui/WatchTogether.git
cd WatchTogether
just setup
just up
just status
```

**Expected result:** Jellyfin is healthy at `http://localhost:8096/web/`, the
session server is healthy on port 3000, and the **Blender Open Movies (Dev)**
library contains *Wing It!* and *Sprite Fright*. The first run downloads the
movies; later runs reuse them. Open Jellyfin in one profile as `testhost` and
in another as `testclient1`, both with the development-only password
`owp-dev-test`. No Jellyfin setup wizard or manual library creation is needed.

> The development stack binds both ports to `127.0.0.1`. It is for testing on
> this computer, not for inviting people over the internet. Continue at
> [Host: create a room](#host-create-a-room).

## Path B: existing Jellyfin

You need an administrator account on a compatible Jellyfin server, Docker and
Docker Compose on the machine that will run the session server, and a movie accessible to both
participants. Check the [compatibility matrix](/operations/compatibility/)
before installing. The guided setup takes care of the plugin and session
server; do not run `just up` against your existing Jellyfin.

### 1. Download the installer

Download and verify `owpctl` using the commands in
[Guided Setup and owpctl](/operations/owpctl/#download). The documented
installer download is for Linux x86_64; for another host platform, use the
[manual installation alternatives](/operations/installation/#manual-installation).

### 2. Run the guided setup

Run `owpctl setup --web` on the machine running Docker. This uses your user's
configuration directory; the user needs permission to run Docker. For a
system-wide installation, use `sudo owpctl --scope system setup --web` and
open the one-time URL printed in the terminal yourself if the browser does not
open. The page binds only to `127.0.0.1`. When running it over SSH, use the
[remote browser access instructions](/operations/owpctl/#remote-browser-access).

1. **Jellyfin**: enter the address reachable **from this machine**, usually
   `http://localhost:8096`, and your administrator name and password. Select
   **Connect**, then **Continue**.

   ![First step of the setup, connected to Jellyfin, with the version, administrator and plugin checks](/assets/images/tutorial-setup-connect.png)

2. **Addresses**: enter the address **viewers** open, for example
   `https://jellyfin.example.com` if guests are on another network, and choose
   how they reach the session server and how Jellyfin runs. Select
   **Continue**, read the summary, and select **Install**. Jellyfin restarts.

   ![Addresses step: Jellyfin's public address, how viewers reach the session server, and the name of Jellyfin's container](/assets/images/tutorial-setup-addresses.png)

3. **Install**: wait for the five steps.
4. **Reverse proxy**: paste the text into your proxy and select **Check the
   connection** (see [step 4](#4-if-your-guest-is-on-another-network) below).
   Without a proxy this step does not appear.

   ![Reverse proxy step with the nginx text to copy and the button that checks the connection](/assets/images/tutorial-setup-proxy.png)

[What each step asks](/operations/owpctl/#graphical-setup) explains the choices,
the backup and what to do if something fails.

### 3. Verify the installation

In Jellyfin, open **Dashboard → Plugins → WatchTogether** and run diagnostics.
The plugin, client injection and session server should all report **Ready**.
If a check is blocked, follow the [installation guide](/operations/installation/#verification)
and [troubleshooting guide](/operations/troubleshooting/) before inviting
anyone. If Jellyfin runs in a container, `localhost`
in a server-side diagnostic means that container, not the Docker host: the
configured destination must be reachable from Jellyfin as well as from each
participant's browser.

Check that the displayed plugin release and session connection match your
installation. On another device, the configured WebSocket URL must be
reachable **from that device's browser**. The plugin's **Web Client** settings
also let an administrator choose the room interface's theme and adjust its
opacity and text size.

![WatchTogether Web Client settings for SyncPlay visibility, optional guest sync adjustment and room opacity and text size](/assets/images/plugin-configuration.png)

### 4. If your guest is on another network

A guest's browser cannot connect to **your** `localhost`: Jellyfin and the
session server have to be reachable over HTTPS. In step 2 of the setup, give
the public `https://` address of Jellyfin and keep **Behind my reverse proxy**.
Here is one complete example with Caddy running on the same host as Jellyfin
and the session server. It assumes Jellyfin is reachable there on
`127.0.0.1:8096`.

1. Point DNS for `jellyfin.example.com` to your server. Open inbound TCP 80
   and 443 for Caddy, and install Caddy on the host.
2. Add the Jellyfin site to your Caddyfile (adapt the hostname and Jellyfin's
   local port), with the two routes that step 4 of the setup shows:

   ```caddyfile
   jellyfin.example.com {
       handle /ws {
           reverse_proxy 127.0.0.1:3000
       }
       handle /invite {
           reverse_proxy 127.0.0.1:3000
       }
       reverse_proxy 127.0.0.1:8096
   }
   ```

   Caddy obtains TLS certificates and proxies WebSocket upgrades. Reload it
   after validating the configuration. The proxy must run on the host, or
   the upstream addresses must be adjusted to its container network.
3. Select **Check the connection** in the setup. From **the guest's network**,
   confirm that `https://jellyfin.example.com/web/` loads, reload it and check
   that the Watch Party panel says **Online**.

Only the HTTPS hostname needs to be public. The Jellyfin and session server
ports remain local to the host. See [Deployment](/operations/deployment/)
for containerized proxies and other topologies.

## The first time Jellyfin opens

The first time Jellyfin Web runs in a browser after the installation, the
Watch Party panel opens by itself below the **Watch Party** button of the
header, with a short help. It does not block anything: select **Got it** to
close the help, or close the panel. It is shown once per browser; the **?**
in the panel brings the help back.

![WatchTogether panel open below the header button, with its help and the Got it button](/assets/images/tutorial-first-run.png)

## Host: create a room

As the host, play **the same movie** your guest can access. For the local
demo, choose *Wing It!* from **Blender Open Movies (Dev)**. Pause while
your guest gets ready. Move the pointer over the video to reveal the player
header, then select the **Watch Party** icon (a screen with two viewers)
next to **SyncPlay** and **Cast**.

![Jellyfin player header showing the Watch Party button marked 1, next to SyncPlay and Cast](/assets/images/tutorial-player-button.png)

**1:** This is WatchTogether's player button, not Jellyfin's own
**SyncPlay** button beside it. On the pages that show the Jellyfin app bar,
WatchTogether adds the same button next to SyncPlay; it opens the same panel.

Check that the panel says **Online**, then select **Create Room**. It will
turn into a bar at the top right showing `<your username>'s room`; select its
people icon to see your name with an **Owner** badge. Keep the movie open while
the guest joins.

![WatchTogether lobby in the player showing an Online connection, no active rooms, the room access options and the Create Room button](/assets/images/tutorial-lobby.png)

An empty room list before creation is normal. If you see **Offline**, check
the [connection troubleshooting](/operations/troubleshooting/#cannot-connect-to-session-server).

## Guest: find and join the room

In a **second browser profile or device**, sign in with a different Jellyfin
account. On the home page, the **Watch Parties** row shows the host's room and
movie while the room is active.

![Guest's Jellyfin home page showing the Watch Parties row and the host's Wing It! room card](/assets/images/tutorial-guest-home.png)

The card's movie title and host name let you confirm you picked the right
room. If the row is absent, reload the page and check that the host is still
in the room.

Select the card's **Join** button (the play icon on its artwork) to open the
room's movie and join automatically. Selecting the rest of the card opens the
movie details without joining. For the manual path, start **the same movie**,
select **Watch Party** in the player, find `<host>'s room` under **Available
rooms**, and select **Join**.

![Guest's WatchTogether panel showing the host's room and its Join button](/assets/images/tutorial-guest-join.png)

Select **Join** for the correct host. You can leave and rejoin while the host
keeps the movie and room open.

Select the people icon in the room bar: it shows **2** and lists both names,
with an **Owner** badge on the host. On the guest side the dot at the left of the
bar turns green when in sync (hover it to read **In sync**). Initial catch-up
may take a few seconds. Ask the host to resume playback, then have the guest
pause and play once: both actions apply to the room. Seeking is
host-only unless the host allows it under **Guest controls**.
Chat opens from the chat icon. The exit icon asks before leaving; a guest can
leave, while a host can pass the room to a compatible participant or close it
for everyone.

![Participant room bar listing both names, the Owner badge and what guests can do, with the green sync status](/assets/images/tutorial-guest-sync.png)

The green **In sync** state is the confirmation on the guest side.

If the host leaves while a compatible participant is present, the
confirmation names the person who will take over. After the host leaves, that
participant sees the **Owner** badge and the room stays open.

![Host leave confirmation naming testclient1 as the next host](/assets/images/watch-party-host-transfer.png)

![Participant list after the host transfer, with testclient1 marked Owner](/assets/images/watch-party-host-role.png)

**Done:** two distinct accounts see the same room and movie, and the guest
follows the host. If the guest can play the movie but cannot join, compare the
movie on both sides and check the [user guide](/product/user-guide/) and
[troubleshooting guide](/operations/troubleshooting/).

For a series, the host's player fills a queue with upcoming episodes (up to 20
items total). The **Queue** control lets the host reorder or remove upcoming
episodes; guests can view it. Near the credits, a 10-second **Up next** strip
lets the host cancel the advance or start the next episode immediately. For a
movie nothing is queued by itself: the host adds items with the **+** button.

![WatchTogether episode queue with the current episode, the automatically added next episode and host queue controls](/assets/images/watch-party-queue.png)

![Live up-next countdown with Cancel and Next controls above the episode queue](/assets/images/watch-party-up-next.png)

The administrator can change the room interface theme, opacity and text size under
**Dashboard → Plugins → WatchTogether → Web Client**. If enabled, the guest's
sync adjustment control nudges only that guest's video toward the host. See
the [User Guide](/product/user-guide/) for these controls,
host reconnect behavior and participant status details.
