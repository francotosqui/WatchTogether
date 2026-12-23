<p align="center">
  <img src="docs/public/assets/readme/banner.png" alt="WatchTogether, watch parties for Jellyfin" width="100%">
</p>

<p align="center">
  <strong>Press play once. It plays for everyone.</strong><br>
  Shared rooms for your own Jellyfin server, with chat, a queue and private invites.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.9.0%20test-b35900?style=flat-square" alt="Version 0.9.0 test release">
  <img src="https://img.shields.io/badge/Jellyfin-12%2B-0077a8?style=flat-square" alt="Jellyfin 12+">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2c7a3f?style=flat-square" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#install">Install</a> &nbsp;·&nbsp; <a href="https://francotosqui.github.io/WatchTogether/product/first-watch-party/">First watch party</a> &nbsp;·&nbsp; <a href="https://francotosqui.github.io/WatchTogether/product/">Documentation</a> &nbsp;·&nbsp; <a href="https://github.com/francotosqui/WatchTogether/issues">Report a problem</a>
</p>

## In the room

<table>
<tr>
<td width="50%"><img src="docs/public/assets/images/watch-party-panel-closeup.png" alt="Room chat"><br><strong>Talk beside the film</strong><br>Chat with mentions and emoji. Latecomers can read what they missed.</td>
<td width="50%"><img src="docs/public/assets/images/watch-party-up-next.png" alt="Room queue"><br><strong>Line up the next one</strong><br>Episodes queue themselves. Guests can suggest films from your library.</td>
</tr>
<tr>
<td><img src="docs/public/assets/readme/audio-subtitles.png" alt="Audio and subtitles of each person"><br><strong>Keep your own language</strong><br>Each person picks audio and subtitles.</td>
<td><img src="docs/public/assets/readme/guest-controls.png" alt="Guest controls"><br><strong>Decide who can touch what</strong><br>Allow or block seeking, changing the film and editing the queue.</td>
</tr>
</table>

## Install

You need Jellyfin 12+, Docker and administrator access.

1. In Jellyfin, open **Dashboard > Plugins > Repositories** and add:

   ```text
   https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json
   ```

2. Install **WatchTogether** from the catalog and restart Jellyfin.
3. Start the session server and connect it to the plugin. The [install guide](https://francotosqui.github.io/WatchTogether/operations/installation/) has the commands.
4. Open a film and press **Watch Party**.

## Coming from OpenWatchParty

WatchTogether continues [OpenWatchParty](https://github.com/mhbxyz/OpenWatchParty), created by Manoah B. It replaces the plugin in place and keeps your settings. Read the [upgrade notes](https://francotosqui.github.io/WatchTogether/operations/plugin-updates/) first.

## About the project

Maintained in free time, with AI assistance. [Issues](https://github.com/francotosqui/WatchTogether/issues) and [pull requests](CONTRIBUTING.md) are welcome.

MIT license. Not affiliated with the Jellyfin project. Films in the images: *Wing It!* and *Sprite Fright* by Blender Studio, CC BY 4.0.
