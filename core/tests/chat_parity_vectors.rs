//! the pin of core/tests/chat-parity.vectors.json, the one recorded chat stream and the rows every app must
//! draw from it (authored in the extension repo, vendored byte for byte by scripts/sync-chat-parity.sh). the
//! terminal runs it in tui/src/chatparity_tests.rs; this file holds what only the vendored bytes can say.

mod common;
use common::sha256;

const FILE: &str = include_str!("chat-parity.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("chat-parity.vectors.sha256").trim(),
        "the vendored stream was edited: refresh it with scripts/sync-chat-parity.sh"
    );
}
