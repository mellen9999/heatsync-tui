#!/bin/sh
# the tests again, each time told they run in a different terminal. a test answers for a plain terminal and must
# not read the one it is run from: whoever builds or packages this runs `cargo test` in a terminal of their own.
# 0.20.7 shipped ten that read it: red on the linux console, in kitty, in wezterm and in iterm2, green everywhere
# they had ever been run, and the arch package (which ran the tests on install until 0.20.7-2) would not build there.
#   sh scripts/test-any-terminal.sh [cargo test arguments…]   default: --workspace --all-features
# one line per terminal, then the failing tests of each red one and what each said when it failed. leaves 1 when any is red. ci runs it on linux.
set -u
cd "$(dirname "$0")/.."
[ "$#" -gt 0 ] || set -- --workspace --all-features

cargo test "$@" --no-run >/dev/null 2>&1 || { cargo test "$@" --no-run; exit 1; }

red=0
while IFS='|' read -r name vars; do
  [ -n "$name" ] || continue
  # shellcheck disable=SC2086  # the assignments are words on purpose
  if out=$(env $vars cargo test "$@" --color never 2>&1); then
    printf 'ok    %s\n' "$name"
  else
    red=$((red + 1))
    printf 'RED   %s   (%s)\n' "$name" "$vars"
    printf '%s\n' "$out" | grep -E '^test .* \.\.\. FAILED|^error' | sort -u | sed 's/^/        /'
    # and why: each failed test's own output (its panic message), as cargo prints it before `failures:`.
    # a flake that goes green on the rerun leaves nothing else to read.
    printf '%s\n' "$out" | awk '/^---- .* stdout ----$/ { show = 1; n = 0 } /^failures:$/ { show = 0 } show && n++ < 40 { print "          " $0 }'
  fi
done <<'EOF'
the linux console|TERM=linux
kitty|TERM=xterm-kitty KITTY_WINDOW_ID=1
wezterm|TERM=wezterm TERM_PROGRAM=WezTerm WEZTERM_EXECUTABLE=/usr/bin/wezterm
iterm2|TERM=xterm-256color TERM_PROGRAM=iTerm.app ITERM_SESSION_ID=w0t0p0
foot|TERM=foot COLORTERM=truecolor
tmux|TERM=tmux-256color TMUX=/tmp/tmux-0/default,1,0 TMUX_PANE=%0
a gnome terminal|TERM=xterm-256color VTE_VERSION=7600
a dumb terminal|TERM=dumb
a local server in the shell|TERM=xterm-256color HEATSYNC_URL=http://127.0.0.1:9
EOF

[ "$red" -eq 0 ] || { echo "red in $red terminal(s): a test reads the terminal it is run from" >&2; exit 1; }
echo "done: the tests pass whatever terminal they are run from"
