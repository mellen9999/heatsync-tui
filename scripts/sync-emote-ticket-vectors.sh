#!/usr/bin/env bash
# refresh the vendored emote-ticket vectors (the invisible number a signed-out sender's line ends in) from the site
# checkout, byte for byte. the file only ever changes on the site side; never edit the copy here.
#   scripts/sync-emote-ticket-vectors.sh [path-to-site-checkout]
set -euo pipefail
site="${1:-$HOME/projects/heatsync}"
root="$(cd "$(dirname "$0")/.." && pwd)"
src="$site/shared/emote-ticket.vectors.json"
dst="$root/core/tests/emote-ticket.vectors.json"
[ -f "$src" ] || { echo "not found: $src" >&2; exit 1; }
cp "$src" "$dst"
sha256sum "$dst" | cut -d' ' -f1 > "${dst%.json}.sha256"
echo "emote-ticket $(cat "${dst%.json}.sha256")"
echo "now run: cargo test -p heatsync-core --test emote_ticket_vectors"
