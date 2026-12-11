//! runs core/tests/emote-ticket.vectors.json against heatsync_core::dupe: the invisible number a signed-out
//! sender's line ends in (a space and three variation selectors, before the bypass char, inside a /me wrapper).
//!
//! the file is the site's contract, vendored byte for byte (scripts/sync-emote-ticket-vectors.sh). every `strip`
//! case runs: what every client does to every line it reads. every `put` case runs too: what the terminal does to
//! a line it sends with no heatsync login (`with_ticket`), and the strip takes it back apart.
//! a field this runner does not know is a failure, never a skip.

use heatsync_core::dupe::{
    encode_ticket, parse_ticket_id, strip, strip_marks, strip_wire, with_ticket, TICKET_SPACE,
};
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
fn every_put_case_is_what_with_ticket_makes_and_the_strip_takes_back_apart() {
    let v = file();
    let cases = v["put"].as_array().expect("put is a list");
    assert!(cases.len() >= 6, "the file shrank");
    for c in cases {
        for k in c.as_object().unwrap().keys() {
            assert!(
                ["name", "wire", "ticket", "want"].contains(&k.as_str()),
                "a field this runner does not know: {k}"
            );
        }
        let name = c["name"].as_str().unwrap();
        let wire = c["wire"].as_str().unwrap();
        let n = u32::try_from(c["ticket"].as_u64().unwrap()).unwrap();
        let want = c["want"].as_str().unwrap();
        assert_eq!(with_ticket(wire, n), want, "{name}: put");
        let (_, ticket) = strip_wire(want);
        assert_eq!(ticket, Some(n), "{name}: strip");
        // and the line a person typed comes back out of it
        let sent = with_ticket(wire, n);
        let (text, _) = strip_wire(&sent);
        assert_eq!(text, strip_wire(wire).0, "{name}: round trip");
    }
}

#[test]
fn the_space_is_the_files_and_a_number_past_it_is_no_ticket() {
    assert_eq!(u64::from(TICKET_SPACE), file()["space"].as_u64().unwrap());
    assert_eq!(encode_ticket(TICKET_SPACE), None);
    assert!(encode_ticket(TICKET_SPACE - 1).is_some());
    assert_eq!(with_ticket("hi", TICKET_SPACE), "hi");
}

#[test]
fn a_ticket_id_is_base_36_lower_case_one_to_five_digits_inside_the_space() {
    assert_eq!(parse_ticket_id("0"), Some(0));
    assert_eq!(parse_ticket_id("9ix"), Some(12345));
    assert_eq!(parse_ticket_id("zzzzz"), None, "past the space");
    for bad in ["", "ABC", "a-b", "abcdef", " a", "é"] {
        assert_eq!(parse_ticket_id(bad), None, "{bad:?}");
    }
}
