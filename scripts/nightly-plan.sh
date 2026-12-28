#!/bin/sh
# which nightly jobs went red, as a matrix for the trace job: [{name, os}]. a job github never gave a machine (a mac
# runner) reads as failed to the jobs that wait on it, so each is checked against the run's real jobs: only a job that
# ran and failed is traced. starved-rerun.yml runs the starved one again
#   RESULTS='<toJSON(needs)>' REPO=owner/name RUN_ID=123 sh scripts/nightly-plan.sh
set -eu
: "${RESULTS:?}" "${REPO:?}" "${RUN_ID:?}"
jobs=$(gh api --paginate "repos/$REPO/actions/runs/$RUN_ID/jobs" --jq '[.jobs[] | select(.conclusion == "failure") | .name]' | jq -s 'add // []')
fails=$(printf '%s' "$RESULTS" | jq -c --argjson ran "$jobs" '
  [ to_entries[]
    | select(.key != "range" and .value.result == "failure")
    | .key as $k
    | select($ran | any(. == $k or startswith($k + " / ")))
    | { name: $k, os: ({ windows: "windows-latest", macos: "macos-15" }[$k] // "ubuntu-latest") } ]')
echo "fails=$fails" >> "${GITHUB_OUTPUT:-/dev/stdout}"
