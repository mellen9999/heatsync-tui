#!/bin/sh
# known security advisories against the exact crates in Cargo.lock, asked of osv.dev (rustsec publishes
# every advisory there). a vulnerability fails; an "unmaintained" / "unsound" notice is printed and passes.
# usage: sh scripts/audit.sh [path/to/Cargo.lock]      needs: curl, jq
#
# an advisory with no fix out yet can be accepted for a while in scripts/audit-allow.txt, one a line:
#   RUSTSEC-2026-0001 2027-03-01 why it does not reach us
# past its date the line stops counting. the same file is not needed to pass a notice.
#
# the check proves itself on every run: one extra question is a crate version known to be vulnerable
# (time 0.1.43, RUSTSEC-2020-0071). no answer for it means the database or this script went blind, and
# that fails too, so a quiet "0 found" can always be believed.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
lock=${1:-$root/Cargo.lock}
allow=$root/scripts/audit-allow.txt
api=https://api.osv.dev/v1
canary_name=time canary_version=0.1.43 canary_id=RUSTSEC-2020-0071
fail() { echo "audit: $*" >&2; exit 2; }
for tool in curl jq; do command -v "$tool" >/dev/null || fail "$tool is not installed"; done
[ -f "$lock" ] || fail "no lock file at $lock"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# every crate that came from crates.io, as "name version" (path and git crates have no advisories to ask for)
awk '
  /^\[\[package\]\]/ { if (src) print name, ver; name = ver = ""; src = 0; next }
  /^name = "/    { name = $3; gsub(/"/, "", name) }
  /^version = "/ { ver = $3; gsub(/"/, "", ver) }
  /^source = "registry\+https:\/\/github.com\/rust-lang\/crates.io-index"/ { src = 1 }
  END { if (src) print name, ver }
' "$lock" | sort -u > "$tmp/crates"
n=$(wc -l < "$tmp/crates" | tr -d ' ')
[ "$n" -gt 0 ] || fail "read no crates out of $lock"
[ "$n" -lt 1000 ] || fail "$n crates is past one question's limit of 1000"
# the canary rides along as one more question, unless the lock really holds that very crate
own_canary=0
if grep -qx "$canary_name $canary_version" "$tmp/crates"; then own_canary=1; else echo "$canary_name $canary_version" >> "$tmp/crates"; fi
asked=$(wc -l < "$tmp/crates" | tr -d ' ')

jq -Rn '{queries: [inputs | split(" ") | {package: {ecosystem: "crates.io", name: .[0]}, version: .[1]}]}' \
  < "$tmp/crates" > "$tmp/ask.json"

# three tries, a little apart: one dropped connection is not a finding
get() {
  out=$1; shift
  for wait in 0 3 9; do
    sleep "$wait"
    if curl -fsS --max-time 30 "$@" -o "$out"; then return 0; fi
  done
  return 1
}
get "$tmp/hits.json" -X POST -H 'content-type: application/json' --data-binary "@$tmp/ask.json" "$api/querybatch" ||
  fail "could not reach the advisory database (osv.dev). nothing was checked: run it again"
answers=$(jq '.results | length' "$tmp/hits.json") || fail "the advisory database answered something that is not json"
[ "$answers" -eq "$asked" ] || fail "asked about $asked crates, got $answers answers"
[ "$(jq '[.results[] | select(.next_page_token)] | length' "$tmp/hits.json")" -eq 0 ] ||
  fail "a crate has more advisories than one answer holds: read it by hand"

# "id name version" for every hit
jq -r --rawfile crates "$tmp/crates" '
  ($crates | split("\n") | map(select(. != ""))) as $c
  | .results | to_entries[] | .key as $i | (.value.vulns // [])[] | "\(.id) \($c[$i])"
' "$tmp/hits.json" > "$tmp/found"
grep -q "^$canary_id $canary_name $canary_version\$" "$tmp/found" ||
  fail "the database did not name $canary_id for $canary_name $canary_version, which has it: the check is blind"
if [ "$own_canary" -eq 1 ]; then cp "$tmp/found" "$tmp/ours"; else grep -v " $canary_name $canary_version\$" "$tmp/found" > "$tmp/ours" || true; fi

today=$(date -u +%Y-%m-%d)
# is any of these names (one finding's ids, comma separated) accepted, and not past its date? sets $until
allowed() {
  [ -f "$allow" ] || return 1
  for one in $(echo "$1" | tr ',' ' '); do
    until=$(awk -v id="$one" '$1 == id { print $2; exit }' "$allow")
    # dates as yyyy-mm-dd sort as text
    case "$until" in
      [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9])
        [ "$(printf '%s\n%s\n' "$today" "$until" | sort | head -1)" = "$today" ] && return 0 ;;
    esac
  done
  return 1
}

bad=0 notices=0 seen=" "
while read -r id name ver; do
  get "$tmp/v.json" "$api/vulns/$id" || fail "could not read $id from the advisory database"
  [ "$(jq -r '.withdrawn // ""' "$tmp/v.json")" = "" ] || continue
  # one finding has several names (RUSTSEC, GHSA, CVE): say it once, under the first one met
  group=$(jq -r '[.id] + (.aliases // []) | sort | join(",")' "$tmp/v.json")
  case "$seen" in *" $group|$name "*) continue ;; esac
  seen="$seen$group|$name "
  kind=$(jq -r '[.affected[]?.database_specific?.informational? // empty] | first // ""' "$tmp/v.json")
  what=$(jq -r '.summary // .details // "" | split("\n")[0]' "$tmp/v.json")
  fixed=$(jq -r '[.affected[]?.ranges[]?.events[]? | .fixed? // empty] | last // "none yet"' "$tmp/v.json")
  if [ -n "$kind" ]; then
    notices=$((notices + 1))
    echo "notice ($kind): $name $ver  $id  $what"
  elif allowed "$group"; then
    echo "accepted until $until: $name $ver  $id  $what"
  else
    bad=$((bad + 1))
    echo "VULNERABLE: $name $ver  $id  $what"
    echo "  fixed in: $fixed   https://osv.dev/vulnerability/$id"
  fi
done < "$tmp/ours"

echo "audit: $n crates, $bad vulnerable, $notices notice(s)"
if [ "$bad" -gt 0 ]; then
  echo "fix: cargo update -p <crate> to a fixed version, then run this again."
  echo "no fix out and it cannot reach us? accept it with a date and a reason in scripts/audit-allow.txt"
  exit 1
fi
