---
title: "Guided Setup with owpctl"
---

<span id="guided-setup-with-owpctl" class="legacy-anchor"></span>

`owpctl` installs, configures, diagnoses, upgrades and removes WatchTogether. It manages its own hardened Compose project and adopts your existing Jellyfin without rewriting its deployment files.

## Download

| Platform | Asset |
|----------|-------|
| Linux x86_64 | `owpctl-linux-x86_64` |
| Linux arm64 | `owpctl-linux-aarch64` |
| macOS (Apple silicon) | `owpctl-macos-aarch64` |
| macOS (Intel) | `owpctl-macos-x86_64` |
| Windows x86_64 | `owpctl-windows-x86_64.exe` |

```bash
# Linux x86_64 example
curl -fLO https://github.com/francotosqui/WatchTogether/releases/latest/download/owpctl-linux-x86_64
curl -fLO https://github.com/francotosqui/WatchTogether/releases/latest/download/owpctl-linux-x86_64.sha256
sha256sum -c owpctl-linux-x86_64.sha256
chmod +x owpctl-linux-x86_64
sudo install -m 0755 owpctl-linux-x86_64 /usr/local/bin/owpctl
```

On macOS, verify with `shasum -a 256 -c`. Release assets also contain Sigstore and provenance bundles for independent verification.

## Graphical Setup

```bash
owpctl setup --web
```

It installs WatchTogether next to the Jellyfin you already run: the plugin in
Jellyfin, and the session server as a Docker container. You need Docker with
Docker Compose on the machine that runs `owpctl`, and the name and password of
a Jellyfin administrator. No API key.

This uses user scope and requires Docker access for that user. For system
scope, use `sudo owpctl --scope system setup --web` and open the one-time URL
printed in the terminal: with `sudo` it does not launch a browser, because other
users of the machine could read the URL. The URL is bound to
`127.0.0.1` and its token works once; reloading the page in the same browser
works, also during the installation. `owpctl` keeps running until you press
Ctrl+C. With `--dry-run` the page shows what Install would do and changes
nothing.

