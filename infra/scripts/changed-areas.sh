#!/usr/bin/env bash
# Print which slow or conditional checks a change needs, as GitHub Actions
# outputs: app (end-to-end and upgrade), dependencies (new advisories) and
# image (server image scan), plus the commit to compare against.
#
# A push to dev or main always runs the app checks: its verdict speaks for the
# whole branch, not only for the last change.
set -euo pipefail

event=${GITHUB_EVENT_NAME:?}
before=${BEFORE:-}

if [[ $event == pull_request ]]; then
    # The checkout is the merge commit, whose first parent is the target branch.
    base=$(git rev-parse HEAD^1)
elif [[ $before =~ ^[0-9a-f]{40}$ ]] && { git cat-file -e "$before^{commit}" 2>/dev/null ||
    git fetch --quiet --depth=1 origin "$before" 2>/dev/null; }; then
    base=$before
else
    # A new or rewritten branch: compare with the previous commit.
    base=$(git rev-parse HEAD^1)
fi

changed=$(git diff --name-only "$base" HEAD)

touches() {
    grep -qE "$1" <<< "$changed" && echo true || echo false
}

app=true
if [[ $event == pull_request ]]; then
    app=$(touches '^(src/|e2e/|infra/docker/|infra/just/|justfile$|global\.json$|version\.json$|infra/scripts/(download-dev-media|provision-dev-users)\.py$|infra/scripts/(test-upgrade\.sh|write-plugin-meta\.sh)$|infra/scripts/tests/(lab-upgrade\.py|upgrade-server\.mjs)$|\.github/workflows/(checks|e2e)\.yml$)')
fi

printf 'base=%s\n' "$base"
printf 'app=%s\n' "$app"
printf 'dependencies=%s\n' "$(touches '(^|/)(Cargo\.lock|package-lock\.json|packages\.lock\.json)$|^infra/scripts/advisories\.mjs$')"
printf 'image=%s\n' "$(touches '^infra/docker/server\.Dockerfile$')"
