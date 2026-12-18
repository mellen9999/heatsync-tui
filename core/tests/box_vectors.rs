//! the pin of core/tests/box.vectors.json, the site's message-box contract (vendored byte for byte by
//! scripts/sync-emote-vectors.sh). the terminal runs it against its own box in tui/src/boxvec_tests.rs; this
//! file holds what only the vendored bytes can say: they are the ones pinned, and they end the file's ledger.

mod common;
use common::sha256;

const FILE: &str = include_str!("box.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("box.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}
