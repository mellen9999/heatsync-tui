//! the pin of core/tests/settings-sync.vectors.json, the site's catalog of what rides the account
//! (vendored byte for byte by scripts/sync-emote-vectors.sh). the terminal checks every account key it
//! reads against it in tui/src/acctsync_tests.rs; this file holds the vendored bytes to their pin.

mod common;
use common::sha256;

const FILE: &str = include_str!("settings-sync.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("settings-sync.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}
