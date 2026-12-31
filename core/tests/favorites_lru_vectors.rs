//! the favorites rule against its vector file (`favorites-lru.vectors.json`, the same cases every app runs against its
//! own port): a kind or a field this runner does not know fails, it never skips.

use heatsync_core::fav_lru::*;
use serde_json::{json, Value};

const FILE: &str = include_str!("favorites-lru.vectors.json");

#[derive(Clone, Debug, PartialEq)]
struct T {
    name: String,
    raw: Value,
    used: Option<u64>,
}

impl Rec for T {
    fn used(&self) -> Option<u64> {
        self.used
    }
    fn set_used(&mut self, at: Option<u64>) {
        self.used = at;
    }
    fn wire(&self) -> usize {
        self.raw.to_string().len()
    }
}

fn must(c: &Value, allowed: &[&str], at: &str) {
    for k in c.as_object().unwrap().keys() {
        assert!(
            allowed.contains(&k.as_str()),
            "{at}: \"{k}\" is not one this runner understands"
        );
    }
}

fn rec(i: u64, shape: &str) -> T {
    let name = format!("E{i}");
    let raw = match shape {
        "plain" => {
            json!({ "name": name, "url": format!("https://cdn.7tv.app/emote/ID{i}/2x.webp"), "provider": "7tv", "id": format!("ID{i}") })
        }
        "full" => {
            json!({ "name": name, "url": "https://cdn.heatsync.org/uploads/a.webp", "provider": "hs", "hash": "f".repeat(64), "zeroWidth": true, "animated": true })
        }
        "worst" => {
            let name = format!("{name:x<50}");
            json!({ "name": name, "url": format!("https://cdn.heatsync.org/uploads/{i:02}{}.webp", "a".repeat(62)), "provider": "hs", "hash": "f".repeat(64), "zeroWidth": true, "animated": true })
        }
        "mix" => {
            let name = format!("{name:n<width$}", width = 1 + (i as usize * 13) % 100);
            json!({ "name": name, "url": format!("https://cdn.7tv.app/emote/ID{i}/2x.webp"), "provider": "7tv", "id": "d".repeat((i as usize * 7) % 80) })
        }
        s => panic!("shape \"{s}\" is not one this runner understands"),
    };
    T {
        name: raw["name"].as_str().unwrap().into(),
        raw,
        used: None,
    }
}

fn tag(f: &T) -> String {
    let n: String = f
        .name
        .chars()
        .skip(1)
        .take_while(char::is_ascii_digit)
        .collect();
    format!("E{n}")
}

fn clock(spec: &Value, i: u64) -> Option<u64> {
    match spec {
        Value::Null => None,
        Value::Array(a) => a[i as usize].as_u64(),
        Value::Object(o) => {
            must(spec, &["from", "step", "at", "mul", "mod"], "u");
            if let Some(m) = o.get("mul") {
                return Some(i * m.as_u64().unwrap() % o["mod"].as_u64().unwrap());
            }
            let at = o.get("at").and_then(|a| a.get(i.to_string()));
            Some(at.map_or_else(
                || (o["from"].as_i64().unwrap() + i as i64 * o["step"].as_i64().unwrap()) as u64,
                |v| v.as_u64().unwrap(),
            ))
        }
        _ => panic!("a clock spec this runner does not understand"),
    }
}

fn list(spec: &Value) -> Vec<T> {
    must(spec, &["n", "shape", "u"], "list");
    let shape = spec.get("shape").and_then(Value::as_str).unwrap_or("plain");
    (0..spec["n"].as_u64().unwrap())
        .map(|i| T {
            used: clock(spec.get("u").unwrap_or(&Value::Null), i),
            ..rec(i, shape)
        })
        .collect()
}

fn one(spec: &Value) -> T {
    T {
        used: spec.get("u").and_then(Value::as_u64),
        ..rec(spec["i"].as_u64().unwrap(), "plain")
    }
}

fn same(a: &T, b: &T) -> bool {
    a.raw["name"] == b.raw["name"] && a.raw["url"] == b.raw["url"]
}

const EXPECT: [&str; 12] = [
    "len",
    "lenMax",
    "names",
    "head",
    "with",
    "without",
    "last",
    "u",
    "unchanged",
    "noClock",
    "bytesMax",
    "fieldsKept",
];

