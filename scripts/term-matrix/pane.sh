#!/usr/bin/env bash
# what runs inside the terminal: diag, then the app in a recorder so the bytes it writes can be counted
# usage: pane.sh <tag> <pics|names|bare|zebra|lowcolour|light|force|own> <none|on|off|scr|term>   (scr = passthrough on, tmux's TERM the old screen-256color; term = a SIGTERM ends the app mid-run)
set -u
tag=$1 mode=$2 tm=$3
d=/work/$tag
inner="script -qec heatsync-tui\\ diag $d/diag.txt; script -qefc 'heatsync-tui --mock' $d/bytes.log"
if [ "$mode" = names ]; then
  # same terminal, same scene, pictures switched off in the config file: the baseline every other row is read against
  mkdir -p "$d/cfg/heatsync" && echo emotes=names > "$d/cfg/heatsync/config"
  inner="env XDG_CONFIG_HOME=$d/cfg sh -c \"$inner\""
fi
if [ "$mode" = zebra ]; then
  # pictures on, every other message on a gray stripe: what shows behind a picture on a stripe
  mkdir -p "$d/cfg/heatsync" && echo zebra=on > "$d/cfg/heatsync/config"
  inner="env XDG_CONFIG_HOME=$d/cfg sh -c \"$inner\""
fi
if [ "$mode" = lowcolour ]; then
  # zebra on, but the terminal's 24-bit colour hidden (an ssh hop that drops COLORTERM): every colour the app
  # writes must be a 256-colour index, the picture's background too
  mkdir -p "$d/cfg/heatsync" && echo zebra=on > "$d/cfg/heatsync/config"
  inner="env -u COLORTERM XDG_CONFIG_HOME=$d/cfg sh -c \"$inner\""
fi
if [ "$mode" = bare ]; then
  # same terminal, but its own name is hidden and TERM says plain xterm: only what it answers when asked can show it draws pictures
  inner="env -u KITTY_WINDOW_ID -u TERM_PROGRAM -u WEZTERM_EXECUTABLE -u VTE_VERSION -u GHOSTTY_RESOURCES_DIR -u ITERM_SESSION_ID TERM=xterm-256color sh -c \"$inner\""
fi
if [ "$mode" = force ]; then
  # the terminal's real name kept hidden, a sixel one claimed instead (foot): does the terminal draw what the app then sends
  inner="env -u KITTY_WINDOW_ID -u TERM_PROGRAM -u WEZTERM_EXECUTABLE -u VTE_VERSION -u GHOSTTY_RESOURCES_DIR -u ITERM_SESSION_ID TERM=foot sh -c \"$inner\""
fi
if [ "$tm" = none ]; then
  exec sh -c "$inner"
fi
# the app turns passthrough on for its own pane whatever the config says: note what the pane holds a few
# seconds in, and what the terminal around tmux answered
conf=$d/tmux.conf pass=$tm
if [ "$tm" = term ]; then
  pass=on
  # the app is told to end from outside, as a kill or a closed pane would: the pane must still get its option back
  (sleep 9; pkill -TERM -x heatsync-tui) &
fi
: > "$conf"
if [ "$tm" = scr ]; then
  pass=on
  echo 'set -g default-terminal screen-256color' > "$conf"
fi
exec tmux -f "$conf" new-session "tmux set -g allow-passthrough $pass; (sleep 6; tmux show -pv allow-passthrough > $d/pane-passthrough.txt; tmux display -p \"#{client_termname}|#{client_termtype}|#{client_termfeatures}\" > $d/tmux-client.txt) & $inner; tmux show -pv allow-passthrough > $d/pane-after.txt; tmux kill-server"
