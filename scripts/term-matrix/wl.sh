#!/usr/bin/env bash
# sourced by shot.sh for foot: a headless sway (software rendering, no screen of yours) with its own runtime folder.
# sway ships with a capability a container may not grant: `setcap -r /usr/bin/sway` as root there fixes "operation not permitted".
wl_up() {
  export XDG_RUNTIME_DIR=/tmp/xdg-tm WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 LIBGL_ALWAYS_SOFTWARE=1
  unset DISPLAY
  rm -rf "$XDG_RUNTIME_DIR"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
  printf 'output HEADLESS-1 mode 1600x1000\nfont pixel_size 16\nfor_window [app_id=".*"] fullscreen enable\n' > "$d/sway.conf"
  sway -c "$d/sway.conf" >"$d/sway.log" 2>&1 &
  WL_PID=$!
  for _ in $(seq 20); do sleep 1; [ -S "$XDG_RUNTIME_DIR/wayland-1" ] && break; done
  export WAYLAND_DISPLAY=wayland-1
}
wl_down() { kill "$WL_PID" 2>/dev/null; sleep 1; }
