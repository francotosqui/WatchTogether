<p align="center">
  <img src="docs/public/assets/readme/banner.png" alt="WatchTogether, watch parties for Jellyfin" width="100%">
</p>

<p align="center">
  <strong>Press play once. It plays for everyone.</strong><br>
  Shared rooms for your own Jellyfin server, with chat, a queue and private invites.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-1.1.0-b35900?style=flat-square" alt="Version 1.1.0">
  <img src="https://img.shields.io/badge/Jellyfin-12%2B-0077a8?style=flat-square" alt="Jellyfin 12+">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2c7a3f?style=flat-square" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#install">Install</a> &nbsp;·&nbsp; <a href="https://francotosqui.github.io/WatchTogether/product/first-watch-party/">First watch party</a> &nbsp;·&nbsp; <a href="https://francotosqui.github.io/WatchTogether/product/">Documentation</a> &nbsp;·&nbsp; <a href="https://github.com/francotosqui/WatchTogether/issues">Report a problem</a>
</p>

## In the room

<table>
<tr>
<td width="50%"><img src="docs/public/assets/images/watch-party-invite.png" alt="People online, with an Invite button"><br><strong>Invite whoever is online</strong><br>See who has Jellyfin open and invite them. They press Join and they are in.</td>
<td width="50%"><img src="docs/public/assets/images/watch-party-panel-closeup.png" alt="Room chat"><br><strong>Talk beside the film</strong><br>Chat with mentions and emoji. Latecomers can read what they missed.</td>
</tr>
<tr>
<td><img src="docs/public/assets/images/watch-party-away.png" alt="Notice that a guest will be right back"><br><strong>Step away for a minute</strong><br>The film pauses for everyone and waits for you.</td>
<td><img src="docs/public/assets/images/watch-party-up-next.png" alt="Room queue"><br><strong>Line up the next one</strong><br>Episodes queue themselves and guests can suggest films. Getting late? Make this one the last.</td>
</tr>
<tr>
<td><img src="docs/public/assets/readme/audio-subtitles.png" alt="Audio and subtitles of each person"><br><strong>Keep your own language</strong><br>Each person picks audio and subtitles.</td>
<td><img src="docs/public/assets/readme/guest-controls.png" alt="Guest controls"><br><strong>Decide who can touch what</strong><br>Allow or block seeking, changing the film and editing the queue.</td>
</tr>
</table>

## Install

WatchTogether has two parts, and it needs both: a **Jellyfin plugin**, which adds the rooms inside Jellyfin, and a **session server**, a small Docker container next to it that keeps everyone in sync.

You need Jellyfin 12+, Docker and administrator access.

**Where it works:** Jellyfin in a computer browser, Jellium Desktop, Jellyfin Desktop, and Jellyfin's official phone app when it plays with its web player. Not on TV apps. [Details](https://francotosqui.github.io/WatchTogether/operations/compatibility/#devices-and-apps).

**The short way:** download `owpctl`, a small program, and run `owpctl setup --web`. It opens a page that installs both parts, connects them and checks that it works. [Download it and see how](https://francotosqui.github.io/WatchTogether/operations/owpctl/#download).

**By hand:**

1. **Install the plugin.** In Jellyfin, open **Dashboard > Plugins > Repositories** and add this address. Then install **WatchTogether** from the catalog and restart Jellyfin.

   ```text
   https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json
   ```

2. **Start the session server**, with your own Jellyfin address:

   ```bash
   JWT_SECRET="$(openssl rand -base64 32)"
   echo "Secret for the plugin: $JWT_SECRET"

   docker run -d \
     --name owp-session \
     --restart unless-stopped \
     -p 127.0.0.1:3000:3000 \
     -v owp-saved-rooms:/data/openwatchparty \
     -e PERSISTENT_ROOMS_DIR="/data/openwatchparty" \
     -e TRUSTED_PROXIES="172.16.0.0/12" \
     -e ALLOWED_ORIGINS="https://jellyfin.example.com" \
     -e JWT_SECRET="$JWT_SECRET" \
     ghcr.io/francotosqui/watchtogether-session-server:1.1.0
   ```

3. **Connect the two.** Paste the secret in the plugin's settings and set the server's address, for example `wss://jellyfin.example.com/ws`. Your reverse proxy must send `/ws` and `/invite` to port 3000 ([Caddy example](https://francotosqui.github.io/WatchTogether/operations/deployment/#caddy-recommended)). At home without a proxy, [follow these steps instead](https://francotosqui.github.io/WatchTogether/operations/installation/#at-home-without-a-reverse-proxy).
4. Open a film and press **Watch Party**.

## Coming from OpenWatchParty

WatchTogether continues [OpenWatchParty](https://github.com/mhbxyz/OpenWatchParty), created by Manoah B. It replaces the plugin in place and keeps your settings. Read the [upgrade notes](https://francotosqui.github.io/WatchTogether/operations/plugin-updates/) first.

## About the project

Maintained in free time, with AI assistance. [Issues](https://github.com/francotosqui/WatchTogether/issues) and [pull requests](CONTRIBUTING.md) are welcome.

MIT license. Not affiliated with the Jellyfin project. Films in the images: *Wing It!* and *Sprite Fright* by Blender Studio, CC BY 4.0.
