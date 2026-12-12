#!/usr/bin/env bash
# a picture of the real app, headless: a private wayland compositor (dwl, no screen needed), foot (draws the
# emote pictures with sixel) and grim, so nothing appears on the screen you are working at and focus is never
# taken. the app runs with a throwaway config dir, so no login of yours is read.
#   scripts/shot.sh <out.webp> [--size WxH] [--wait SECONDS] [--keys KEYS] [--home DIR] [--crop] [--frames N] -- <heatsync-tui args…>
#   --size   the picture in pixels (default 1280x720)
#   --wait   seconds the app gets to connect and fill the chat before the picture (default 20)
#   --keys   keys typed into the app after the wait, one at a time (needs wtype), e.g. jjj to step three tabs
#   --home   use this prepared config dir (a login, settings) instead of an empty one
#   --crop   cut off the compositor's own bar and border, so only the terminal is left
#   --frames take this many pictures one after the other instead of one, and write a looping animated webp (needs img2webp)
#   binary: $HEATSYNC_TUI, else target/release, target/debug, else heatsync-tui on PATH
# everything it starts is stopped on the way out, also on an error or ctrl-c.
set -euo pipefail

say() { printf 'shot: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }

out="" size="1280x720" wait=20 home="" crop=0 keys="" frames=1
while [ $# -gt 0 ]; do
  case "$1" in
    --size) size="${2:?--size needs WxH}"; shift 2 ;;
    --wait) wait="${2:?--wait needs seconds}"; shift 2 ;;
    --keys) keys="${2:?--keys needs the keys to type}"; shift 2 ;;
    --home) home="${2:?--home needs a directory}"; shift 2 ;;
    --crop) crop=1; shift ;;
    --frames) frames="${2:?--frames needs a number}"; shift 2 ;;
    --) shift; break ;;
    -*) die "unknown option $1 — usage: scripts/shot.sh <out.webp> [--size WxH] [--wait SECONDS] [--keys KEYS] [--home DIR] [--crop] [--frames N] -- <heatsync-tui args…>" ;;
    *) [ -z "$out" ] || die "one output file only"; out="$1"; shift ;;
  esac
done
[ -n "$out" ] || die "usage: scripts/shot.sh <out.webp> [--size WxH] [--wait SECONDS] [--keys KEYS] [--home DIR] [--crop] [--frames N] -- <heatsync-tui args…>"
case "$size" in [0-9]*x[0-9]*) ;; *) die "--size wants WxH in pixels, like 1280x720" ;; esac
case "$wait" in ''|*[!0-9]*) die "--wait wants whole seconds" ;; esac
case "$frames" in ''|*[!0-9]*|0) die "--frames wants a whole number, 1 or more" ;; esac
[ "$frames" = 1 ] || command -v img2webp >/dev/null || die "missing img2webp — install it with: paru -S libwebp"
[ -z "$home" ] || [ -d "$home" ] || die "--home $home is not a directory"

[ -z "$keys" ] || command -v wtype >/dev/null || die "missing wtype — install it with: paru -S wtype"
case "$keys" in *[!A-Za-z0-9]*) die "--keys takes letters and digits only" ;; esac
[ "$crop" = 0 ] || command -v magick >/dev/null || die "missing magick — install it with: paru -S imagemagick"
# the app's arguments go through the compositor's own shell: only plain channel words may pass
for a in "$@"; do
  case "$a" in ''|*[!A-Za-z0-9_:+@./=-]*) die "argument '$a' is not a plain word (letters, digits and _ : + @ . / = -)" ;; esac
done

for dep in dwl foot grim cwebp wlr-randr; do
  command -v "$dep" >/dev/null || die "missing $dep — install it with: paru -S $(case $dep in cwebp) echo libwebp ;; wlr-randr) echo wlr-randr ;; *) echo "$dep" ;; esac)"
done

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${HEATSYNC_TUI:-}"
if [ -z "$bin" ]; then
  for c in "$root/target/release/heatsync-tui" "$root/target/debug/heatsync-tui"; do
    [ -x "$c" ] && { bin="$c"; break; }
  done
