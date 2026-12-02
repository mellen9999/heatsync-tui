#!/usr/bin/env bash
# refresh the vendored send-fold vectors (one send is one row) from the site checkout, byte for
# byte. the file only ever changes on the site side; never edit the copy here.
#   scripts/sync-send-fold-vectors.sh [path-to-site-checkout]
set -euo pipefail
site="${1:-$HOME/projects/heatsync}"
root="$(cd "$(dirname "$0")/.." && pwd)"
src="$site/shared/send-fold.vectors.json"
dst="$root/core/tests/send-fold.vectors.json"
[ -f "$src" ] || { echo "not found: $src" >&2; exit 1; }
cp "$src" "$dst"
sha256sum "$dst" | cut -d' ' -f1 > "${dst%.json}.sha256"
echo "send-fold $(cat "${dst%.json}.sha256")"
echo "now run: cargo test -p heatsync-core --test send_fold_vectors"
