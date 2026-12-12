#!/usr/bin/env bash
# foot (sixel, wayland only) in a headless sway with software rendering, no screen of yours touched.
# (sway ships with a capability a container may not grant: `setcap -r /usr/bin/sway` as root there fixes "operation not permitted")
# runs inside the container as the plain user: foot.sh <tag> <pics|names>  → /work/<tag>/{live,a,b,c,d,bottom}.png + bytes.log
set -u
tag=$1 mode=${2:-pics}
d=/work/$tag; mkdir -p "$d"
export XDG_RUNTIME_DIR=/tmp/xdg-tm WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 LIBGL_ALWAYS_SOFTWARE=1
unset DISPLAY
rm -rf "$XDG_RUNTIME_DIR"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
printf 'output HEADLESS-1 mode 1600x1000\nfont pixel_size 16\nfor_window [app_id=".*"] fullscreen enable\n' > "$d/sway.conf"
sway -c "$d/sway.conf" >"$d/sway.log" 2>&1 &
spid=$!
for _ in $(seq 20); do sleep 1; [ -S "$XDG_RUNTIME_DIR/wayland-1" ] && break; done
export WAYLAND_DISPLAY=wayland-1
export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.* 2>/dev/null | head -1)
cmd=(/harness/pane.sh "$tag" "$mode" none)
foot -e "${cmd[@]}" >"$d/term.log" 2>&1 &
sleep 14
snap() { grim "$d/$1.png"; }
snap live
wtype -k Prior; sleep 1
snap a; sleep 0.4; snap b; sleep 0.4; snap c; sleep 0.7; snap d
wtype -k End; sleep 1.5; snap bottom
wtype -k q; sleep 1
kill "$spid" 2>/dev/null
echo "$tag: sixel=$(grep -a -o -P '\x1bP[0-9;]*q' "$d/bytes.log" 2>/dev/null | wc -l) kitty=$(grep -a -o -P '\x1b_G' "$d/bytes.log" 2>/dev/null | wc -l)"
