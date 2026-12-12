#!/usr/bin/env bash
# starts one terminal on the virtual display, about 150x44 cells, running the command given
# usage: launch.sh <terminal> cmd args…
set -eu
t=$1; shift
# foot is wayland: shot.sh has the compositor up and WAYLAND_DISPLAY set
if [ "$t" = foot ]; then
  # light mode: a white terminal with black text, to see how a picture's edge sits on a light theme
  [ "${MODE:-}" = light ] && exec foot -o colors-dark.background=ffffff -o colors-dark.foreground=000000 -e "$@"
  exec foot -e "$@"
fi
export DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 XDG_RUNTIME_DIR=/run/user/1000
unset WAYLAND_DISPLAY
case $t in
  kitty) exec kitty -o confirm_os_window_close=0 -o remember_window_size=no \
           -o initial_window_width=150c -o initial_window_height=44c -o font_size=11 "$@" ;;
  ghostty) exec ghostty --gtk-single-instance=false --window-save-state=never --window-width=150 \
           --window-height=44 --font-size=11 --confirm-close-surface=false -e "$@" ;;
  wezterm) exec wezterm --config 'front_end="Software"' --config 'initial_cols=150' \
           --config 'initial_rows=44' --config 'font_size=11' --config 'enable_tab_bar=false' \
           --config 'window_close_confirmation="NeverPrompt"' start --always-new-process -- "$@" ;;
  contour) export QT_QPA_PLATFORM=xcb; exec contour platform xcb early-exit-threshold 0 "$@" ;;
  xterm) bg=black fg=white; [ "${MODE:-}" = light ] && bg=white fg=black
         exec xterm -bg $bg -fg $fg -ti vt340 -xrm 'XTerm*numColorRegisters: 256' -geometry 150x44 -fa DejaVuSansMono -fs 11 -e "$@" ;;
  # mlterm calls itself xterm unless told otherwise; "own" mode tells it
  mlterm) y=xterm; [ "${MODE:-}" = own ] && y=mlterm; exec mlterm -y "$y" -b black -f white -g 100x44 -e "$@" ;;
  st) exec st -g 150x44 -e "$@" ;;
  gnome-terminal) dbus-uuidgen --ensure 2>/dev/null; exec dbus-run-session -- gnome-terminal --wait --geometry=150x44 -- "$@" ;;
  alacritty) exec alacritty -o 'window.dimensions.columns=150' -o 'window.dimensions.lines=44' -e "$@" ;;
  *) echo "launch.sh: no recipe for $t" >&2; exit 2 ;;
esac
