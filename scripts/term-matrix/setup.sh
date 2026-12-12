#!/usr/bin/env bash
# runs inside the container, as root: the terminals, a virtual x server and a plain user to run them as.
# mlterm and st are not in the official repos: they come from the aur at the commits that were read,
# built by the plain user (never root) and installed from the finished package.
set -euo pipefail

pacman -Syu --noconfirm
pacman -S --noconfirm --needed xorg-server-xvfb imagemagick xdotool tmux mesa ttf-dejavu util-linux dbus \
  kitty ghostty wezterm contour xterm gnome-terminal alacritty foot sway grim wtype \
  git base-devel m17n-lib libutempter gtk3 intltool librsvg ncurses libxft
# sway ships with a file capability a container does not grant, and then will not start
setcap -r /usr/bin/sway 2>/dev/null || true
id tm >/dev/null 2>&1 || useradd -m -u 1000 tm
install -d -o tm -m 700 /run/user/1000
dbus-uuidgen --ensure

# name, aur commit that was read
aur() {
  local pkg=$1 rev=$2
  pacman -Q "$pkg" >/dev/null 2>&1 && return 0
  su tm -c "rm -rf ~/aur/$pkg && mkdir -p ~/aur && git clone -q https://aur.archlinux.org/$pkg.git ~/aur/$pkg && git -C ~/aur/$pkg checkout -q $rev"
  # gtk2 left the official repos and mlterm draws without it: build against gtk3 only
  [ "$pkg" != mlterm ] || su tm -c "sed -i \"s/depends=('gtk2' 'gtk3'/depends=('gtk3'/; s/--with-gtk=2.0,3.0/--with-gtk=3.0/\" ~/aur/mlterm/PKGBUILD"
  su tm -c "cd ~/aur/$pkg && makepkg -f --noconfirm"
  pacman -U --noconfirm /home/tm/aur/"$pkg"/"$pkg"-[0-9]*.pkg.tar.zst
}
aur st 1b08b3ccb5601cc4c1c41114a45d6cc3c8f763ce
aur mlterm c0d12cbeafd57fbcff8dac01744f84e204bdb09e
