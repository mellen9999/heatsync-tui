#!/usr/bin/env bash
# the terminals the readme names, run for real: each one is started on a virtual screen inside one docker
# container (host network, no window on your desktop), the demo is run in it, and the screen is photographed
# and counted. one command, prints a table; the shots stay in the output folder.
#   scripts/term-matrix/run.sh [-b BINARY] [-o OUTDIR] [terminal…]
#   terminals: kitty ghostty wezterm contour xterm mlterm foot st gnome-terminal alacritty (default: all)
#   binary:    $HEATSYNC_TUI, else target/release/heatsync-tui, else heatsync-tui on the path
#   outdir:    ~/.cache/heatsync-term-matrix
#   run.sh clean   removes the container (not the shots)
# first run installs the terminals into the container (a few minutes); later runs reuse it.
set -euo pipefail

say() { printf 'term-matrix: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
name=hs-term-matrix

[ "${1:-}" != clean ] || { docker rm -f "$name" >/dev/null 2>&1 || true; say "container removed"; exit 0; }

bin=${HEATSYNC_TUI:-} out=${XDG_CACHE_HOME:-$HOME/.cache}/heatsync-term-matrix
while getopts b:o: o; do
  case $o in b) bin=$OPTARG ;; o) out=$OPTARG ;; *) die "usage: run.sh [-b BINARY] [-o OUTDIR] [terminal…]" ;; esac
done
shift $((OPTIND - 1))
if [ -z "$bin" ]; then
  for c in "$here/../../target/release/heatsync-tui" "$(command -v heatsync-tui || true)"; do
    [ -x "$c" ] && bin=$c && break
  done
fi
[ -n "$bin" ] && [ -x "$bin" ] || die "no binary: give -b PATH or set HEATSYNC_TUI"
terms=("$@"); [ ${#terms[@]} -gt 0 ] || terms=(kitty ghostty wezterm contour xterm mlterm foot st gnome-terminal alacritty)
command -v docker >/dev/null || die "docker is needed"

mkdir -p "$out"; chmod 777 "$out"
links=$(ip -o link 2>/dev/null | wc -l)
if ! docker inspect "$name" >/dev/null 2>&1; then
  say "creating the container (host network, 4 cpus)"
  docker run -d --name "$name" --network host --cpus 4 -v "$here:/harness:ro" -v "$out:/work" \
    archlinux:latest sleep infinity >/dev/null
fi
# the /work mount is fixed when the container is made: results land there, so read from there
mounted=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/work"}}{{.Source}}{{end}}{{end}}' "$name")
[ "$mounted" = "$out" ] || { say "container already writes results to $mounted (run.sh clean to move it)"; out=$mounted; }
docker start "$name" >/dev/null
docker exec "$name" test -e /var/lib/term-matrix-ready || {
  say "installing the terminals (first run only)"
  docker exec "$name" /harness/setup.sh >"$out/setup.log" 2>&1 || die "setup failed, see $out/setup.log"
  docker exec "$name" touch /var/lib/term-matrix-ready
}
docker cp "$bin" "$name:/usr/local/bin/heatsync-tui"
say "binary: $("$bin" --version 2>&1 | head -1)"

rm -f "$out/results.tsv"
docker exec -u tm "$name" nice /harness/matrix.sh "${terms[@]}" 2>&1 | { grep -v 'deprecated in IMv7' || true; } >&2
echo
"$here/table.sh" "$out/results.tsv"
echo
say "shots in $out/<terminal>-<mode>-<tmux>/ (live, a..d, bottom .png); the byte log and diag next to them"
after=$(ip -o link 2>/dev/null | wc -l)
[ "$links" = "$after" ] || say "warning: network interfaces went from $links to $after"
