#!/bin/sh
# the app crate as published has to pass its own tests. a packager builds from the crates.io tarball and may run
# `cargo test` inside it (the arch package did until 0.20.7-2), where nothing outside the crate exists: a test that
# reads a file beside the crate passes in this repo and fails there. 0.20.5 shipped one and no arch install went through.
#   sh scripts/packaged-test.sh   packs both crates as cargo publish would, unpacks them side by side, points the app
#                                 crate at the unpacked core (its version is not on crates.io before a release) and
#                                 runs the app crate's tests there. publishes nothing. run it before cargo publish
set -eu
root=$(git rev-parse --show-toplevel)
cd "$root"
ver=$(sed -n 's/^version = "\(.*\)"$/\1/p' tui/Cargo.toml | head -n1)
[ -n "$ver" ] || { echo "no version in tui/Cargo.toml" >&2; exit 1; }
# one build folder of its own, kept between runs (or every run compiles the world), wherever cargo is told to build
out="$root/target/packaged"
# --allow-dirty: this runs before the release commit too. --no-verify: the tests below build it anyway
cargo package --workspace --no-verify --allow-dirty --quiet --target-dir "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for crate in heatsync-core heatsync-tui; do
  tar -xzf "$out/package/$crate-$ver.crate" -C "$tmp"
done
cd "$tmp/heatsync-tui-$ver"
printf '\n[patch.crates-io]\nheatsync-core = { path = "../heatsync-core-%s" }\n' "$ver" >>Cargo.toml
CARGO_TARGET_DIR="$out" cargo test --all-features
echo "done: heatsync-tui $ver passes its tests as published"
