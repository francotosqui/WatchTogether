---
title: "Plugin Updates and Rollback"
---

<span id="plugin-updates-and-rollback" class="legacy-anchor"></span>

WatchTogether has two parts, the plugin and the session server, and both should
be the same version. Jellyfin can only update the plugin, so automatic updates
are **off** on purpose: they would leave a new plugin talking to an old server.
Updating both takes a few minutes and closes the open rooms, so do it when
nobody is watching. Your settings are kept.

## Update WatchTogether

With an installation made by `owpctl`, download the new `owpctl` and run
`owpctl setup --web` again: it backs up what is there, then updates the plugin
and the session server. [`owpctl upgrade`](/operations/owpctl/#maintenance) does
it from the terminal.

By hand:

1. In Jellyfin, open **Dashboard** > **Plugins** > **WatchTogether** and install
   the new version.
2. Change the session server's image to the same version, for example
   `ghcr.io/francotosqui/watchtogether-session-server:X.Y.Z`, and recreate its
   container with the same settings.
3. Restart Jellyfin, and reload Jellyfin in the browsers that had it open.
4. In the plugin's settings, select **Run diagnostics**: it shows both versions.

The session-server update is separate from the Jellyfin plugin update. Version
`0.7.0` fixes [GHSA-fjpr-3g28-27r9](https://github.com/mhbxyz/OpenWatchParty/security/advisories/GHSA-fjpr-3g28-27r9), which affects session-server versions `>=0.1.0,<0.7.0`. Upgrade the server image to `0.7.0` or newer even if you must keep an older plugin compatible with Jellyfin 10.11; updating only the plugin does not fix the server. The WebSocket protocol remains version `1`.

## Moving from OpenWatchParty

WatchTogether continues OpenWatchParty, created by Manoah B. It is not
affiliated with the Jellyfin project. The plugin keeps the same GUID and reads
the same settings, so there is nothing to configure again.

1. In **Dashboard** > **Plugins** > **Repositories**, add the new catalog:

   ```text
   https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json
   ```

2. Remove the OpenWatchParty catalog from the same list.
3. Update the plugin **and** the session server together. Install
   **WatchTogether** from the catalog, and change the server image to
   `ghcr.io/francotosqui/watchtogether-session-server` at the matching version.
4. Restart Jellyfin and the session server. Restarting the session server clears
   its rooms, so do it when no watch party is running.

Installing from the catalog leaves the previous plugin version marked as
superseded. When installing by hand instead, replace the contents of the
existing plugin folder: two versions of the plugin in separate folders with
different names would both be loaded.

## Automatic updates

Jellyfin decides from the `autoUpdate` value in the installed plugin's own
`meta.json`, which WatchTogether ships as `false`. Changing it by hand is not
worth it: Jellyfin takes the value that comes with each new version, so the
next update turns it off again.

## Roll Back

1. Stop Jellyfin and keep a backup of the current WatchTogether plugin folder
   and configuration. Use the plugin folder reported by your installation;
   paths vary between Docker and native installs.
2. Move the newer WatchTogether version directory out of the scanned plugins
   folder into a backup directory. Restore the saved older plugin directory
   with its original `meta.json` and complete assembly/dependency files.
3. Keep or restore a configuration known to work with that version. Set the
   restored plugin's local `autoUpdate` to `false` so the scheduled task does
   not immediately reinstall the newer package.
4. Restart Jellyfin and check the plugin version and client hash. Verify a
   room can be created/joined against a compatible session-server version.

Do not restore an old assembly over a running process, leave a newer version
active alongside the rollback, or remove unrelated plugins. Keep the normal
[manual install instructions](/operations/installation/#manual-installation)
and release checksums available as a recovery path.

For a downloaded plugin ZIP, fetch its `.sha256` file from the same release
and verify it before extracting. Release workflows also publish Sigstore
bundles, build attestations and SBOMs; verify these when your deployment
process requires provenance checks. For the session server, use the version
shown in the current [deployment example](/operations/deployment/#docker-compose-deployment)
and pin the OCI digest published by that release.
