#!/bin/sh
# what changed since the last green night: the commits and the files, written to the run's summary, and the last
# green sha handed on (last_green=) so a red job knows what to compare against. needs a full clone.
#   REPO=owner/name SHA=<this night's commit> sh scripts/nightly-range.sh
# the last green night = the newest green run of nightly.yml on main whose commit is this one or an ancestor of it
set -eu
: "${REPO:?}" "${SHA:?}"
out=${GITHUB_OUTPUT:-/dev/stdout}
sum=${GITHUB_STEP_SUMMARY:-/dev/stdout}

last=""
# no nightly run yet (or github down) reads as none: the night still runs, only the range is missing
greens=$(gh api "repos/$REPO/actions/workflows/nightly.yml/runs?status=success&branch=main&per_page=30" --jq '.workflow_runs[].head_sha' 2>/dev/null) || greens=""
for c in $greens; do
  if [ "$c" = "$SHA" ] || { git cat-file -e "$c^{commit}" 2>/dev/null && git merge-base --is-ancestor "$c" "$SHA"; }; then
    last=$c
    break
  fi
done
echo "last_green=$last" >> "$out"

{
  echo "### what changed since the last green night"
  if [ -z "$last" ]; then
    echo "no earlier green night on main: no range to show, and a red job here has nothing to be compared with"
  elif [ "$last" = "$SHA" ]; then
    echo "this commit (\`$(git rev-parse --short "$SHA")\`) was already green on an earlier night: nothing changed"
  else
    n=$(git rev-list --count "$last..$SHA")
    echo "\`$(git rev-parse --short "$last")\` (last green) to \`$(git rev-parse --short "$SHA")\` (this night): **$n commit(s)**"
    echo
    git log --format='- `%h` %s' "$last..$SHA" | head -n 60
    [ "$n" -gt 60 ] && echo "- ... and $((n - 60)) more"
    echo
    files=$(git diff --name-only "$last" "$SHA")
    echo "files changed: **$(printf '%s\n' "$files" | grep -c .)**"
    echo
    echo '```'
    printf '%s\n' "$files" | head -n 80
    [ "$(printf '%s\n' "$files" | grep -c .)" -gt 80 ] && echo "..."
    echo '```'
  fi
} >> "$sum"
