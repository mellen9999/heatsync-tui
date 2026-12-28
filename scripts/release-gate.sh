#!/bin/sh
# a release is cut only from a commit the whole gate has passed: main's ci green on it AND a nightly run on it green
# (windows, macos, any-terminal, packaged, audit). rust gates on linux miss mac and windows, and the push ci is linux
# only now. run it before `cargo publish` (CONTRIBUTING.md); release.yml runs it again on the tag.
#   sh scripts/release-gate.sh [sha]      default: this checkout's HEAD. needs: gh (logged in), jq
set -eu
for tool in gh jq git; do command -v "$tool" >/dev/null || { echo "release-gate: $tool is not installed" >&2; exit 1; }; done
repo=${GH_REPO:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}
sha=$(git rev-parse "${1:-HEAD}^{commit}")
short=$(printf '%s' "$sha" | cut -c1-8)
fail=0
say() { printf '%s\n' "$*"; }

say "release gate for $short"

# 1. ci on main for this commit
ci=$(gh api "repos/$repo/actions/workflows/ci.yml/runs?head_sha=$sha&event=push&branch=main&per_page=10" \
  --jq '[.workflow_runs[] | select(.status == "completed" and .conclusion == "success")] | length')
if [ "$ci" -gt 0 ]; then
  say "  ok    ci is green on $short"
else
  fail=1
  say "  STOP  ci is not green on $short. push it to main and wait: gh run list -w ci -b main -L 3"
fi

# 2. a green nightly on this exact commit, and every leg a release needs ran and passed (a skipped leg is not a pass)
nightly=$(gh api "repos/$repo/actions/workflows/nightly.yml/runs?head_sha=$sha&per_page=20" \
  --jq '[.workflow_runs[] | select(.status == "completed" and .conclusion == "success")] | first | .id // empty' 2>/dev/null) || nightly=""  # a nightly.yml not on github yet reads as none
if [ -n "$nightly" ]; then
  jobs=$(gh api --paginate "repos/$repo/actions/runs/$nightly/jobs" --jq '.jobs[] | [.name, .conclusion] | @tsv')
  for leg in windows macos any-terminal packaged audit; do
    if printf '%s\n' "$jobs" | awk -F'\t' -v leg="$leg" '($1 == leg || index($1, leg " / ") == 1 || index($1, leg " (") == 1) && $2 == "success" { ok = 1 } END { exit !ok }'; then
      say "  ok    nightly $leg passed (run $nightly)"
    else
      fail=1
      say "  STOP  nightly run $nightly has no passing $leg leg"
    fi
  done
else
  fail=1
  state=$(gh api "repos/$repo/actions/workflows/nightly.yml/runs?head_sha=$sha&per_page=1" --jq '.workflow_runs[0] | if . then "run \(.id) is \(.status) \(.conclusion // "")" else "" end' 2>/dev/null) || state=""
  if [ -n "$state" ]; then
    say "  STOP  no green nightly on $short ($state)"
    say "        a red night: read its summary (what changed, whose fault), fix, push, then run it again"
  else
    say "  STOP  no nightly has run on $short"
  fi
  say "        start one: gh workflow run nightly --ref main -R $repo"
  say "        watch it: gh run watch \$(gh run list -w nightly -b main -L 1 --json databaseId --jq '.[0].databaseId') -R $repo --exit-status"
  say "        (it runs on main's newest commit: this must be that commit. it takes about 10 minutes, up to 25 if github is slow with macs)"
fi

if [ "$fail" -ne 0 ]; then
  say
  say "not releasing: nothing is published or tagged until both are green on the same commit"
  exit 1
fi
say "release gate passed for $short"
