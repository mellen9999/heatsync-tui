#!/usr/bin/env bash
# refresh the vendored shared vectors from the site checkout, byte for byte, and pin each file's
# sha256 beside it. the emote ones (the law, the picker tile marks, the big emote-only lines, the emote
# notices, the modifier words) and the chat rules every app runs (where a line goes, what a name
# mention is, what a rule hides or lights, how long a line may be, which kick leg a tab keeps, the extra channels a tab holds, what a refused kick line means, the message box).
# your emotes list (clean, union, the code) is one of them, and so is what the device keeps beside it (undo, removed, sets).
# the files only ever change on the site side; never edit the copies here.
#   scripts/sync-emote-vectors.sh [path-to-site-checkout]
set -euo pipefail
site="${1:-$HOME/projects/heatsync}"
root="$(cd "$(dirname "$0")/.." && pwd)"
for name in emote-law emote-list emote-history emote-mark emote-only emote-notice emote-mods send-targets mention-match filter-rules send-limits kick-leg tab-legs menu-actions kick-refusal box settings-sync; do
  src="$site/shared/$name.vectors.json"
  dst="$root/core/tests/$name.vectors.json"
  [ -f "$src" ] || { echo "not found: $src" >&2; exit 1; }
  cp "$src" "$dst"
  sha256sum "$dst" | cut -d' ' -f1 > "${dst%.json}.sha256"
  echo "$name $(cat "${dst%.json}.sha256")"
done
echo "now run: cargo test -p heatsync-core"
