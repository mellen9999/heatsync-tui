#!/bin/sh
# the homebrew tap (mellen9999/homebrew-heatsync) and the scoop bucket (mellen9999/scoop-heatsync), both
# brought to one github release.
#   sh packaging/taps.sh [X.Y.Z]       write the formula and the manifest for that release (default: the version in
#                                      tui/Cargo.toml) in fresh clones of both and show the diffs. publishes nothing
#   sh packaging/taps.sh push [X.Y.Z]  the same, then commit and push each one that changed. the only step that
#                                      leaves this machine
# every file is downloaded and checked against the release's own SHA256SUMS before a hash is written.
# apple silicon gets the release's binary (no rust, no compile); intel macs and linux build the tagged source.
# each tap's own CI installs what was pushed, so a bad bump shows red there.
# after the github release is out:  sh packaging/taps.sh, read the diffs, then sh packaging/taps.sh push
set -eu
cd "$(git rev-parse --show-toplevel)"
repo=mellen9999/heatsync-tui
brew_repo=mellen9999/homebrew-heatsync
scoop_repo=mellen9999/scoop-heatsync

fail() {
  echo "$1" >&2
  exit 1
}

push=
if [ "${1:-}" = push ]; then
  push=1
  shift
fi
[ "$#" -le 1 ] || fail "usage: sh packaging/taps.sh [push] [X.Y.Z]"
ver=${1:-$(sed -n 's/^version = "\(.*\)"$/\1/p' tui/Cargo.toml | head -n1)}
case "$ver" in "" | v* | *[!0-9.]* | *..* | .* | *.) fail "that isn't a version (X.Y.Z, no v): $ver" ;; esac
tag=v$ver
base="https://github.com/$repo/releases/download/$tag"
src="https://github.com/$repo/archive/refs/tags/$tag.tar.gz"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || fail "can't fetch $tag's SHA256SUMS: is the $tag release out on github?"

# the sha256 of a release file, after checking the download against SHA256SUMS
checked() {
  want=$(awk -v f="$1" '$2 == f { print $1 }' "$tmp/SHA256SUMS")
  [ -n "$want" ] || fail "$tag has no $1"
  curl -fsSL "$base/$1" -o "$tmp/$1" || fail "can't download $1 from $tag"
  got=$(sha256sum "$tmp/$1" | cut -d' ' -f1)
  [ "$got" = "$want" ] || fail "$1 doesn't match $tag's SHA256SUMS: not touching anything"
  echo "$got"
}
mac=$(checked heatsync-tui-aarch64-macos)
win=$(checked heatsync-tui-x86_64-windows.exe)
curl -fsSL "$src" -o "$tmp/src.tar.gz" || fail "can't download $tag's source"
srcsum=$(sha256sum "$tmp/src.tar.gz" | cut -d' ' -f1)

gh repo clone "$brew_repo" "$tmp/brew" -- --depth 1 -q || fail "can't clone $brew_repo"
gh repo clone "$scoop_repo" "$tmp/scoop" -- --depth 1 -q || fail "can't clone $scoop_repo"

cat > "$tmp/brew/Formula/heatsync-tui.rb" <<EOF
# written by packaging/taps.sh in heatsync-tui: change it there, not here
class HeatsyncTui < Formula
  desc "Live multichat in the terminal: twitch, kick and youtube, real emotes, vim keys"
  homepage "https://heatsync.org"
  version "$ver"
  license "MIT"
  head "https://github.com/$repo.git", branch: "main"

  # apple silicon: the release's own binary, no rust and no compile. everywhere else: the tagged source
  on_macos do
    on_arm do
      url "$base/heatsync-tui-aarch64-macos"
      sha256 "$mac"
    end
    on_intel do
      url "$src"
      sha256 "$srcsum"
      depends_on "rust" => :build
    end
  end
  on_linux do
    url "$src"
    sha256 "$srcsum"
    depends_on "rust" => :build
  end

  head do
    depends_on "rust" => :build
  end

  def install
    if build.stable? && OS.mac? && Hardware::CPU.arm?
      bin.install "heatsync-tui-aarch64-macos" => "heatsync-tui"
      chmod 0755, bin/"heatsync-tui"
    else
      system "cargo", "install", *std_cargo_args(path: "tui")
    end
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/heatsync-tui --version")
  end
end
EOF

m="$tmp/scoop/bucket/heatsync-tui.json"
jq --indent 4 --arg v "$ver" --arg u "$base/heatsync-tui-x86_64-windows.exe#/heatsync-tui.exe" --arg h "$win" \
  '.version = $v | .architecture."64bit".url = $u | .architecture."64bit".hash = $h' "$m" > "$tmp/scoop.json" \
  || fail "can't read $scoop_repo's bucket/heatsync-tui.json"
mv "$tmp/scoop.json" "$m"

changed=0
for t in brew scoop; do
  if [ -z "$(git -C "$tmp/$t" status --porcelain)" ]; then
    echo "$t: already at $ver"
    continue
  fi
  changed=1
  git -C "$tmp/$t" --no-pager diff
  if [ -n "$push" ]; then
    git -C "$tmp/$t" commit -qam "heatsync-tui $ver"
    git -C "$tmp/$t" push -q || fail "can't push the $t bump"
    echo "$t: pushed heatsync-tui $ver"
  fi
done
if [ -n "$push" ]; then
  echo "done: brew and scoop serve $ver. each one's CI installs it: gh run list -R $brew_repo; gh run list -R $scoop_repo"
elif [ "$changed" = 1 ]; then
  echo "done: nothing published. read the diffs above, then: sh packaging/taps.sh push $ver"
fi
