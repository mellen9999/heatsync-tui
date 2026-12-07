//! runs core/tests/emote-ticket.vectors.json against heatsync_core::dupe: the invisible number a signed-out
//! sender's line ends in (a space and three variation selectors, before the bypass char, inside a /me wrapper).
//!
//! the file is the site's contract, vendored byte for byte (scripts/sync-emote-ticket-vectors.sh). every `strip`
//! case runs: what every client does to every line it reads. the terminal never sends a ticket (it does not look
//! the pictures up either), so the file's `put` cases, the sender's half, are the extension's and the site's to run;
//! this runner checks they are all still there and still well formed, so a file that grew a new section is noticed.
//! a field this runner does not know is a failure, never a skip.

use heatsync_core::dupe::{strip, strip_marks, strip_wire};
use serde_json::Value;

mod common;
use common::sha256;

const FILE: &str = include_str!("emote-ticket.vectors.json");

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("emote-ticket.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-ticket-vectors.sh"
    );
}

#[test]
fn the_file_has_only_the_sections_this_runner_knows() {
    for k in file().as_object().unwrap().keys() {
        assert!(
            ["about", "space", "strip", "put"].contains(&k.as_str()),
            "a section this runner does not know: {k}"
        );
    }
    assert_eq!(file()["space"], 13_824_000);
}

#[test]
fn every_strip_case_reads_the_same() {
    let v = file();
    let cases = v["strip"].as_array().expect("strip is a list");
    assert!(cases.len() >= 16, "the file shrank");
    for c in cases {
        for k in c.as_object().unwrap().keys() {
            assert!(
                ["name", "wire", "text", "ticket"].contains(&k.as_str()),
                "a field this runner does not know: {k}"
            );
        }
        let name = c["name"].as_str().unwrap();
        let wire = c["wire"].as_str().unwrap();
        let (text, ticket) = strip_wire(wire);
        assert_eq!(text, c["text"].as_str().unwrap(), "{name}: text");
        assert_eq!(
            ticket.map(u64::from),
            c["ticket"].as_u64(),
            "{name}: ticket"
        );
        // the terminal reads a body with the /me already taken off: the same rule on the bare body
        if !wire.starts_with('\u{1}') {
            assert_eq!(strip(wire), c["text"].as_str().unwrap(), "{name}: strip");
            assert_eq!(strip_marks(wire).1.map(u64::from), c["ticket"].as_u64());
        }
    }
}

#[test]
fn every_put_case_is_a_wire_the_strip_takes_back_apart() {
    let v = file();
    for c in v["put"].as_array().expect("put is a list") {
        let name = c["name"].as_str().unwrap();
        let (_, ticket) = strip_wire(c["want"].as_str().unwrap());
        assert_eq!(ticket.map(u64::from), c["ticket"].as_u64(), "{name}");
    }
}
