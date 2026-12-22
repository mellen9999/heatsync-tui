//! runs core/tests/emote-list.vectors.json against heatsync_core::list.
//!
//! the file is the site's contract for your emotes list: what a saved-emote record may hold (clean), how a
//! list meets another one (union: a sign-in, a pasted code) and the plain-text code that moves a list
//! (encode, decode, crc). vendored byte for byte (see scripts/sync-emote-vectors.sh); this runner and
//! core/src/list.rs are the port. a case kind or a field this runner does not know is a failure, never a
//! skip: a client that silently ignored a new rule would pass while breaking it.

use heatsync_core::list::{
    clean_favs_value, clean_list, crc32, decode_code, encode_code, plan_union, ListEntry,
    ListState, Note, Plan, Prov, UnionOpts, CODE_MAX, CODE_PREFIX, FAV_MAX, LIST_MAX, NAME_MAX,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

mod common;
use common::{known, sha256, Res, Rng};

const FILE: &str = include_str!("emote-list.vectors.json");

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    let got = sha256(FILE.as_bytes());
    println!("emote-list.vectors.json sha256 {got}");
    assert_eq!(
        got,
        include_str!("emote-list.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn it_holds_the_limits_this_code_implements() {
    assert_eq!(
        file()["limits"],
        json!({"list": LIST_MAX, "favs": FAV_MAX, "name": NAME_MAX, "code": CODE_MAX, "prefix": CODE_PREFIX})
    );
}

fn entry_json(e: &ListEntry) -> Value {
    let mut m = Map::new();
    m.insert("p".into(), json!(e.p.as_str()));
    m.insert("id".into(), json!(e.id));
    m.insert("n".into(), json!(e.n));
    if let Some(a) = &e.a {
        m.insert("a".into(), json!(a));
    }
    if e.z {
        m.insert("z".into(), json!(true));
    }
    Value::Object(m)
}

fn entries_json(l: &[ListEntry]) -> Value {
    Value::Array(l.iter().map(entry_json).collect())
}

fn state_of(v: &Value) -> ListState {
    ListState {
        entries: clean_list(&v["entries"], usize::MAX).0,
        favs: clean_favs_value(&v["favs"], usize::MAX),
    }
}

fn plan_json(p: &Plan) -> Value {
    let notes: Vec<Value> = p
        .notes
        .iter()
        .map(|n| match n {
            Note::AliasDropped { key, kept, dropped } => {
                json!({"kind": "alias_dropped", "key": key, "kept": kept, "dropped": dropped})
            }
            Note::Renamed { key, wanted, got } => {
                json!({"kind": "renamed", "key": key, "wanted": wanted, "got": got})
            }
        })
        .collect();
    json!({
        "entries": entries_json(&p.entries),
        "post": entries_json(&p.post),
        "left": entries_json(&p.left),
        "favs": p.favs,
        "favsLeft": p.favs_left,
        "notes": notes,
        "counts": {
            "found": p.counts.found, "have": p.counts.have, "add": p.counts.add,
            "renamed": p.counts.renamed, "aliasDropped": p.counts.alias_dropped, "left": p.counts.left,
        },
    })
}

fn known_kinds(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "clean" => &["kind", "name", "in", "opts", "expect"],
        "union" => &[
            "kind",
            "name",
            "held",
            "other",
            "opts",
            "idempotent",
            "expect",
        ],
        "crc" => &["kind", "name", "text", "expect"],
        "encode" => &["kind", "name", "list", "expect"],
        "decode" => &["kind", "name", "text", "opts", "expect"],
        _ => return None,
    })
}

fn opts_known(kind: &str) -> &'static [&'static str] {
    match kind {
        "clean" => &["max"],
        "union" => &["max", "maxFavs", "maxBytes", "sizes"],
        "decode" => &["maxChars", "maxEntries", "maxFavs"],
        _ => &[],
    }
}

fn num(o: Option<&Value>) -> Option<usize> {
    o.and_then(Value::as_u64).map(|n| n as usize)
}

