#!/bin/sh
# sign a github release's SHA256SUMS with the release key, and add the signature to the release as
# SHA256SUMS.sig. `heatsync-tui update` installs nothing from a release without it: the list of sums says a
# file is the one the release holds, the signature says the release is ours.
#   sh packaging/sign.sh [vX.Y.Z]     default: the version in tui/Cargo.toml. safe to run again
#   sh packaging/sign.sh vX.Y.Z dry   sign and check, upload nothing
# run it once the release workflow has published the release (it writes SHA256SUMS).
# the key (ed25519) lives at ~/.config/heatsync-chat-release/sign.pem and never in a repo; it is the one
# the desktop app's releases are signed with, and its public half is in tui/src/update.rs (KEYS).
# what is signed (tui/src/update.rs signed_message): "heatsync-tui update v1", the version, and the sha256
# of SHA256SUMS in hex, a line each.
set -eu
cd "$(git rev-parse --show-toplevel)"
repo=mellen9999/heatsync-tui
key="$HOME/.config/heatsync-chat-release/sign.pem"
fail() { echo "sign: $*" >&2; exit 1; }
for tool in gh openssl sha256sum od cargo; do command -v "$tool" >/dev/null || fail "$tool is not installed"; done
[ -f "$key" ] || fail "no release key at $key"

tag=${1:-v$(sed -n 's/^version = "\(.*\)"/\1/p' tui/Cargo.toml | head -1)}
ver=${tag#v}
case "$tag" in v[0-9]*) ;; *) fail "that isn't a release tag: $tag" ;; esac
case "$ver" in *[!0-9.]* | *..* | *.) fail "that isn't a release tag: $tag" ;; esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
gh release download "$tag" --repo "$repo" --pattern SHA256SUMS --dir "$tmp" 2>/dev/null ||
  fail "release $tag has no SHA256SUMS yet: has the release workflow finished?"
[ -s "$tmp/SHA256SUMS" ] || fail "release $tag's SHA256SUMS is empty"

# the key on this machine has to be one the program trusts, or the signature would be refused by every copy
openssl pkey -in "$key" -pubout -out "$tmp/pub.pem"
pub=$(openssl pkey -pubin -in "$tmp/pub.pem" -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n')
[ "${#pub}" -eq 64 ] || fail "could not read the public half of the key"
trusted=$(tr -d ' \n' < tui/src/update.rs | sed 's/0x//g; s/,//g')
case "$trusted" in *"$pub"*) ;; *) fail "the key at $key is not one of the KEYS in tui/src/update.rs" ;; esac

printf 'heatsync-tui update v1\n%s\n%s\n' "$ver" "$(sha256sum "$tmp/SHA256SUMS" | cut -d' ' -f1)" > "$tmp/msg"
openssl pkeyutl -sign -rawin -inkey "$key" -in "$tmp/msg" -out "$tmp/SHA256SUMS.sig"
openssl pkeyutl -verify -rawin -pubin -inkey "$tmp/pub.pem" -in "$tmp/msg" -sigfile "$tmp/SHA256SUMS.sig" >/dev/null ||
  fail "the signature just made does not verify"
[ "$(wc -c < "$tmp/SHA256SUMS.sig" | tr -d ' ')" -eq 64 ] || fail "the signature is not 64 bytes"
# openssl made it; the program's own reader, with the keys it ships, has to take it too (tui/src/update_tests.rs)
printf '%s' "$ver" > "$tmp/VERSION"
HS_SIGNED="$tmp" cargo test -p heatsync-tui a_signature_made_by_the_release_script -- --ignored 2>&1 | grep -q '^test result: ok\. 1 passed' ||
  fail "the program's own check refuses the signature: nothing uploaded"
[ "${2:-}" != dry ] || { echo "dry: $tag's signature is good, nothing uploaded"; exit 0; }

gh release upload "$tag" "$tmp/SHA256SUMS.sig" --repo "$repo" --clobber >/dev/null || fail "could not add the signature to $tag"
# read it back: what the release serves now is what was signed
mkdir "$tmp/back"
gh release download "$tag" --repo "$repo" --pattern 'SHA256SUMS*' --dir "$tmp/back" >/dev/null
cmp -s "$tmp/SHA256SUMS" "$tmp/back/SHA256SUMS" || fail "SHA256SUMS changed while it was being signed: run this again"
cmp -s "$tmp/SHA256SUMS.sig" "$tmp/back/SHA256SUMS.sig" || fail "the release does not serve the signature that was uploaded"
echo "done: $tag is signed. heatsync-tui update will take it"
