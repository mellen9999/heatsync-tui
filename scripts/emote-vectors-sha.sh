#!/usr/bin/env bash
# print the sha256 of a vendored emote vectors file (the file itself, not the pinned
# note), one line, no test run. a cross-repo gate compares it to the site's
# `sha256sum shared/<name>.vectors.json`. with no argument: the law's; or name
# the set, `emote-list` for your emotes list (clean, union, the code), `emote-mark` for the picker tile marks, `emote-only` for the big emote-only lines, `emote-notice` for the emote notices, `emote-mods` for the modifier words, `emote-ticket` for the invisible ticket, and the chat rules: `send-targets`, `mention-match`, `filter-rules`, `send-limits`, `kick-leg`, `tab-legs`, `menu-actions`, `kick-refusal`, `box`, `settings-sync`.
#   scripts/emote-vectors-sha.sh [emote-law|emote-list|emote-mark|emote-only|emote-notice|emote-mods|emote-ticket|send-targets|mention-match|filter-rules|send-limits|kick-leg|tab-legs|menu-actions|kick-refusal|box|settings-sync]
set -euo pipefail
name="${1:-emote-law}"
case "$name" in emote-law | emote-list | emote-mark | emote-only | emote-notice | emote-mods | emote-ticket | send-targets | mention-match | filter-rules | send-limits | kick-leg | tab-legs | menu-actions | kick-refusal | box | settings-sync) ;; *) echo "unknown vectors: $name" >&2; exit 1 ;; esac
f="$(cd "$(dirname "$0")/.." && pwd)/core/tests/$name.vectors.json"
[ -f "$f" ] || { echo "not found: $f" >&2; exit 1; }
sha256sum "$f" | cut -d' ' -f1
