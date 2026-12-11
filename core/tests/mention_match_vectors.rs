//! runs core/tests/mention-match.vectors.json: does this line mention this name or word. the file is the
//! site's contract (vendored byte for byte, see scripts/sync-emote-vectors.sh); every case runs against the
//! matcher the ping gate uses.

use heatsync_core::mention::whole_word;
use serde_json::Value;

mod common;
use common::sha256;

const FILE: &str = include_str!("mention-match.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("mention-match.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn every_line_is_judged_as_the_site_judges_it() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    let f = f.as_object().expect("an object");
    assert!(
        f.keys()
            .all(|k| ["version", "about", "cases"].contains(&k.as_str())),
        "a field this runner does not know"
    );
    assert_eq!(f["version"], 1, "a version this runner does not know");
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 50, "only {} cases", cases.len());
    let mut misses = Vec::new();
    for c in cases {
        let c = c.as_object().expect("a case is an object");
        assert!(
            c.keys()
                .all(|k| ["text", "needle", "expected", "note"].contains(&k.as_str())),
            "a case field this runner does not know: {c:?}"
        );
        let (text, needle) = (c["text"].as_str().unwrap(), c["needle"].as_str().unwrap());
        let want = c["expected"].as_bool().expect("expected is a bool");
        if whole_word(text, needle) != want {
            misses.push(format!("{} ({text:?} / {needle:?})", c["note"]));
        }
    }
    assert!(
        misses.is_empty(),
        "{} cases differ from the site:\n{}",
        misses.len(),
        misses.join("\n")
    );
}