The page has a **Setup** tab and the [**Dashboard**](#dashboard). Setup goes
through five steps:

1. **Jellyfin**: its address as seen from this machine (usually
   `http://localhost:8096`) and an administrator's name and password. It checks
   the version and whether the plugin is already there.
2. **Addresses**: the address viewers use to open Jellyfin, how they reach the
   session server, how Jellyfin runs (Docker container, systemd service, or
   something else, in which case Jellyfin restarts itself) and the container or
   unit name. **Advanced** has the session server's port, the address it
   listens on and the log level. **Continue** checks the choices and writes
   nothing; then a summary says what **Install** will do.
3. **Install**: checks Docker and Jellyfin, installs the plugin, generates the
   shared secret, starts the session server and checks that it is healthy.
   Jellyfin restarts when the plugin has to be installed or updated, which
   interrupts whoever is watching.
4. **Reverse proxy**: the text to paste into Caddy, nginx or Traefik, and
   **Check the connection**, which connects through the public address as a
   viewer would. You can skip it and do it later.
5. **Done**: says it is ready only when that check passed.

The session server accepts the public Jellyfin address and also the address the
setup used to reach Jellyfin (for `localhost`, this machine's network address
too), so people in the house can open either one.

### How viewers reach the session server

- **Behind your reverse proxy** (recommended): viewers use `/ws` on Jellyfin's
  own address, with `wss://` when Jellyfin uses `https://`. Only `/ws` and
  `/invite` go to the session server; the rest of the proxy stays as it is.
  `owpctl` does not change your proxy. Say where the proxy runs, because that
  decides where the server listens:
  - on this machine: `127.0.0.1`;
  - in a Docker container on this machine: the gateway of Docker's `bridge`
    network (usually `172.17.0.1`), which containers can reach and other
    machines cannot. With Docker Desktop it listens on `127.0.0.1` and the
    proxy uses `host.docker.internal`;
  - on another machine: `0.0.0.0`. Keep your firewall from exposing the port to
    the internet.
- **Directly, without a proxy**: for a home network where Jellyfin is opened
  with `http://`. Viewers connect to `ws://<that host>:3000/ws`, and the server
  listens on `0.0.0.0`. Browsers block `ws://` from an `https://` page, so this
  is not offered then. There is no step 4: the check runs after installing.
- **On its own address**: a `wss://` address ending in `/ws` that your proxy
  already serves.

With **Nginx Proxy Manager**, open the Jellyfin proxy host, paste the **nginx**
text into the **Advanced** tab and save. Choose "In a Docker container" in step
2, so the text points to an address its container can reach.

### When something is already installed

An installation made by hand is not taken over: if the plugin already points to
a session server that `owpctl` did not set up, or the saved configuration uses
asymmetric keys, the setup stops before writing and you follow the
[manual steps](/operations/installation/#manual-installation).

Before changing an existing installation, `owpctl` copies what it is about to
replace into a new folder named after the time:
`~/.local/state/openwatchparty/backups/` for user scope on Linux,
`/var/lib/openwatchparty/backups/` for system scope. The page shows its path.
It holds `owpctl.toml`, `secrets.env`, `state.json`, `compose.yaml`,
`trust-store.json` and `plugin-configuration.json` (the plugin's settings), as
far as each existed. They contain the secret, so keep them private.

To go back, stop `owpctl`, copy `owpctl.toml` and `secrets.env` back to the
configuration directory and `state.json`, `compose.yaml` and `trust-store.json`
to the state directory, then start the session server again:

```bash
docker compose --project-name openwatchparty \
  -f ~/.local/state/openwatchparty/compose.yaml up -d
```

Restore the plugin's settings by posting the saved file to Jellyfin with an
administrator token:

```bash
curl -X POST -H "Authorization: MediaBrowser Token=\"$(cat /path/to/token-file)\"" \
  -H "Content-Type: application/json" --data @plugin-configuration.json \
  http://localhost:8096/Plugins/0f2fd0fd-09ff-4f49-9f1c-4a8f421a4b7d/Configuration
```

The backup does not hold the plugin itself; to return to an earlier plugin
version, see [plugin updates and rollback](/operations/plugin-updates/). After
a first installation there is nothing to go back to: use
[`uninstall`](#maintenance).

### If it fails halfway

The page names the step that failed, why, and where the backup is. Fix the
cause and select **Try again**: what was already done is kept, such as the
downloaded plugin and the secret. **Back** returns to the addresses. If
`owpctl` was closed meanwhile, run `owpctl setup --web` again, sign in and
install; the Dashboard warns until an installation finishes.

### Your password

The password is used once to sign in and is not kept. The Jellyfin session
stays in `owpctl`'s memory, never on disk, and is signed out after 30 minutes
without use, on **Sign out** or on Ctrl+C.

### Plugin settings

`install`, `upgrade` and `configure` write only the plugin settings owpctl manages: the JWT secret, audience and issuer, the token and invite lifetimes, and the session server URL, and it turns off unauthenticated access and the auto-detected session server. Every other plugin setting, such as hiding Jellyfin's SyncPlay button, keeps the value it had before the update. A setting the new plugin version no longer has, or now stores with a different type, takes that version's default.

## Remote Browser Access

When `owpctl setup --web` or `owpctl ui` runs over SSH, its loopback URL belongs
to the remote machine, not your computer. Keep that process running and create
an SSH local forward in another terminal on your computer. For example, if
the printed URL uses port `43123`:

```bash
ssh -N -L 127.0.0.1:43123:127.0.0.1:43123 user@jellyfin-host
```

Replace the host and both port numbers with your server and the printed port.
Use the same local and remote port so the page's origin check still matches.
Open the original one-time URL in your local browser, then keep the SSH forward
open until you are done. Do not publish the port or share the URL or token.
Alternatively, use headless setup below.

## Headless Setup

Create the configuration:

```bash
sudo owpctl --scope system setup \
  --non-interactive \
  --jellyfin-url https://jellyfin.example.com
```

Store a temporary Jellyfin admin API token in a protected file, review the plan, then install:

```bash
sudo install -m 0600 /dev/null /run/owp-jellyfin-token
sudo sh -c 'read -r token; printf %s "$token" > /run/owp-jellyfin-token'
sudo owpctl --scope system install --dry-run --api-token-file /run/owp-jellyfin-token
sudo owpctl --scope system install --yes --api-token-file /run/owp-jellyfin-token
sudo rm -f /run/owp-jellyfin-token
```

## Diagnostics

Every `owpctl` command prints a human-readable summary by default. Passing `--json` switches the output to machine-readable JSON for scripting and automation.

```bash
owpctl status
owpctl doctor --api-token-file /run/owp-jellyfin-token
owpctl doctor --json --api-token-file /run/owp-jellyfin-token
owpctl doctor --bundle /tmp/owp-support.json --api-token-file /run/owp-jellyfin-token
```

`doctor` runs these checks in order:

- `docker`: verifies that the Docker daemon is reachable; failure means the managed services cannot be inspected or started.
- `compose`: verifies that Docker Compose is installed; failure means the managed stack cannot be operated.
- `jellyfin`: reads Jellyfin's public system information; failure means the configured Jellyfin URL is unreachable or invalid.
- `session_server`: validates the session server `/health` response, version, protocol and authentication mode; failure means the server is unreachable, unhealthy or returned an unexpected response. When `owpctl` runs the server, it asks where the server listens (`127.0.0.1` for `0.0.0.0`), not the public address, so a reverse proxy does not need to expose `/health`. Otherwise it asks next to the public WebSocket URL.
- `session_ready`: checks `/ready` at the same place; failure means the server is shutting down or not ready.
- `plugin`: reads the installed plugin metadata with the admin token; failure means the plugin is absent or the token lacks access.
- `versions`: compares Jellyfin, plugin, session-server and protocol versions with the compatibility matrix; failure identifies the component that must be upgraded or changed.
- `authentication`: compares token issuance with the session server's authentication mode; failure means their JWT modes or keys are configured inconsistently.
- `mixed_content`: verifies that an HTTPS Jellyfin page uses `wss://`; failure means browsers will block the WebSocket connection.
- `websocket`: performs a real upgrade, origin check, JWT authentication and ping/pong; failure distinguishes proxy, origin and authentication problems.
- `clock`: measures WebSocket round-trip latency and server clock offset; a warning indicates high latency or a clock that should be synchronized with NTP.
- `installation_phase`: warns when a saved installation did not reach its ready phase and should be resumed.

It never prints the token, JWT or secret. `--bundle` writes a redacted support file containing the report, desired configuration, installation state and, when an admin token is supplied, the plugin's own diagnostics report. The installation secret fingerprint is removed, and a plugin-report collection failure is recorded as a warning instead of preventing the bundle from being written.

## Dashboard

`owpctl ui` opens the same page as the guided setup on its **Dashboard** tab,
which shows the `doctor` checks as tiles, with failures first. With no
configuration yet it opens on **Setup**. Use **Run again** to refresh the
checks or **Download support report** to download the same file produced by
`doctor --bundle`. The Dashboard only reads configuration, state and service
status; only Setup changes anything.

The printed URL contains a one-time token. After opening it, reloading works in
the same browser session. The deep plugin checks and the plugin diagnostics in
support downloads need an administrator token: pass `--api-token-file <path>`,
or sign in on the Setup tab. Use `--no-open` to print the URL without launching
a browser, as it always does with `sudo`. Press Ctrl+C in the terminal to stop it. For remote use, forward the
printed loopback port over SSH as described above.

## Active rooms

With a current plugin and session server, a Jellyfin administrator can list or
close active rooms using the same administrative WebSocket connection as the
plugin page:

```bash
owpctl rooms list --api-token-file /run/owp-jellyfin-token
owpctl --json rooms list --api-token-file /run/owp-jellyfin-token
owpctl rooms close <room-id> --api-token-file /run/owp-jellyfin-token
```

The list shows each room's ID and name, Owner, participant names/count,
playing/paused state, media ID and time open. JSON includes the server timestamp
and the complete snapshot. An empty list is a successful result.

By default the commands use the Jellyfin URL and public origin saved by
`owpctl setup`. For an existing deployment that is not managed by owpctl, pass
`--jellyfin-url https://jellyfin.example` to either subcommand. Jellyfin base
paths are supported; use the public URL when the reverse proxy's allowed origin
requires it. The session server URL is returned by the plugin; when the plugin
uses same-host detection, the CLI connects like the web page does, to the
Jellyfin host on port 3000 (`ws://`, or `wss://` for an HTTPS Jellyfin URL).

The protected token file must contain a Jellyfin administrator credential:
either a signed-in administrator's **user access token** or a server **API key**
(Dashboard → API Keys). With an API key the administrator connection has no user
identity, so the session server logs the close with an all-zero user ID; use an
administrator's user token when you want closes attributed to a person. A
regular user's token is refused. The CLI requests a short-lived administrator token
from `OpenWatchParty/AdminToken`; it never needs the session server's signing
secret and does not print either credential. An older plugin/server, a
non-administrator account or insecure server authentication produces an error.

Closing displays the room name, ID and participant count and asks for
confirmation, defaulting to **No**. After confirmation it obtains a fresh token,
reconnects and checks that the room still exists; taking time to decide does not
leave an idle administrative connection open. For scripts, use explicit confirmation:

```bash
owpctl --json rooms close <room-id> --yes --api-token-file /run/owp-jellyfin-token
```

`--yes` is required with redirected input or `--json`; without it no close is
sent. A successful command waits until the server reports that the room is gone
and returns `{ "closed": true, "room_id": "..." }` in JSON mode. Participants
receive the same administrator-closed notice as with the plugin page. A room
being saved stays open and returns an error; retry after the save completes.
A missing room is an error, and closing never deletes a saved session.
These commands do not restart or reconfigure Jellyfin or the session server.

## Maintenance

```bash
owpctl upgrade --dry-run --api-token-file /run/owp-jellyfin-token
owpctl upgrade --yes --api-token-file /run/owp-jellyfin-token
owpctl backup
owpctl logs                  # follow the session server logs
owpctl logs --tail 200 --no-follow
owpctl configure --set session.log-level=debug --api-token-file /run/owp-jellyfin-token
owpctl configure --set session.max-rooms-per-user=2 --set session.room-idle-timeout-minutes=60 --api-token-file /run/owp-jellyfin-token
owpctl configure --rotate-jwt-secret --yes --api-token-file /run/owp-jellyfin-token
owpctl uninstall --yes --keep-config --api-token-file /run/owp-jellyfin-token
```

`install`, `upgrade` and `configure` retain plugin settings that owpctl does not
manage. Upgrade compatibility is conservative: fractions cannot replace an
integer setting, and changed arrays or objects retain the installed plugin's
value because its JSON does not expose the .NET schema. An invalid configuration
root aborts without posting a replacement. Configuration debug output redacts
all values, including unknown future secrets.

The [room limits](/operations/configuration/#room-limits) are set the same way:
`session.max-participants-per-room` (2 to 100), `session.max-queue-items` (1 to
100), `session.max-rooms` (0 to 1000), `session.max-rooms-per-user` (0 to 100)
and `session.room-idle-timeout-minutes` (0, or 5 to 1440). For the last three,
`0` means none.

## Asymmetric Pairing

`owpctl setup` defaults to hybrid mode, which accepts shared-secret HS256 tokens and trusted RS256 tokens. Pairing registers the plugin public RSA key in the session-server trust store, activates RS256 issuance, then restarts the managed server in asymmetric mode without injecting the shared secret.

```bash
sudo owpctl --scope system pair \
  --jellyfin-url https://jellyfin.example.com \
  --api-token-file /run/owp-jellyfin-token \
  --trust-store /var/lib/openwatchparty/trust-store.json
```

List or revoke trusted keys:

```bash
sudo owpctl --scope system trust --store /var/lib/openwatchparty/trust-store.json list
sudo owpctl --scope system trust --store /var/lib/openwatchparty/trust-store.json revoke --kid KEY_ID
```

The RSA private key remains in Jellyfin's plugin data directory with owner-only permissions. The session server stores public keys only. `pair` reads or creates the plugin's current signing key and is safe to repeat; it does not rotate that key. Revoking a trusted key rejects later authentication attempts using tokens signed by it. Already-authenticated WebSocket sessions are not immediately disconnected by a trust-store edit; their existing expiry and reconnect rules still apply. There is no automated signing-key rotation command, so plan key replacement and pairing before revoking the active key.

## Managed Files

System scope:

```text
/etc/openwatchparty/owpctl.toml
/etc/openwatchparty/secrets.env
/var/lib/openwatchparty/state.json
/var/lib/openwatchparty/compose.yaml
/var/lib/openwatchparty/trust-store.json
/var/lib/openwatchparty/backups/
```

`uninstall` removes only resources marked as owned in `state.json`. The Docker volume with the [saved sessions](/operations/configuration/#saved-room-sessions) stays; `backup` does not copy it. Jellyfin itself and unrelated plugin repositories are never removed.
