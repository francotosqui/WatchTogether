#!/usr/bin/env bash
set -euo pipefail

script=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)/changed-areas.sh
repository=$(mktemp -d)
trap 'rm -rf -- "${repository:?}"' EXIT
cd -- "$repository"
git init -q
git config user.name test
git config user.email test@example.invalid

change() {
    for path in "$@"; do
        mkdir -p "$(dirname "$path")"
        echo "$RANDOM$RANDOM" >> "$path"
    done
    git add -A
    git commit -qm change
}

expect() {
    local context=$1 output=$2 line
    shift 2
    for line in "$@"; do
        grep -Fxq "$line" <<< "$output" || {
            printf '%s: expected %s in:\n%s\n' "$context" "$line" "$output" >&2
            exit 1
        }
    done
}

change README.md
change docs/page.md infra/scripts/verdict.mjs
expect 'a pull request that only touches documents' "$(GITHUB_EVENT_NAME=pull_request "$script")" \
    app=false dependencies=false image=false
expect 'a push' "$(GITHUB_EVENT_NAME=push BEFORE=$(git rev-parse HEAD^) "$script")" app=true dependencies=false

change src/clients/jellyfin-web/state.js
expect 'a pull request that touches the client' "$(GITHUB_EVENT_NAME=pull_request "$script")" app=true dependencies=false
first=$(git rev-parse HEAD)
change src/server/Cargo.lock
change infra/docker/server.Dockerfile
expect 'a push of two commits' "$(GITHUB_EVENT_NAME=push BEFORE=$first "$script")" \
    "base=$first" dependencies=true image=true
expect 'a new branch' "$(GITHUB_EVENT_NAME=push BEFORE=0000000000000000000000000000000000000000 "$script")" \
    "base=$(git rev-parse HEAD^)" dependencies=false image=true

echo 'changed area checks passed'
