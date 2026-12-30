#!/usr/bin/env bash
# Run the macOS job of the latest release again when GitHub had no Mac for it.
# A build that really failed is left alone: repeating it would fail the same way.
set -euo pipefail

repository=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY must be set}
job_name='Build, Sign & Attest owpctl (macOS)'
max_age_days=3

release=$(gh api "repos/$repository/releases/latest")
tag=$(jq -er '.tag_name' <<< "$release")

if jq -e '[.assets[].name] | contains(["owpctl-macos-aarch64", "owpctl-macos-x86_64"])' <<< "$release" >/dev/null; then
    echo "$tag already has owpctl for macOS."
    exit 0
fi
if jq -e --argjson days "$max_age_days" '(now - (.published_at | fromdate)) > $days * 86400' <<< "$release" >/dev/null; then
    echo "$tag is older than $max_age_days days: not trying again."
    exit 0
fi

run_id=$(gh api "repos/$repository/actions/workflows/publish.yml/runs?event=release&branch=$tag&per_page=1" \
    | jq -r '.workflow_runs[0] | select(.status == "completed") | .id // empty')
if [[ -z $run_id ]]; then
    echo "The publication of $tag has not finished."
    exit 0
fi

job_id=$(gh api "repos/$repository/actions/runs/$run_id/jobs?per_page=100" \
    | jq -r --arg name "$job_name" '.jobs[] | select(.name == $name and .conclusion == "cancelled") | .id')
if [[ -z $job_id ]]; then
    echo "The macOS job of $tag was not cancelled: see run $run_id."
    exit 0
fi

# This also runs the job that uploads the files, which depends on it.
gh api --method POST "repos/$repository/actions/jobs/$job_id/rerun"
echo "Asked GitHub to build owpctl for macOS again for $tag."
