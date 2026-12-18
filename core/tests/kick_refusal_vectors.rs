//! runs core/tests/kick-refusal.vectors.json: what a refused kick line means, from kick's own words. the
//! file is the site's contract (vendored byte for byte, see scripts/sync-emote-vectors.sh); every case is
//! `raw` (the body as kick sends it), `status`, and `reason` (banned | followers_only | subs_only |
//! slow_mode | null). a status of 401, 429 or 5xx answers by its status, so the reason is read from the
//! body alone and the status through `of`.

use heatsync_core::kickwhy::{from_body, of, Why};
use serde_json::Value;

mod common;
use common::sha256;

const FILE: &str = include_str!("kick-refusal.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("kick-refusal.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn every_refusal_is_read_as_the_site_reads_it() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 70, "only {} cases", cases.len());
    for c in cases {
        let c = c.as_object().expect("a case is an object");
        assert!(
            c.keys()
                .all(|k| ["raw", "status", "reason", "note"].contains(&k.as_str())),
            "a field this runner does not know: {c:?}"
        );
        let raw = c["raw"].as_str().expect("raw");
        let status = u16::try_from(c["status"].as_u64().expect("status")).unwrap();
        let want = match c["reason"].as_str() {
            Some("banned") => Some(Why::Banned),
            Some("followers_only") => Some(Why::Followers),
            Some("subs_only") => Some(Why::Subs),
            Some("slow_mode") => Some(Why::Slow),
            None => None,
            Some(other) => panic!("a reason this runner does not know: {other}"),
        };
        let got = from_body(raw);
        match want {
            Some(w) => assert_eq!(got, Some(w), "{raw}"),
            // no room rule: never banned, followers, subs or slow (links off is this app's own reading)
            None => assert!(
                matches!(got, None | Some(Why::Links)),
                "{raw} read as {got:?}"
            ),
        }
        // the status answers first for too fast and down, whatever the body says
        match status {
            429 => assert_eq!(of(status, raw), Some(Why::Rate), "{raw}"),
            500..=599 => assert_eq!(of(status, raw), Some(Why::Down), "{raw}"),
            _ => {}
        }
    }
}
