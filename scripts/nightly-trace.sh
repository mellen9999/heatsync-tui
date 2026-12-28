#!/bin/sh
# a nightly job went red: say whose fault it is. run on that job's own kind of machine.
#   1. run the check again on this night's commit. green = one-off, no fault
#   2. run it on the last green night's commit. red there too = the world moved (an advisory, a runner image,
#      an upstream), no fault in our commits
#   3. green there, red now = real: git bisect over the range names the first bad commit
# everything goes to the run's summary. it never fails the job: the night is already red, this only explains it
#   HEAD_SHA=<this night> LAST_GREEN=<last green night, may be empty> sh scripts/nightly-trace.sh <check name>
set -u
name=${1:?check name}
: "${HEAD_SHA:?}"
last=${LAST_GREEN:-}
sum=${GITHUB_STEP_SUMMARY:-/dev/stdout}

# the check script is copied out: a bisect checks out older commits, and the replay must be the same script each step
tmp=$(mktemp -d)
cp scripts/nightly-check.sh "$tmp/check.sh"
run() { sh "$tmp/check.sh" "$name"; }
at() { git checkout -q -f --detach "$1"; }

verdict() { printf '%s\n' "$*" >> "$sum"; }
verdict "### $name: red, traced"

echo "::group::$name again on this night's commit"
at "$HEAD_SHA"
run
rc=$?
echo "::endgroup::"
if [ "$rc" -eq 0 ]; then
  verdict "**no fault**: it passed when run again on the same commit (\`$(git rev-parse --short HEAD)\`). a one-off"
  exit 0
fi
if [ -z "$last" ]; then
  verdict "**red again**, and there is no earlier green night to compare with: the range is unknown, look at the log"
  exit 0
fi
if [ "$last" = "$HEAD_SHA" ]; then
  verdict "**red again, but this same commit was green on an earlier night**: nothing in the code changed, something outside did"
  exit 0
fi

echo "::group::$name on the last green night's commit"
at "$last"
run
rc=$?
echo "::endgroup::"
if [ "$rc" -ne 0 ]; then
  verdict "**no fault**: it is red on the last green night's commit (\`$(git rev-parse --short "$last")\`) too, so something outside the repo moved (a new advisory, a runner image, an upstream). no bisect"
  exit 0
fi

verdict "**real**: green on \`$(git rev-parse --short "$last")\`, red on \`$(git rev-parse --short "$HEAD_SHA")\`. bisecting $(git rev-list --count "$last..$HEAD_SHA") commit(s)"
at "$HEAD_SHA"
git bisect start "$HEAD_SHA" "$last" > /dev/null
echo "::group::git bisect run $name"
git bisect run sh "$tmp/check.sh" "$name" | tee "$tmp/bisect.log"
echo "::endgroup::"
# git words it "is the first bad commit" or, newer, "is the first 'bad' commit"
bad=$(sed -n "s/^\([0-9a-f]\{40\}\) is the first '\{0,1\}bad'\{0,1\} commit\$/\1/p" "$tmp/bisect.log" | head -n 1)
git bisect reset > /dev/null 2>&1
if [ -n "$bad" ]; then
  line=$(git show -s --format='`%h` %s' "$bad")
  verdict "**first bad commit: $line**"
  echo "::error title=nightly $name::first bad commit $line"
else
  verdict "the bisect did not land on one commit (a skipped step or a flaky check): its log is in the job"
fi
exit 0
