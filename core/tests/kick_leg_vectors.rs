//! runs core/tests/kick-leg.vectors.json: which kick leg of a tab nobody typed stays. the file is the
//! site's contract (vendored byte for byte, see scripts/sync-emote-vectors.sh).

use heatsync_core::kickleg::{keep, Entry};
use serde_json::Value;

mod common;
use common::sha256;

const FILE: &str = include_str!("kick-leg.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("kick-leg.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn every_leg_is_judged_as_the_site_judges_it() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 10, "only {} cases", cases.len());
    for c in cases {
        let c = c.as_object().expect("a case is an object");
        let name = c["name"].as_str().expect("name");
        assert!(
            c.keys()
                .all(|k| ["name", "entry", "streamer", "adopt", "want"].contains(&k.as_str())),
            "{name}: a field this runner does not know"
        );
        let entry = c["entry"].as_object().expect("entry");
        assert!(
            entry
                .keys()
                .all(|k| ["twitch", "kick", "kickExplicit"].contains(&k.as_str())),
            "{name}: an entry field this runner does not know"
        );
        let text = |k: &str| entry.get(k).and_then(Value::as_str).unwrap_or("");
        let e = Entry {
            twitch: text("twitch"),
            kick: text("kick"),
            explicit: entry.get("kickExplicit").and_then(Value::as_bool) == Some(true),
        };
        let got = keep(
            &e,
            c.get("streamer").and_then(Value::as_bool),
            c.get("adopt").and_then(Value::as_bool) == Some(true),
        );
        let want = match c["want"].as_str().expect("want") {
            "keep" => true,
            "drop" => false,
            w => panic!("{name}: a verdict this runner does not know: {w}"),
        };
        assert_eq!(got, want, "{name}");
    }
}
