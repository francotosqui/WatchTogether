---
title: "Installation Guide"
---

<span id="installation-guide" class="legacy-anchor"></span>

## Recommended: Guided Setup

Download `owpctl` and run the local page:

```bash
owpctl setup --web
```

It asks for a Jellyfin administrator's name and password (no API key) and for
the address viewers use, installs the plugin and the session server, gives you
the text for your reverse proxy and checks the connection. This uses the current
user's configuration and Docker access. For a system-wide installation, run
`sudo owpctl --scope system setup --web` and open the one-time URL it prints:
with `sudo` it does not start the browser. See [Guided Setup and owpctl](/operations/owpctl/#graphical-setup)
for what each step asks, download verification, headless installation,
diagnostics, upgrades and uninstall, and the [illustrated first watch-party
tutorial](/product/first-watch-party/) for a two-person demonstration. The
remaining sections on this page are manual and advanced alternatives.

## Prerequisites

- **Jellyfin Server** version compatible with your WatchTogether build (see [Compatibility Matrix](/operations/compatibility/))
- **Docker** and **Docker Compose** (recommended)
- **Port 3000** available for the session server
- Admin access to Jellyfin

### Version Selection

- **WatchTogether `1.0.0`** targets Jellyfin ABI `12.0.0.0`
- **Jellyfin 10.11**: not supported; OpenWatchParty `0.3.4` is the last plugin that runs on it
- **Tested on**: Jellyfin image `12.1` (the oldest supported) and `12.4`; built against packages `12.0.0`
- **Session protocol**: version `1`; it is independent of the plugin ABI
- **Source builds**: Rust `1.100.1` or newer for the session server and `owpctl`

## Choose Your Installation Path

| You are... | Recommended path |
|------------|------------------|
| Running an existing Jellyfin server | Install the plugin repository, then deploy the pre-built session-server image |
| Evaluating WatchTogether locally | Use the development stack documented under Development |
| Contributing code | Clone the repository and use `just up` |

> `just up` is a development command. It starts a separate Jellyfin test instance and must not be used to install WatchTogether into an existing Jellyfin deployment.

## Quick Start For An Existing Jellyfin Server

### 1. Install The Jellyfin Plugin

1. Open **Dashboard** > **Plugins** > **Repositories**.
2. Add:

```text
https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json
```

3. Open **Catalog**, install **WatchTogether**, and restart Jellyfin.

The plugin includes native client-script injection. File Transformation and Custom HTML are optional compatibility fallbacks, not required installation steps.

Automatic updates are off, because Jellyfin can only update the plugin and not
the session server. See [plugin updates and rollback](/operations/plugin-updates/)
to update both.

### 2. Start The Session Server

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
  ghcr.io/francotosqui/watchtogether-session-server:1.0.0
```

Copy the printed secret. You enter it in the plugin configuration in the next step.
The two `saved-rooms` lines let the room host [save a room for another day](/product/user-guide/#saved-sessions); leave them out to turn that off.
The `0.7.0` session-server release fixes [GHSA-fjpr-3g28-27r9](https://github.com/mhbxyz/OpenWatchParty/security/advisories/GHSA-fjpr-3g28-27r9). Updating only the Jellyfin plugin does not update or fix an older session server.

### 3. Configure And Verify

1. Open **Dashboard** > **Plugins** > **WatchTogether**.
2. Paste the same JWT secret.
3. Set the session server URL, for example `wss://jellyfin.example.com/ws`. Your reverse proxy must send `/ws` and `/invite` on that address to port 3000 ([Caddy example](/operations/deployment/#caddy-recommended)). Without a proxy, see [At home without a reverse proxy](#at-home-without-a-reverse-proxy).
4. Save, reload Jellyfin Web, and open a movie.
5. Confirm that the **Watch Party** button appears in the video player.

If guests connect from another network, first configure a publicly reachable
`wss://` URL as shown in the [remote access example](/product/first-watch-party/#4-if-your-guest-is-on-another-network). `127.0.0.1:3000` is reachable only from the server machine, not from a guest's browser.

### At home without a reverse proxy

This works only if people open Jellyfin with an `http://` address on your network: browsers block `ws://` from an `https://` page. Replace `192.168.1.10` with the address of your server.

```bash
JWT_SECRET="$(openssl rand -base64 32)"
echo "Secret for the plugin: $JWT_SECRET"

docker run -d \
  --name owp-session \
  --restart unless-stopped \
  -p 3000:3000 \
  -v owp-saved-rooms:/data/openwatchparty \
  -e PERSISTENT_ROOMS_DIR="/data/openwatchparty" \
  -e ALLOWED_ORIGINS="http://192.168.1.10:8096" \
  -e JWT_SECRET="$JWT_SECRET" \
  ghcr.io/francotosqui/watchtogether-session-server:1.0.0
```

- `-p 3000:3000` publishes the port on your network. Do not forward it on your router.
- `ALLOWED_ORIGINS` is the address people type to open Jellyfin, with its port. If they use more than one, list them all, separated by commas.
- In the plugin settings, set the session server URL to `ws://192.168.1.10:3000/ws`. The port differs from Jellyfin's, so the page asks you to confirm.
- Do not set `TRUSTED_PROXIES`: there is no proxy to trust.

This is what the guided setup does with **Directly, without a proxy**.

![WatchTogether settings reporting the plugin, client injection and session server as ready](/assets/images/plugin-diagnostics.png)

Use the verification and troubleshooting sections below if any status remains blocked.

## Client Injection Compatibility Fallbacks

Native injection is enabled by the plugin and is the recommended mode. If another Jellyfin Web build prevents it, use one fallback only.

### File Transformation

Install [jellyfin-plugin-file-transformation](https://github.com/IAmParadox27/jellyfin-plugin-file-transformation) version `3.0.1.0`. WatchTogether registers its transformation automatically.

### Custom HTML

1. Log in to Jellyfin as an administrator
2. Go to **Dashboard** > **General**
3. Scroll to **Custom HTML** (Branding section)
4. Add this line to the "Custom HTML body" field:
   ```html
   <script src="/OpenWatchParty/ClientScript"></script>
   ```
5. Click **Save**
6. Hard refresh your browser (Ctrl+F5)

## Manual Installation

### Session Server

#### Option A: Pre-built Image (Recommended)

Use the official image from GitHub Container Registry:

```bash
JWT_SECRET="$(openssl rand -base64 32)"
printf 'Configure this same JWT secret in the WatchTogether plugin: %s\n' "$JWT_SECRET"

# Use a versioned image, never a floating tag. Keep port 3000 on loopback
# when a reverse proxy on the same host connects to it.
docker run -d \
  --name owp-session \
  -p 127.0.0.1:3000:3000 \
  -v owp-saved-rooms:/data/openwatchparty \
  -e PERSISTENT_ROOMS_DIR="/data/openwatchparty" \
  -e TRUSTED_PROXIES="172.16.0.0/12" \
  -e ALLOWED_ORIGINS="https://jellyfin.example.com" \
  -e JWT_SECRET="$JWT_SECRET" \
  ghcr.io/francotosqui/watchtogether-session-server:1.0.0
```

Avoid floating `latest` or preview tags in production. The digest of a release image is only known after it is built, so these examples name the version tag only: add `@sha256:<digest>` from the published release before deploying. When using a repository checkout, inspect the rendered Compose image: an immutable release source tag can still name or pin an older image. Verify the digest against the published release build, as described in [the release process](/development/release/).

#### Option B: Build from Source (Docker)

```bash
# Build the image
docker build --build-arg BUILD_MODE=release \
  -f infra/docker/server.Dockerfile \
  -t owp-session-server ./src/server

# Run the container
JWT_SECRET="$(openssl rand -base64 32)"
printf 'Configure this same JWT secret in the WatchTogether plugin: %s\n' "$JWT_SECRET"
docker run -d \
  --name owp-session \
  -p 127.0.0.1:3000:3000 \
  -v owp-saved-rooms:/data/openwatchparty \
  -e PERSISTENT_ROOMS_DIR="/data/openwatchparty" \
  -e TRUSTED_PROXIES="172.16.0.0/12" \
  -e ALLOWED_ORIGINS="https://jellyfin.example.com" \
  -e JWT_SECRET="$JWT_SECRET" \
  owp-session-server
```

#### Option C: Build from Source (Native)

Requirements:
- Rust 1.100.1 or newer

```bash
export ALLOWED_ORIGINS="https://jellyfin.example.com"
export JWT_SECRET="$(openssl rand -base64 32)"
export HOST=127.0.0.1
printf 'Configure this same JWT secret in the WatchTogether plugin: %s\n' "$JWT_SECRET"
cd src/server
cargo build --release
./target/release/session-server
```

To let the host save rooms, also set `PERSISTENT_ROOMS_DIR` to a directory the server can write to before starting it, for example `export PERSISTENT_ROOMS_DIR="$HOME/watchtogether-rooms"`.

### Jellyfin Plugin

#### Option A: Via Jellyfin Plugin Repository (Recommended)

Install directly from Jellyfin's plugin interface:

1. Go to **Dashboard** > **Plugins** > **Repositories**
2. Click **Add** and enter:
   ```
   https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json
   ```
3. Go to **Catalog** tab
4. Find **WatchTogether** and click **Install**
5. Restart Jellyfin
6. Open the plugin dashboard and verify native client injection

This method provides automatic update notifications when new versions are released.

#### Option B: Manual Download

1. **Download the Plugin**

   Download the canonical plugin archive from the [releases page](https://github.com/francotosqui/WatchTogether/releases):

   ```bash
   curl -fLO https://github.com/francotosqui/WatchTogether/releases/download/v1.0.0/OpenWatchParty-v1.0.0.zip
   ```

   The archive contains the canonical `OpenWatchPartyPlugin.dll` assembly, its dependencies, and `meta.json`.

2. **Install to Jellyfin**

   Extract the zip to your Jellyfin plugins directory:

   ```bash
   # Linux (Docker)
   unzip OpenWatchParty-v1.0.0.zip -d /tmp/owp
   docker cp /tmp/owp/. jellyfin:/config/plugins/OpenWatchParty/

   # Linux (native)
   sudo unzip OpenWatchParty-v1.0.0.zip -d /var/lib/jellyfin/plugins/OpenWatchParty/

   # Windows
   # Extract to: C:\ProgramData\Jellyfin\Server\plugins\OpenWatchParty\
   ```

3. **Restart Jellyfin**

   ```bash
   # Docker
   docker restart jellyfin

   # Systemd
   sudo systemctl restart jellyfin
   ```

4. **Verify Client Injection**

   Open the WatchTogether plugin dashboard, run diagnostics, then reload Jellyfin Web.

## Verification

### Check Session Server

```bash
# Check if server is running
curl http://localhost:3000/health

# Expected response: HTTP 200 with JSON containing "status":"ok"
```

### Check Plugin

1. Go to **Dashboard** > **Plugins**
2. "WatchTogether" should appear in the plugin list
3. Check the logs for startup messages:
   ```
    [OpenWatchParty] JWT authentication is enabled.
    ```
   Development only:
    ```
    [OpenWatchParty] Explicit insecure development mode is enabled.
    ```

   A missing secret without explicit insecure opt-in blocks token issuance and server startup.

### Test the UI

1. Open any video in Jellyfin
2. Move the pointer over the video and look for the **Watch Party** button (a screen with two viewers) in the player header, next to SyncPlay and Cast
3. Click to open the panel

## Environment Variables

### Session Server

| Variable | Default | Description |
|----------|---------|-------------|
| `PORT` | `3000` | Server port |
| `HOST` | `0.0.0.0` | Bind address |
| `ALLOWED_ORIGINS` | `http://localhost:8096,https://localhost:8096` | Exact allowed browser origins (comma-separated); avoid `*` |
| `JWT_SECRET` | required in `hs256` and `hybrid` | Shared secret for HS256 tokens; unused in asymmetric-only mode |
| `JWT_AUTH_MODE` | `hs256` | `hs256`, `hybrid`, or `asymmetric`; see [Configuration](/operations/configuration/#environment-variables) |
| `ALLOW_INSECURE_NO_AUTH` | `false` | Explicit development-only override; never enable in production |
| `LOG_LEVEL` | `info` | Logging level |
| `PERSISTENT_ROOMS_DIR` | unset (saving off) | Where [saved rooms](/operations/configuration/#saved-room-sessions) are stored |

Releases include SHA-256 checksums, Sigstore signature bundles, build attestations and SBOMs for downloadable plugin and CLI artifacts. For the session-server container, use a version tag plus the published digest rather than a floating tag. See [Plugin Updates](/operations/plugin-updates/) for upgrade checks.

### Example

```bash
JWT_SECRET="$(openssl rand -base64 32)"
printf 'Configure this same JWT secret in the WatchTogether plugin: %s\n' "$JWT_SECRET"
docker run -d \
  -p 127.0.0.1:3000:3000 \
  -v owp-saved-rooms:/data/openwatchparty \
  -e PERSISTENT_ROOMS_DIR="/data/openwatchparty" \
  -e TRUSTED_PROXIES="172.16.0.0/12" \
  -e ALLOWED_ORIGINS="https://jellyfin.example.com" \
  -e JWT_SECRET="$JWT_SECRET" \
  -e LOG_LEVEL="debug" \
  ghcr.io/francotosqui/watchtogether-session-server:1.0.0
```

## Firewall Configuration

Ensure these ports are accessible:

| Port | Service | Direction |
|------|---------|-----------|
| 80, 443 | Reverse proxy HTTP/HTTPS | Public inbound as required for certificate issuance and remote access |
| 8096, 8920 | Jellyfin HTTP/HTTPS | Keep private behind the reverse proxy unless intentionally serving Jellyfin directly |
| 3000 | Session server | Loopback or private proxy network only (your home network if you run [without a proxy](#at-home-without-a-reverse-proxy)); never expose directly to the public internet |

For remote guests, expose HTTPS/WSS on the reverse proxy and route `/ws` (and `/invite` when using invite links) to the session server. Do not open public firewall access to raw port 3000. See [deployment](/operations/deployment/#reverse-proxy-configuration).

### UFW (Ubuntu)

```bash
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
```

### firewalld (Fedora/CentOS)

```bash
sudo firewall-cmd --permanent --add-port=80/tcp
sudo firewall-cmd --permanent --add-port=443/tcp
sudo firewall-cmd --reload
```

## Troubleshooting Installation

### Plugin not appearing
- Ensure the DLL is in the correct plugins directory
- Check file permissions
- Restart Jellyfin completely

### Script not loading
- Verify the Custom HTML entry is exactly correct
- Check browser console for errors (F12)
- Try a hard refresh (Ctrl+F5)

### Cannot connect to session server
- Verify the server is running: `docker ps`
- Check firewall rules
- Verify the WebSocket URL in client

For more troubleshooting, see [Troubleshooting Guide](/operations/troubleshooting/).

## Next Steps

- [Configuration](/operations/configuration/) - Configure options
- [Security](/operations/security/) - Set up authentication
- [Deployment](/operations/deployment/) - Production deployment
