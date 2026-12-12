#!/usr/bin/env bash
# runs inside the container, as the plain user: every terminal given, in every mode, one at a time
# usage: matrix.sh <terminal>…    (the tmux runs are only for the terminals the app knows to draw for inside tmux)
set -u
here=$(dirname "$(readlink -f "$0")")
for t in "$@"; do
  modes=("pics none" "names none" "bare none")
  case " kitty ghostty wezterm contour mlterm foot " in *" $t "*) modes+=("pics on" "pics off" "pics scr") ;; esac
  # the same terminal told it is a sixel one, for those that name nothing the app knows
  case " xterm contour mlterm st gnome-terminal " in *" $t "*) modes+=("force none") ;; esac
  [ "$t" = mlterm ] && modes+=("own none" "own on")
  [ "$t" = kitty ] && modes+=("pics term")
  # a stripe behind a picture: the sixel terminals, where the picture has to let it show
  case " xterm mlterm foot contour " in *" $t "*) modes+=("zebra none") ;; esac
  # no 24-bit colour: the picture's background is a 256-colour index too (foot sets COLORTERM itself, the harness hides it)
  case " xterm foot " in *" $t "*) modes+=("lowcolour none") ;; esac
  # a light theme (white bg, black text): how a picture's edge looks off a dark background
  case " xterm foot " in *" $t "*) modes+=("light none") ;; esac
  for m in "${modes[@]}"; do
    set -- $m
    "$here/shot.sh" "$t" "$1" "$2" || echo "matrix: $t $m failed" >&2
  done
done
