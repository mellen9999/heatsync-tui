#!/bin/sh
# re-run the ci jobs github never gave a machine. now and then a hosted mac runner is never assigned: the job
# sits queued for 15 minutes, github cancels it and the run reads as failed, with no line of ours ever run.
# that says nothing about the code, so it is run again, at most twice. a job that started and failed is a real
# answer and is left red: nothing here can turn a broken build green.
#   REPO=owner/name RUN_ID=123 RUN_ATTEMPT=1 sh scripts/ci-rerun-starved.sh
#   DRY=1 ...   say what it would do, change nothing
# starved = cancelled, no runner, no step. every job that did not pass must be starved, or the run is left alone.
set -eu
: "${REPO:?}" "${RUN_ID:?}" "${RUN_ATTEMPT:?}"
for tool in gh; do command -v "$tool" >/dev/null || { echo "ci-rerun-starved: $tool is not installed" >&2; exit 1; }; done

case "$RUN_ATTEMPT" in '' | *[!0-9]*) echo "ci-rerun-starved: not an attempt number: $RUN_ATTEMPT" >&2; exit 1 ;; esac
if [ "$RUN_ATTEMPT" -ge 3 ]; then
  echo "run $RUN_ID starved on attempt $RUN_ATTEMPT too: left red, a person looks"
  exit 0
fi

# one line per job that did not pass: "<starved|real> <name>"
jobs=$(gh api --paginate "repos/$REPO/actions/runs/$RUN_ID/attempts/$RUN_ATTEMPT/jobs" --jq '
  .jobs[]
  | select(.conclusion != null and .conclusion != "success" and .conclusion != "skipped")
  | (if .conclusion == "cancelled" and ((.runner_id // 0) == 0) and ((.steps // []) | length) == 0
     then "starved" else "real" end) + " " + .name')
if [ -z "$jobs" ]; then
  echo "run $RUN_ID attempt $RUN_ATTEMPT: every job passed, nothing to do"
  exit 0
fi
if printf '%s\n' "$jobs" | grep -q '^real '; then
  echo "run $RUN_ID attempt $RUN_ATTEMPT has a job that ran and did not pass: left red"
  printf '%s\n' "$jobs" | sed 's/^/  /'
  exit 0
fi

n=$(printf '%s\n' "$jobs" | grep -c '^starved ')
echo "run $RUN_ID attempt $RUN_ATTEMPT: $n job(s) never got a machine"
printf '%s\n' "$jobs" | sed 's/^/  /'
if [ -n "${DRY:-}" ]; then
  echo "dry: would re-run them"
  exit 0
fi
gh api -X POST --silent "repos/$REPO/actions/runs/$RUN_ID/rerun-failed-jobs"
echo "asked github to run them again"
