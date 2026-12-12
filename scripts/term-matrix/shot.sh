#!/usr/bin/env bash
# runs inside the container, as the plain user: one terminal, one mode, pictures taken and counted
# usage: shot.sh <terminal> <pics|names|bare|zebra|lowcolour|light|force|own> <none|on|off|scr>   → a line in /work/results.tsv
set -u
term=$1 mode=$2 tm=${3:-none}
tag=$term-$mode-$tm
d=/work/$tag; rm -rf "$d"; mkdir -p "$d"
export DISPLAY=:99 XDG_RUNTIME_DIR=/run/user/1000
here=$(dirname "$(readlink -f "$0")")

# foot only speaks wayland: a headless sway stands in for the display (wl.sh), keys go by wtype, shots by grim
wl=; [ "$term" = foot ] && wl=1
if [ -n "$wl" ]; then
  . "$here/wl.sh"; wl_up
else
  pgrep -x Xvfb >/dev/null || { Xvfb :99 -screen 0 1600x1000x24 -nolisten tcp >/dev/null 2>&1 & sleep 2; }
  xdotool mousemove 5 5
fi
key() { if [ -n "$wl" ]; then wtype -k "$1"; else xdotool key "$1"; fi; }

MODE=$mode nice -n 10 timeout 120 "$here/launch.sh" "$term" "$here/pane.sh" "$tag" "$mode" "$tm" >"$d/term.log" 2>&1 &
tpid=$!

# the biggest window on screen is the terminal
win() {
  local best=0 id
  for id in $(xdotool search --onlyvisible --name '' 2>/dev/null; xdotool search --onlyvisible --class '' 2>/dev/null); do
    eval "$(xdotool getwindowgeometry --shell "$id" 2>/dev/null)" || continue
    [ "$WIDTH $HEIGHT" = "1600 1000" ] && continue   # the root window
    [ $((WIDTH * HEIGHT)) -gt "$best" ] && best=$((WIDTH * HEIGHT)) && echo "$WIDTH $HEIGHT $X $Y $id"
  done | tail -1
}
if [ -n "$wl" ]; then
  sleep 3; W=1600 H=1000 X=0 Y=0
else
  for _ in $(seq 40); do sleep 1; g=$(win); [ -n "$g" ] && [ "${g%% *}" -gt 300 ] && break; done
  set -- $g; W=${1:-0} H=${2:-0} X=${3:-0} Y=${4:-0}
  xdotool windowfocus "${5:-0}" 2>/dev/null
fi
sleep 12                                    # the app connects to nothing, fills from the mock feed
[ -n "$wl" ] || xdotool mousemove $((X + W / 2)) $((Y + H / 2))
snap() { if [ -n "$wl" ]; then grim "$d/$1.png"; else import -window root -crop "${W}x${H}+${X}+${Y}" +repage "$d/$1.png"; fi; }
snap live
key Prior; sleep 1                  # page up: the chat stops following new lines
snap a; sleep 0.4; snap b; sleep 0.4; snap c; sleep 0.7; snap d
key End; sleep 1.5; snap bottom     # back to the live end: nothing stale may stay behind
key q; sleep 1
kill "$tpid" 2>/dev/null; sleep 1
[ -z "$wl" ] || wl_down

# numbers: the chat part of the window (not the tab bar or the key line)
cy=$((H * 8 / 100)); ch=$((H * 84 / 100))
crop="${W}x${ch}+0+${cy}"
inks=$(magick "$d/a.png" -crop "$crop" +repage -depth 8 txt:- | awk '
  BEGIN { split("255,208,64 232,160,40 255,140,160 255,140,30 80,170,255 130,80,215 40,170,170 90,200,120 240,190,140 226,53,69", I, " ") }
  /^[0-9]/ { s=$0; sub(/^[^(]*\(/, "", s); sub(/\).*/, "", s); split(s, c, ",")
    for (k in I) { split(I[k], t, ","); dr=c[1]-t[1]; dg=c[2]-t[2]; db=c[3]-t[3]
      if (dr<0) dr=-dr; if (dg<0) dg=-dg; if (db<0) db=-db
      if (dr<=20 && dg<=20 && db<=20) { n++; break } } }
  END { print n+0 }')
colours=$(magick "$d/a.png" -crop "$crop" +repage -format %k info:)
diff() { magick compare -metric AE "$d/$1.png" "$d/$2.png" null: 2>&1 | awk '{printf "%d\n", $1+0}'; }
# the chat crop of two shots, so the tab bar clock or ticker never counts
for s in a b c d; do magick "$d/$s.png" -crop "$crop" +repage "$d/$s.crop.png"; done
anim=$(for p in "b c" "c d"; do set -- $p; diff "$1.crop" "$2.crop"; done | sort -n | tail -1)
bytes() { LC_ALL=C grep -a -c -P "$1" "$d/bytes.log" 2>/dev/null || true; }
kitty=$(grep -a -o -P '\x1b_G' "$d/bytes.log" 2>/dev/null | wc -l)
sixel=$(grep -a -o -P '\x1bP[0-9;]*q' "$d/bytes.log" 2>/dev/null | wc -l)
iterm=$(grep -a -o -P '\x1b\]1337;File' "$d/bytes.log" 2>/dev/null | wc -l)
wrap=$(grep -a -o -P '\x1bPtmux;' "$d/bytes.log" 2>/dev/null | wc -l)
bg24=$(grep -a -o -P '\x1b\[48;2;' "$d/bytes.log" 2>/dev/null | wc -l)
case $term in
  kitty) ver=$(kitty --version | awk '{print $2}') ;;
  ghostty) ver=$(ghostty --version | awk '/^Ghostty/ {print $2}') ;;
  wezterm) ver=$(wezterm --version | awk '{print $2}') ;;
  contour) ver=$(contour version 2>/dev/null | awk 'NR==1 {print $NF}') ;;
  xterm) ver=$(xterm -version | awk '{print $1 $2}') ;;
  st) ver=$(st -v 2>&1 | head -1) ;;
  mlterm) ver=$(mlterm --version 2>&1 | head -1 | awk "{print \$3}") ;;
  foot) ver=$(foot --version | awk '{print $3}') ;;
  alacritty) ver=$(alacritty --version | awk "{print \$2}") ;;
  gnome-terminal) ver=$(gnome-terminal --version 2>/dev/null | sed -n 's/.*Terminal \([0-9.]*\) using VTE \([0-9.]*\).*/\1 (vte \2)/p') ;;
  *) ver=$("$term" --version 2>&1 | head -1) ;;
esac
[ "$tm" = none ] || ver="$ver + $(tmux -V)"
printf '%s\t%s\t%s\t%s\tkitty=%s sixel=%s iterm2=%s tmuxwrap=%s bg24=%s\tinks=%s\tcolours=%s\tanim_px=%s\n' \
  "$term" "$ver" "$mode" "$tm" "$kitty" "$sixel" "$iterm" "$wrap" "$bg24" "$inks" "$colours" "$anim" | tee -a /work/results.tsv
