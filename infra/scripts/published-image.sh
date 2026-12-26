#!/usr/bin/env bash
# Print the last published session server image, which production Compose pins.
set -euo pipefail

repository_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
grep -oE 'ghcr\.io/[a-z0-9._/-]+-session-server:[^[:space:]]+@sha256:[0-9a-f]{64}' \
    "$repository_root/infra/docker/prod/docker-compose.yml"