fn run_union(c: &Map<String, Value>, name: &str) -> Value {
    let o = c.get("opts").and_then(Value::as_object);
    let get = |k: &str| o.and_then(|o| o.get(k));
    let sizes: Option<Map<String, Value>> = get("sizes").and_then(Value::as_object).cloned();
    let size = |k: &str| -> usize {
        sizes
            .as_ref()
            .and_then(|s| s.get(k))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize
    };
    let size_ref: &dyn Fn(&str) -> usize = &size;
    let opts = UnionOpts {
        max: num(get("max")).unwrap_or(LIST_MAX),
        max_favs: num(get("maxFavs")).unwrap_or(FAV_MAX),
        max_bytes: num(get("maxBytes")),
        size: sizes.is_some().then_some(size_ref),
    };
    let (held, other) = (state_of(&c["held"]), state_of(&c["other"]));
    let plan = plan_union(&held, &other, &opts);
    if c.get("idempotent") == Some(&Value::Bool(true)) {
        // the same picture lists again after a dropped connection: the retry answers the same list and posts nothing
        let again_held = ListState {
            entries: plan.entries.clone(),
            favs: plan.favs.clone(),
        };
        let again = plan_union(&again_held, &other, &opts);
        assert_eq!(
            again.entries, plan.entries,
            "{name}: a retry changes the list"
        );
        assert!(again.post.is_empty(), "{name}: a retry posts again");
        assert_eq!(
            again.favs, plan.favs,
            "{name}: a retry changes the favorites"
        );
    }
    plan_json(&plan)
}

fn run_decode(c: &Map<String, Value>) -> Value {
    let o = c.get("opts").and_then(Value::as_object);
    let get = |k: &str| o.and_then(|o| o.get(k));
    let mut opts = heatsync_core::list::DecodeOpts::default();
    if let Some(n) = num(get("maxChars")) {
        opts.max_chars = n;
    }
    if let Some(n) = num(get("maxEntries")) {
        opts.max_entries = n;
    }
    if let Some(n) = num(get("maxFavs")) {
        opts.max_favs = n;
    }
    match decode_code(c["text"].as_str().expect("text"), &opts) {
        Ok(l) => json!({"ok": true, "list": {"entries": entries_json(&l.entries), "favs": l.favs}}),
        Err(e) => json!({"ok": false, "kind": e.name()}),
    }
}

fn run(c: &Value) -> Res<Value> {
    let m = c.as_object().ok_or("a case is an object")?;
    let name = m.get("name").and_then(Value::as_str).unwrap_or("?");
    let kind = m
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("a case has a kind")?;
    let allowed = known_kinds(kind)
        .ok_or_else(|| format!("case kind \"{kind}\" is not one this runner understands"))?;
    known(m, allowed, name)?;
    if let Some(o) = m.get("opts").and_then(Value::as_object) {
        known(o, opts_known(kind), &format!("{name} opts"))?;
    }
    Ok(match kind {
        "clean" => {
            let max = num(m.get("opts").and_then(|o| o.get("max"))).unwrap_or(LIST_MAX);
            let (entries, d) = clean_list(&m["in"], max);
            json!({"entries": entries_json(&entries), "dropped": {
                "invalid": d.invalid, "duplicate": d.duplicate, "aliases": d.aliases, "over": d.over}})
        }
        "crc" => json!(crc32(m["text"].as_str().expect("text"))),
        "encode" => json!(encode_code(&state_of(&m["list"]))),
        "decode" => run_decode(m),
        _ => run_union(m, name),
    })
}

