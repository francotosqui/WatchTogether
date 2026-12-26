#!/usr/bin/env bash
# Upgrade from the last published version to this checkout: the plugin on the
# newest Jellyfin (settings, tokens and going back) and the session server
# (saved sessions). Everything it creates is disposable. Needs Docker, Python 3
# and Node.js 22 or later.
set -euo pipefail

repository_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
# Higher than any published version, so Jellyfin takes it as an update.
candidate_version=99.0.0
output=$(mktemp -d)
trap 'rm -rf -- "${output:?}"' EXIT

docker run --rm \
    --user "$(id -u):$(id -g)" \
    -e HOME=/tmp \
    -e DOTNET_CLI_HOME=/tmp/.dotnet \
    -v "$repository_root:/source:ro" \
    -v "$output:/output" \
    -w /tmp \
    mcr.microsoft.com/dotnet/sdk:10.0@sha256:2fa828c68761b1b8c23d7662dc134421b9d3b59fe1425fdbc80804e390cdb24d \
    bash -euo pipefail -c '
        mkdir /tmp/build && cd /source
        tar --exclude=node_modules --exclude=target --exclude=bin --exclude=obj --exclude=dist \
            -cf - global.json version.json src/plugins src/clients | tar -xf - -C /tmp/build
        cd /tmp/build
        dotnet publish src/plugins/jellyfin/OpenWatchParty/OpenWatchPartyPlugin.csproj \
            -c Release -p:RestoreLockedMode=true -p:OpenWatchPartyVersion="$1" -o /output
    ' _ "$candidate_version"

python3 "$repository_root/infra/scripts/tests/lab-upgrade.py" \
    --dist "$output" --version "$candidate_version.0"

docker build -f "$repository_root/infra/docker/server.Dockerfile" \
    --build-arg BUILD_MODE=dev -t openwatchparty/session-server:test "$repository_root/src/server"
node "$repository_root/infra/scripts/tests/upgrade-server.mjs" openwatchparty/session-server:test