fn check(name: &str, e: &Value, out: &[T]) {
    must(e, &EXPECT, name);
    let names: Vec<String> = out.iter().map(tag).collect();
    let strs = |k: &str| -> Vec<String> {
        e[k].as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().into())
            .collect()
    };
    if let Some(n) = e.get("len") {
        assert_eq!(out.len() as u64, n.as_u64().unwrap(), "{name}: len");
    }
    if let Some(n) = e.get("lenMax") {
        assert!(out.len() as u64 <= n.as_u64().unwrap(), "{name}: lenMax");
    }
    if e.get("names").is_some() {
        assert_eq!(names, strs("names"), "{name}: names");
    }
    if e.get("head").is_some() {
        let h = strs("head");
        assert_eq!(names[..h.len()], h[..], "{name}: head");
    }
    for n in e.get("with").map(|_| strs("with")).unwrap_or_default() {
        assert!(names.contains(&n), "{name}: with {n}");
    }
    for n in e
        .get("without")
        .map(|_| strs("without"))
        .unwrap_or_default()
    {
        assert!(!names.contains(&n), "{name}: without {n}");
    }
    if let Some(l) = e.get("last") {
        assert_eq!(
            tag(out.last().unwrap()),
            format!("E{}", l["i"]),
            "{name}: last"
        );
        if let Some(u) = l.get("u") {
            assert_eq!(out.last().unwrap().used, u.as_u64(), "{name}: last clock");
        }
    }
    if let Some(us) = e.get("u") {
        let got: Vec<Value> = out
            .iter()
            .map(|f| f.used.map_or(Value::Null, Value::from))
            .collect();
        assert_eq!(&Value::Array(got), us, "{name}: clocks");
    }
    if e.get("noClock") == Some(&json!(true)) {
        assert!(out.iter().all(|f| f.used.is_none()), "{name}: noClock");
    }
    if let Some(b) = e.get("bytesMax") {
        let all = Value::Array(out.iter().map(|f| f.raw.clone()).collect());
        assert!(
            all.to_string().len() as u64 <= b.as_u64().unwrap(),
            "{name}: bytesMax"
        );
    }
}

fn run(c: &Value) {
    let name = c["name"].as_str().unwrap();
    let kind = c["kind"].as_str().unwrap();
    let keys: &[&str] = match kind {
        "add" => &["kind", "name", "list", "rec", "now", "expect"],
        "addseq" => &["kind", "name", "count", "now0", "expect"],
        "use" => &["kind", "name", "list", "at", "now", "expect"],
        "usethenadd" => &[
            "kind", "name", "list", "at", "useNow", "rec", "addNow", "expect",
        ],
        "oldest" => &["kind", "name", "list", "expect"],
        "fit" => &[
            "kind", "name", "list", "extra", "max", "budget", "spare", "expect",
        ],
        "copy" => &["kind", "name", "list", "expect"],
        "reconcile" => &["kind", "name", "local", "remote", "base", "now", "expect"],
        k => panic!("case kind \"{k}\" is not one this runner understands"),
    };
    must(c, keys, name);
    let n = |k: &str| c[k].as_u64().unwrap();
    match kind {
        "add" => check(
            name,
            &c["expect"],
            &add(&list(&c["list"]), one(&c["rec"]), n("now")),
        ),
        "addseq" => {
            let mut l: Vec<T> = Vec::new();
            for i in 0..n("count") {
                l = add(&l, rec(i, "plain"), n("now0") + i);
            }
            check(name, &c["expect"], &l)
        }
        "use" => {
            let l = list(&c["list"]);
            let at = c["at"].as_i64().unwrap();
            let got = if at < 0 {
                None
            } else {
                used(&l, at as usize, n("now"))
            };
            assert_eq!(
                got.is_none(),
                c["expect"]["unchanged"].as_bool().unwrap(),
                "{name}: unchanged"
            );
            check(name, &c["expect"], &got.unwrap_or(l))
        }
        "usethenadd" => {
            let l = list(&c["list"]);
            let l = used(&l, n("at") as usize, n("useNow")).unwrap_or(l);
            check(name, &c["expect"], &add(&l, one(&c["rec"]), n("addNow")))
        }
        "oldest" => {
            let got: Vec<u64> = oldest_first(&list(&c["list"]))
                .into_iter()
                .map(|i| i as u64)
                .collect();
            assert_eq!(json!(got), c["expect"], "{name}")
        }
        "fit" => {
            let mut l = list(&c["list"]);
            l.extend(c.get("extra").map(one));
            let budget = c.get("budget").and_then(Value::as_u64).map(|b| b as usize);
            let spare = c.get("spare").and_then(Value::as_u64).map(|s| s as usize);
            check(
                name,
                &c["expect"],
                &fit(&l, n("max") as usize, budget, spare),
            )
        }
        "copy" => {
            let l = list(&c["list"]);
            let out = sync_copy(&l);
            if c["expect"].get("fieldsKept").is_some() {
                assert_eq!(out[0].raw, l[0].raw, "{name}: every field stays");
            }
            check(name, &c["expect"], &out)
        }
        _ => {
            let item = |v: &Value| {
                if v.is_number() {
                    rec(v.as_u64().unwrap(), "plain")
                } else {
                    one(v)
                }
            };
            let items = |k: &str| -> Vec<T> { c[k].as_array().unwrap().iter().map(item).collect() };
            // a clock on the account's record is never read: it is the device's alone
            check(
                name,
                &c["expect"],
                &reconcile(
                    &list(&c["local"]),
                    &items("remote"),
                    &items("base"),
                    same,
                    n("now"),
                ),
            )
        }
    }
}

#[test]
fn every_case_reads_as_the_vectors_say() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    assert_eq!(
        f["limits"],
        json!({ "max": MAX, "bytes": BYTES, "keep": KEEP })
    );
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 20);
    for c in cases {
        run(c);
    }
}
