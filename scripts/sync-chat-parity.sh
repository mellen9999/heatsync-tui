#!/usr/bin/env bash
# refresh the vendored chat-parity stream (one recorded chat, and the rows every app draws from it) from the
# extension checkout, byte for byte. the file is authored there (WRITE=1 scripts/render-chat-parity.ts); never edit the copy here.
#   scripts/sync-chat-parity.sh [path-to-extension-checkout]
set -euo pipefail
ext="${1:-$HOME/projects/heatsync-extension}"
root="$(cd "$(dirname "$0")/.." && pwd)"
src="$ext/tests/fixtures/chat-parity.json"
dst="$root/core/tests/chat-parity.vectors.json"
[ -f "$src" ] || { echo "not found: $src" >&2; exit 1; }
cp "$src" "$dst"
sha256sum "$dst" | cut -d' ' -f1 > "${dst%.json}.sha256"
echo "chat-parity $(cat "${dst%.json}.sha256")"
echo "now run: cargo test -p heatsync-core --test chat_parity_vectors && cargo test -p heatsync-tui chatparity"
