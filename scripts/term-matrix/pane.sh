#!/usr/bin/env bash
# what runs inside the terminal: diag, then the app in a recorder so the bytes it writes can be counted
# usage: pane.sh <tag> <pics|names|force> <none|on|off>
set -u
tag=$1 mode=$2 tm=$3
d=/work/$tag
inner="heatsync-tui diag > $d/diag.txt 2>&1; script -qefc 'heatsync-tui --mock' $d/bytes.log"
if [ "$mode" = names ]; then
  # same terminal, same scene, but the terminal's own name is hidden so the app sees an unknown one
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
exec tmux -f /dev/null new-session "tmux set -g allow-passthrough $tm; (sleep 6; tmux show -pv allow-passthrough > $d/pane-passthrough.txt; tmux display -p \"#{client_termname}|#{client_termtype}|#{client_termfeatures}\" > $d/tmux-client.txt) & $inner; tmux kill-server"
