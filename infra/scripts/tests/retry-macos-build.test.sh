#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
script="$root/infra/scripts/retry-macos-build.sh"
workflow="$root/.github/workflows/publish.yml"
temporary_dir=$(mktemp -d)
trap 'rm -rf -- "$temporary_dir"' EXIT

mkdir "$temporary_dir/bin"
cat > "$temporary_dir/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
    *'--method POST '*) printf '%s\n' "$*" >> "$RERUN_LOG" ;;
    *'/releases/latest') printf '%s\n' "$RELEASE_JSON" ;;
    *'/publish.yml/runs?event=release&branch=v1.2.3&per_page=1') printf '{"workflow_runs":[{"id":7,"status":"%s"}]}\n' "$RUN_STATUS" ;;
    *'/runs/7/jobs?per_page=100') jq -n --arg name "$JOB_NAME" --arg conclusion "$CONCLUSION" \
        '{jobs: [{id: 1, name: "Sign & Attest Docker Image", conclusion: "cancelled"}, {id: 42, name: $name, conclusion: $conclusion}]}' ;;
    *) printf 'unexpected gh invocation: %s\n' "$*" >&2; exit 1 ;;
esac
EOF
chmod +x "$temporary_dir/bin/gh"

JOB_NAME=$(sed -n "s/^job_name='\(.*\)'$/\1/p" "$script")
export JOB_NAME
# The script finds the job by its name in the workflow.
grep -Fxq "    name: $JOB_NAME" "$workflow"

release() {
    jq -n --argjson age "$1" --argjson names "$2" \
        '{tag_name: "v1.2.3", published_at: (now - $age | floor | todate), assets: [$names[] | {name: .}]}'
}

check() {
    local expected=$1 description=$2
    : > "$temporary_dir/reruns"
    RERUN_LOG="$temporary_dir/reruns" GITHUB_REPOSITORY=owner/project \
        PATH="$temporary_dir/bin:$PATH" "$script" >/dev/null
    [[ $(wc -l < "$temporary_dir/reruns") -eq $expected ]] || {
        printf 'Wrong number of retries: %s\n' "$description" >&2
        exit 1
    }
}

hour=3600
missing='["owpctl-linux-x86_64"]'
complete='["owpctl-macos-aarch64", "owpctl-macos-x86_64"]'
export RELEASE_JSON RUN_STATUS=completed CONCLUSION=cancelled

RELEASE_JSON=$(release "$hour" "$missing"); check 1 'no Mac was free'
grep -Fq 'repos/owner/project/actions/jobs/42/rerun' "$temporary_dir/reruns"
RUN_STATUS=in_progress check 0 'still publishing'
CONCLUSION=failure check 0 'the build itself failed'
CONCLUSION=success check 0 'the build finished'
RELEASE_JSON=$(release "$hour" "$complete"); check 0 'macOS is already there'
RELEASE_JSON=$(release $((96 * hour)) "$missing"); check 0 'the release is old'

# A release must not wait for a Mac: only the macOS upload may need that job.
[[ $(grep -c 'needs:.*secure-owpctl-macos' "$workflow") -eq 1 ]] || {
    echo 'Only the macOS upload may depend on the macOS build' >&2
    exit 1
}

echo 'The macOS build is retried only when GitHub had no Mac.'