fi
[ -n "$bin" ] || bin="$(command -v heatsync-tui || true)"
[ -n "$bin" ] || die "no heatsync-tui binary — run: cargo build --release"

work="$(mktemp -d)"
cfg="${home:-$work/home}"
mkdir -p "$cfg" "$work/empty"
dwl_pid=""
cleanup() {
  trap - EXIT INT TERM
  if [ -n "$dwl_pid" ]; then
    pkill -P "$dwl_pid" 2>/dev/null || true
    kill "$dwl_pid" 2>/dev/null || true
    wait "$dwl_pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# what dwl runs once it is up: say which socket it made, then become the terminal. TMUX is dropped on
# purpose: a terminal that thinks it is inside tmux makes the app fall back to text emotes.
cat >"$work/start.sh" <<EOF
#!/bin/sh
echo "\$WAYLAND_DISPLAY" >"$work/display"
export HOME="$cfg" XDG_CONFIG_HOME="$cfg" TERM=foot
exec foot -f monospace:size=13 -e "$bin" "\$@"
EOF
chmod +x "$work/start.sh"

runtime="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
[ -d "$runtime" ] || die "no runtime dir at $runtime — set XDG_RUNTIME_DIR"

# headless backend, software drawing, no input devices; an empty cursor path means no pointer is drawn
env -u TMUX -u TMUX_PANE -u WAYLAND_DISPLAY -u DISPLAY \
  XDG_RUNTIME_DIR="$runtime" WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
  XCURSOR_PATH="$work/empty" XCURSOR_THEME=none \
  setsid dwl -s "$work/start.sh $*" >"$work/dwl.log" 2>&1 &
dwl_pid=$!

for _ in $(seq 1 50); do
  [ -s "$work/display" ] && break
  kill -0 "$dwl_pid" 2>/dev/null || die "the compositor stopped at once — $(tail -n 1 "$work/dwl.log")"
  sleep 0.2
done
[ -s "$work/display" ] || die "the compositor never came up"
export WAYLAND_DISPLAY
WAYLAND_DISPLAY="$(cat "$work/display")" XDG_RUNTIME_DIR="$runtime"

output="$(wlr-randr | awk 'NR==1{print $1}')"
[ -n "$output" ] || die "the compositor shows no output"
wlr-randr --output "$output" --custom-mode "$size" >/dev/null 2>&1 || say "could not set $size — keeping the default size"

sleep "$wait"
kill -0 "$dwl_pid" 2>/dev/null || die "the compositor stopped before the picture"
pgrep -P "$dwl_pid" >/dev/null || die "the terminal closed before the picture — did the app exit? (try its arguments by hand)"

for ((i = 0; i < ${#keys}; i++)); do
  wtype "${keys:i:1}"
  sleep 0.3
done
[ -z "$keys" ] || sleep 2
pgrep -P "$dwl_pid" >/dev/null || die "the app closed after the keys — one of them quit it?"

crop_to() {
  # dwl's bar is the top row and its border four pixels around the window; the picture keeps only the terminal
  local w h
  w="$(magick identify -format '%w' "$1")"
  h="$(magick identify -format '%h' "$1")"
  magick "$1" -crop "$((w - 8))x$((h - 26))+4+22" +repage "$1"
}

if [ "$frames" = 1 ]; then
  grim "$work/shot.png"
  [ "$crop" = 0 ] || crop_to "$work/shot.png"
  cwebp -quiet -q 90 -m 6 "$work/shot.png" -o "$out"
else
  started="$(date +%s%N)"
  for i in $(seq 1 "$frames"); do
    grim "$work/f$(printf %04d "$i").png"
  done
  # the pictures took as long as they took: each is shown for the average gap, so the loop plays at real speed
  gap="$(( ($(date +%s%N) - started) / 1000000 / frames ))"
  if [ "$crop" = 1 ]; then
    for f in "$work"/f*.png; do crop_to "$f"; done
  fi
  img2webp -loop 0 -lossy -q 70 -d "$gap" "$work"/f*.png -o "$out" >/dev/null
fi
say "wrote $out ($(wc -c <"$out") bytes)"
