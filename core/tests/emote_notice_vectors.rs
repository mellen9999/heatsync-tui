//! runs core/tests/emote-notice.vectors.json against heatsync_core::notice.
//!
//! the file is the site's contract for what every app says when you change your own
//! emotes (add, remove, rename, swap, block, unblock), vendored byte for byte (see
//! scripts/sync-emote-vectors.sh). two halves: `words` (each id's line, in english) and
//! `answers` (which line an http status is told as). a field, an op or an id this runner
//! does not know is a failure, never a skip: a client that silently ignored a new line
//! would pass while saying something else.
//!
//! this client cannot swap an emote for another of the same name (the account route
//! answers a name clash with a 409 and that is all), so it carries no swap line: the three
//! swap ids and the swap rows are named below, and the runner checks they are exactly that.

use heatsync_core::notice::{line, says, Id, Op};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

mod common;
use common::sha256;

const FILE: &str = include_str!("emote-notice.vectors.json");

/// the lines of an op this client does not have. everything else in the file must be carried.
const NO_SWAP_IDS: [&str; 3] = ["swap.ok", "swap.kept", "swap.failed"];
const NO_SWAP_OP: &str = "swap";

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

type Res<T> = Result<T, String>;

fn known(obj: &Map<String, Value>, allowed: &[&str], at: &str) -> Res<()> {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!(
                "{at}: field \"{k}\" is not one this runner understands"
            ));
        }
    }
    Ok(())
}

fn sample(f: &Value) -> (String, u64) {
    let s = f["sample"].as_object().expect("sample");
    known(s, &["name", "slot"], "sample").unwrap();
    (
        s["name"].as_str().expect("sample name").to_string(),
        s["slot"].as_u64().expect("sample slot"),
    )
}

fn expected(template: &str, name: &str, slot: u64) -> String {
    template
        .replace("{name}", name)
        .replace("{slot}", &slot.to_string())
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    // print it, so it can be compared with the site's `sha256sum shared/emote-notice.vectors.json`
    let got = sha256(FILE.as_bytes());
    println!("emote-notice.vectors.json sha256 {got}");
    assert_eq!(
        got,
        include_str!("emote-notice.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn the_file_has_only_fields_this_runner_understands() {
    let f = file();
    known(
        f.as_object().unwrap(),
        &["about", "sample", "words", "answers"],
        "the vector file",
    )
    .unwrap();
    for a in f["answers"].as_array().unwrap() {
        known(a.as_object().unwrap(), &["op", "status", "says"], "answer").unwrap();
    }
}

#[test]
fn every_line_the_file_names_is_said_in_these_words() {
    let f = file();
    let (name, slot) = sample(&f);
    let words = f["words"].as_object().expect("words");
    let mut carried = BTreeSet::new();
    for (id, template) in words {
        if NO_SWAP_IDS.contains(&id.as_str()) {
            continue;
        }
        let i = Id::parse(id).unwrap_or_else(|| panic!("id {id} is not one this runner knows"));
        carried.insert(i);
        assert_eq!(
            line(i, &name, Some(slot)),
            expected(template.as_str().expect("a line is a string"), &name, slot),
            "{id}"
        );
    }
    // every line this client says is in the file: a line the contract dropped is dead here
    let all: BTreeSet<Id> = Id::ALL.into_iter().collect();
    assert_eq!(carried, all, "the file and Id::ALL name different lines");
    for id in NO_SWAP_IDS {
        assert!(words.contains_key(id), "the file lost {id}");
    }
    // nothing in the file is a line this runner has never heard of
    let named: BTreeSet<&str> = words.keys().map(String::as_str).collect();
    let known_ids: BTreeSet<&str> = Id::ALL
        .into_iter()
        .map(Id::name)
        .chain(NO_SWAP_IDS)
        .collect();
    assert_eq!(named, known_ids);
}

#[test]
fn every_answer_is_told_as_the_file_says() {
    let f = file();
    let answers = f["answers"].as_array().expect("answers");
    assert!(answers.len() >= 30, "{} answers is too few", answers.len());
    for a in answers {
        let op = a["op"].as_str().expect("op");
        let status = a["status"].as_u64().expect("status") as u16;
        let want = a["says"].as_str().expect("says");
        if op == NO_SWAP_OP {
            assert!(
                NO_SWAP_IDS.contains(&want),
                "a swap answer says a line that is not a swap line: {want}"
            );
            continue;
        }
        let o = Op::parse(op).unwrap_or_else(|| panic!("op {op} is not one this runner knows"));
        assert_eq!(says(o, status).name(), want, "{op} {status}");
    }
}

#[test]
fn an_answer_the_file_does_not_list_is_the_ops_failed_line() {
    // the file's own rule: an unlisted answer reads as the op's failed id
    for (op, failed) in [
        (Op::Add, "add.failed"),
        (Op::Remove, "remove.failed"),
        (Op::Rename, "rename.failed"),
        (Op::Block, "block.failed"),
        (Op::Unblock, "unblock.failed"),
    ] {
        for status in [0u16, 302, 418, 502, 599] {
            assert_eq!(says(op, status).name(), failed, "{failed} {status}");
        }
    }
}

#[test]
fn a_missing_slot_still_says_what_was_added() {
    // the server always sends the slot; an answer without one must not read as a failed add
    let said = line(Id::AddOk, "MeN", None);
    assert!(said.contains("MeN") && !said.contains("slot"), "{said}");
    assert_ne!(said, line(Id::AddFailed, "MeN", None));
}

#[test]
fn an_unknown_op_or_id_is_not_read_as_a_known_one() {
    assert!(Op::parse("swap").is_none(), "this client has no swap");
    assert!(Op::parse("nope").is_none());
    assert!(Id::parse("add.nope").is_none());
    assert!(Id::parse("swap.ok").is_none());
}
