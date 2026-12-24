//! runs core/tests/emote-history.vectors.json against heatsync_core::history.
//!
//! the file is the site's contract for your emotes on a device without an account: undo, redo, removed
//! pictures, named sets and the text a device keeps them in. vendored byte for byte (see
//! scripts/sync-emote-vectors.sh); this runner and core/src/history.rs are the port. a case kind, a step or a
//! field this runner does not know is a failure, never a skip.

use heatsync_core::history::{
    apply_set, decode_history, delete_set, encode_history, forget_trail, record, redo, restore,
    save_set, undo, History, NamedSet, REMOVED_MAX, SETS_MAX, SET_NAME_MAX, SNAP_BUDGET, UNDO_MAX,
};
use heatsync_core::list::{clean_list, ListEntry, Prov};
use serde_json::{json, Map, Value};

mod common;
use common::{known, obj, sha256, Res};

const FILE: &str = include_str!("emote-history.vectors.json");

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    let got = sha256(FILE.as_bytes());
    println!("emote-history.vectors.json sha256 {got}");
    assert_eq!(
        got,
        include_str!("emote-history.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn it_holds_the_limits_this_code_implements() {
    assert_eq!(
        file()["limits"],
        json!({"undo": UNDO_MAX, "removed": REMOVED_MAX, "sets": SETS_MAX, "budget": SNAP_BUDGET, "setName": SET_NAME_MAX})
    );
}

const EXPECT: [&str; 15] = [
    "ok",
    "why",
    "entries",
    "undo",
    "redo",
    "removed",
    "sets",
    "word",
    "wordRenamed",
    "added",
    "have",
    "renamedN",
    "left",
    "removedCount",
    "removedFirst",
];
const STORE_EXPECT: [&str; 6] = ["bad", "undo", "redo", "removed", "sets", "lastUndo"];

fn entries_of(v: &Value) -> Vec<ListEntry> {
    clean_list(v, usize::MAX).0
}

fn by_key(l: &[ListEntry]) -> Vec<ListEntry> {
    let mut v = l.to_vec();
    v.sort_by_key(ListEntry::key);
    v
}

fn keys(l: &[ListEntry]) -> Vec<String> {
    l.iter().map(ListEntry::key).collect()
}

fn bad_entry(n: usize, prefix: &str) -> ListEntry {
    ListEntry {
        p: Prov::Ffz,
        id: (1000 + n).to_string(),
        n: format!("{prefix}{n}"),
        a: None,
        z: false,
    }
}

fn max_of(step: &Map<String, Value>) -> Option<usize> {
    step.get("max").and_then(Value::as_u64).map(|n| n as usize)
}

fn name_of(step: &Map<String, Value>) -> &str {
    step.get("name").and_then(Value::as_str).unwrap_or("")
}

fn session(c: &Map<String, Value>) -> Res<()> {
    let cname = c["name"].as_str().unwrap_or("");
    known(c, &["kind", "name", "start", "steps"], cname)?;
    let mut entries = entries_of(&c["start"]);
    let mut h = History::default();
    for (i, step) in c["steps"].as_array().ok_or("steps")?.iter().enumerate() {
        let step = obj(step, cname)?;
        let op = step["do"].as_str().unwrap_or("");
        let at = format!("{cname} / step {i} ({op})");
        let allowed: &[&str] = match op {
            "change" => &["do", "to", "expect"],
            "undo" | "redo" | "forget" => &["do", "expect"],
            "restore" => &["do", "key", "max", "expect"],
            "saveset" | "deleteset" => &["do", "name", "expect"],
            "applyset" => &["do", "name", "max", "expect"],
            "churn" | "fill" => &["do", "n", "expect"],
            "droplast" => &["do", "times", "expect"],
            _ => {
                return Err(format!(
                    "{cname}: step \"{op}\" is not one this runner understands"
                ))
            }
        };
        known(step, allowed, &at)?;
        let mut got: Map<String, Value> = Map::new();
        match op {
            "change" => {
                let to = entries_of(&step["to"]);
                h = record(&h, &entries, &to);
                entries = to;
            }
            "undo" | "redo" => {
                let r = if op == "undo" {
                    undo(&h, &entries)
                } else {
                    redo(&h, &entries)
                };
                got.insert("ok".into(), json!(r.is_some()));
                if let Some(s) = r {
                    h = s.h;
                    entries = s.entries;
                }
            }
            "restore" => match restore(
                &h,
                &entries,
                step["key"].as_str().unwrap_or(""),
                max_of(step),
            ) {
                Ok(r) => {
                    got.insert("ok".into(), json!(true));
                    got.insert("word".into(), json!(r.word));
                    got.insert("wordRenamed".into(), json!(r.renamed));
                    h = r.step.h;
                    entries = r.step.entries;
                }
                Err(why) => {
                    got.insert("ok".into(), json!(false));
                    got.insert("why".into(), json!(why.name()));
                }
            },
            "saveset" => match save_set(&h, &entries, name_of(step)) {
                Ok(next) => {
                    got.insert("ok".into(), json!(true));
                    h = next;
                }
                Err(why) => {
                    got.insert("ok".into(), json!(false));
                    got.insert("why".into(), json!(why.name()));
                }
            },
            "applyset" => match apply_set(&h, &entries, name_of(step), max_of(step)) {
                Some(r) => {
                    got.insert("ok".into(), json!(true));
                    got.insert("added".into(), json!(r.added));
                    got.insert("have".into(), json!(r.have));
                    got.insert("renamedN".into(), json!(r.renamed));
                    got.insert("left".into(), json!(r.left));
                    h = r.step.h;
                    entries = r.step.entries;
                }
                None => {
                    got.insert("ok".into(), json!(false));
                    got.insert("why".into(), json!("missing"));
                }
            },
            "deleteset" => {
                let (ok, next) = delete_set(&h, name_of(step));
                got.insert("ok".into(), json!(ok));
                h = next;
            }
            "forget" => h = forget_trail(&h),
            "churn" => {
                for n in 0..step["n"].as_u64().unwrap_or(0) as usize {
                    let mut to = entries.clone();
                    to.push(bad_entry(n, "c"));
                    h = record(&h, &entries, &to);
                    entries = to;
                }
            }
            "fill" => {
                entries = (0..step["n"].as_u64().unwrap_or(0) as usize)
                    .map(|n| bad_entry(n, "b"))
                    .collect();
            }
            _ => {
                for _ in 0..step["times"].as_u64().unwrap_or(0) {
                    let to = entries[..entries.len().saturating_sub(1)].to_vec();
                    h = record(&h, &entries, &to);
                    entries = to;
                }
            }
        }
        if let Some(exp) = step.get("expect") {
            let exp = obj(exp, &at)?;
            known(exp, &EXPECT, &at)?;
            for (k, want) in exp {
                match k.as_str() {
                    "entries" => match want.as_u64() {
                        Some(n) if want.is_number() => assert_eq!(entries.len() as u64, n, "{at}"),
                        _ => assert_eq!(by_key(&entries), by_key(&entries_of(want)), "{at}"),
                    },
                    "undo" => assert_eq!(json!(h.undo.len()), *want, "{at}"),
                    "redo" => assert_eq!(json!(h.redo.len()), *want, "{at}"),
                    "removed" => assert_eq!(json!(keys(&h.removed)), *want, "{at}"),
                    "removedCount" => assert_eq!(json!(h.removed.len()), *want, "{at}"),
                    "removedFirst" => assert_eq!(json!(h.removed[0].key()), *want, "{at}"),
                    "sets" => assert_eq!(
                        json!(h.sets.iter().map(|s| s.name.clone()).collect::<Vec<_>>()),
                        *want,
                        "{at}"
                    ),
                    _ => assert_eq!(got.get(k), Some(want), "{at}: {k}"),
                }
            }
        }
    }
    Ok(())
}

type Norm = (
    Vec<Vec<ListEntry>>,
    Vec<Vec<ListEntry>>,
    Vec<ListEntry>,
    Vec<(String, Vec<ListEntry>)>,
);

fn norm(h: &History) -> Norm {
    (
        h.undo.iter().map(|l| by_key(l)).collect(),
        h.redo.iter().map(|l| by_key(l)).collect(),
        h.removed.clone(),
        h.sets
            .iter()
            .map(|s| (s.name.clone(), by_key(&s.entries)))
            .collect(),
    )
}

fn store(c: &Map<String, Value>) -> Res<()> {
    let name = c["name"].as_str().unwrap_or("");
    known(c, &["kind", "name", "text", "in", "expect"], name)?;
    let e = obj(&c["expect"], name)?;
    known(e, &STORE_EXPECT, name)?;
    let text = match c.get("in") {
        Some(v) => v.to_string(),
        None => c
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    };
    let (h, bad) = decode_history(&text);
    assert_eq!(json!(bad), e["bad"], "{name}");
    assert_eq!(json!(h.undo.len()), e["undo"], "{name}");
    assert_eq!(json!(h.redo.len()), e["redo"], "{name}");
    assert_eq!(json!(keys(&h.removed)), e["removed"], "{name}");
    assert_eq!(
        json!(h.sets.iter().map(|s| s.name.clone()).collect::<Vec<_>>()),
        e["sets"],
        "{name}"
    );
    if let Some(last) = e.get("lastUndo") {
        assert_eq!(
            json!(keys(h.undo.last().expect("a last step"))),
            *last,
            "{name}"
        );
    }
    let (again, again_bad) = decode_history(&encode_history(&h));
    assert!(!again_bad, "{name}");
    assert_eq!(norm(&again), norm(&h), "{name}: reads back as it was");
    Ok(())
}

fn roundtrip(c: &Map<String, Value>) -> Res<()> {
    let name = c["name"].as_str().unwrap_or("");
    known(c, &["kind", "name", "state"], name)?;
    let s = &c["state"];
    let lists = |v: &Value| {
        v.as_array()
            .map(|a| a.iter().map(entries_of).collect())
            .unwrap_or_default()
    };
    let h = History {
        undo: lists(&s["undo"]),
        redo: lists(&s["redo"]),
        removed: entries_of(&s["removed"]),
        sets: s["sets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| NamedSet {
                        name: x["name"].as_str().unwrap_or("").into(),
                        entries: entries_of(&x["entries"]),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let (back, bad) = decode_history(&encode_history(&h));
    assert!(!bad, "{name}");
    assert_eq!(norm(&back), norm(&h), "{name}");
    Ok(())
}

fn run(c: &Value) -> Res<()> {
    let m = obj(c, "case")?;
    match m["kind"].as_str().unwrap_or("") {
        "session" => session(m),
        "store" => store(m),
        "roundtrip" => roundtrip(m),
        other => Err(format!(
            "case kind \"{other}\" is not one this runner understands"
        )),
    }
}

#[test]
fn every_case_in_the_file_holds() {
    let f = file();
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 19, "the file lost cases");
    for c in cases {
        run(c).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn it_refuses_a_case_a_step_or_a_field_it_does_not_understand() {
    let bad = |v: Value| run(&v).expect_err("must refuse");
    assert!(bad(json!({"kind": "rank", "name": "x"})).contains("not one this runner understands"));
    assert!(
        bad(json!({"kind": "session", "name": "x", "start": [], "steps": [{"do": "wipe"}]}))
            .contains("step \"wipe\"")
    );
    assert!(bad(
        json!({"kind": "session", "name": "x", "start": [], "steps": [{"do": "undo", "speed": 1}]})
    )
    .contains("field \"speed\""));
    assert!(bad(json!({"kind": "session", "name": "x", "start": [], "steps": [{"do": "undo", "expect": {"mood": 1}}]})).contains("field \"mood\""));
    assert!(
        bad(json!({"kind": "store", "name": "x", "text": null, "expect": {"mood": 1}}))
            .contains("field \"mood\"")
    );
}