#[test]
fn every_case_passes() {
    let f = file();
    let cases = f["cases"].as_array().expect("cases");
    let mut names = BTreeSet::new();
    let mut failed = Vec::new();
    for c in cases {
        let name = c["name"].as_str().expect("a case has a name");
        assert!(names.insert(name.to_string()), "two cases are named {name}");
        match run(c) {
            Ok(got) if got == c["expect"] => {}
            Ok(got) => failed.push(format!(
                "{} {name}\n   want {}\n   got  {got}",
                c["kind"], c["expect"]
            )),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    assert!(
        failed.is_empty(),
        "{} failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
    assert!(cases.len() >= 78, "the file lost cases");
}

#[test]
fn a_case_it_does_not_understand_fails_instead_of_skipping() {
    assert!(run(&json!({"kind": "rank", "name": "x"})).is_err());
    assert!(run(&json!({"kind": "clean", "name": "x", "in": [], "mx": 1, "expect": {}})).is_err());
    assert!(run(&json!({"kind": "union", "name": "x", "held": {}, "other": {}, "opts": {"maxx": 1}, "expect": {}})).is_err());
}

// ── promises, on random lists ────────────────────────────────────────────────

const NAMES: [&str; 13] = [
    "KEKW",
    "kekw",
    "Pog",
    "pog",
    "pog2",
    "cat",
    "Cat",
    "x",
    "é😀",
    "a:b;c|d%e=",
    "__proto__",
    "Éa",
    "éa",
];

fn random_entry(r: &mut Rng) -> ListEntry {
    let i = (r.next() * 14.0) as usize;
    let hex = |n: usize| "0123456789abcdef".as_bytes()[n % 16] as char;
    let (p, id) = match i % 4 {
        0 => (
            Prov::Stv,
            format!("60a1b2c3d4e5f60718293a{}{}", hex(i), hex(i >> 1)),
        ),
        1 => (
            Prov::Bttv,
            format!("60a1b2c3d4e5f60718293a{}{}", hex(i), hex(i >> 1)),
        ),
        2 => (Prov::Ffz, (100 + i).to_string()),
        _ => (Prov::Hs, format!("ab12cd{}{}", hex(i), hex(i >> 2))),
    };
    let name = NAMES[(r.next() * NAMES.len() as f64) as usize];
    let alias = (r.next() < 0.4).then(|| NAMES[(r.next() * NAMES.len() as f64) as usize]);
    ListEntry::make(p, &id, name, alias, r.next() < 0.2)
        .expect("a clean entry")
        .0
}

fn random_list(r: &mut Rng) -> Vec<ListEntry> {
    let n = (r.next() * 11.0) as usize;
    let all: Vec<ListEntry> = (0..n).map(|_| random_entry(r)).collect();
    heatsync_core::list::clean_entries(&all, LIST_MAX).0
}

#[test]
fn a_union_keeps_every_picture_gives_no_two_new_entries_one_word_and_answers_the_same_twice() {
    for seed in 1..=300u32 {
        let mut r = Rng(seed);
        // a held list is a real list: its words are its own, so build one that has no clash
        let held = plan_union(
            &ListState::default(),
            &ListState {
                entries: random_list(&mut r),
                favs: vec![],
            },
            &UnionOpts::default(),
        )
        .entries;
        let other = random_list(&mut r);
        let h = ListState {
            entries: held.clone(),
            favs: vec![],
        };
        let o = ListState {
            entries: other.clone(),
            favs: vec![],
        };
        let plan = plan_union(&h, &o, &UnionOpts::default());
        assert_eq!(&plan.entries[..held.len()], &held[..], "seed {seed}");
        let have: BTreeSet<String> = plan
            .entries
            .iter()
            .chain(&plan.left)
            .map(ListEntry::key)
            .collect();
        for e in held.iter().chain(&other) {
            assert!(have.contains(&e.key()), "seed {seed}: {} lost", e.key());
        }
        let words: Vec<String> = plan
            .entries
            .iter()
            .map(|e| e.word().to_lowercase())
            .collect();
        assert_eq!(
            words.iter().collect::<BTreeSet<_>>().len(),
            words.len(),
            "seed {seed}"
        );
        let again = plan_union(
            &ListState {
                entries: plan.entries.clone(),
                favs: vec![],
            },
            &o,
            &UnionOpts::default(),
        );
        assert_eq!(again.entries, plan.entries, "seed {seed}");
        assert!(again.post.is_empty());
        // a name never changes: only an alias is ever given
        for e in &plan.post {
            assert_eq!(
                other.iter().find(|x| x.key() == e.key()).map(|x| &x.n),
                Some(&e.n)
            );
        }
    }
}

#[test]
fn a_code_reads_back_as_the_list_it_was_made_from_and_a_mangled_one_never_reads() {
    for seed in 1..=300u32 {
        let mut r = Rng(seed);
        let mut state = ListState {
            entries: random_list(&mut r),
            favs: vec![],
        };
        state.favs = state.entries.iter().take(3).map(ListEntry::key).collect();
        let code = encode_code(&state);
        let back = decode_code(&code, &Default::default()).expect("a code reads");
        assert_eq!(back.entries.len(), state.entries.len(), "seed {seed}");
        assert_eq!(back.favs, state.favs, "seed {seed}");
        // one list is one code
        assert_eq!(encode_code(&back), code, "seed {seed}");
        // a code is plain text: no address, no habits
        assert!(!code.contains("http"), "seed {seed}");
        // every cut of a code is caught, never read as a shorter list
        for at in 0..code.len() {
            if code.is_char_boundary(at) {
                assert!(
                    decode_code(&code[..at], &Default::default()).is_err(),
                    "seed {seed} cut {at}"
                );
            }
        }
    }
}
