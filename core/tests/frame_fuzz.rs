//! every server frame is hostile: a frame bent out of shape (a field of the wrong type, a key gone,
//! a huge or multi-byte string where an id was) is read or dropped, never a panic. the seeds are the
//! frames proto.rs's own tests read, so a new frame kind is fuzzed as soon as it is tested.

use heatsync_core::{proto, Platform};
use serde_json::{Map, Value};

/// a tiny deterministic generator: the same run every time, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn seeds() -> Vec<Value> {
    let src = include_str!("../src/proto.rs");
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(at) = rest.find("r#\"{") {
        rest = &rest[at + 3..];
        let Some(end) = rest.find("}\"#") else { break };
        if let Ok(v) = serde_json::from_str::<Value>(&rest[..=end]) {
            out.push(v);
        }
        rest = &rest[end..];
    }
    out
}

fn keys(v: &Value, into: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if !into.contains(k) {
                    into.push(k.clone());
                }
                keys(x, into);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| keys(x, into)),
        _ => {}
    }
}

/// a value of any shape a hostile server could send in a field's place.
fn odd(r: &mut Rng, like: &Value) -> Value {
    match r.below(16) {
        0 => Value::Null,
        1 => Value::Bool(r.below(2) == 0),
        2 => Value::from(-1),
        3 => Value::from(u64::MAX),
        4 => serde_json::json!(1.5e300),
        5 => Value::from(""),
        6 => Value::from("é日🎉".repeat(1 + r.below(3000))),
        7 => Value::from("\u{1b}]0;x\u{7}\u{1b}[2J\u{202e}\u{0}"),
        8 => Value::Array(vec![]),
        9 => Value::Object(Map::new()),
        10 => Value::Array(vec![Value::Null; 1 + r.below(4)]),
        11 => Value::from("é"),
        // a string cut at a random character
        12 => match like.as_str() {
            Some(s) => {
                let cut = s
                    .char_indices()
                    .map(|(i, _)| i)
                    .nth(r.below(s.chars().count() + 1));
                Value::from(&s[..cut.unwrap_or(s.len())])
            }
            None => Value::from("x"),
        },
        // a string with a multi-byte character put in
        13 => match like.as_str() {
            Some(s) => {
                let at = s
                    .char_indices()
                    .map(|(i, _)| i)
                    .nth(r.below(s.chars().count() + 1));
                let at = at.unwrap_or(s.len());
                Value::from(format!("{}é{}", &s[..at], &s[at..]))
            }
            None => Value::from("日"),
        },
        14 => Value::from(r.next().to_string()),
        _ => Value::from(" "),
    }
}

/// bend one place in the frame: a value swapped, a key dropped, a key added.
fn bend(r: &mut Rng, v: &mut Value, pool: &[String]) {
    match v {
        Value::Object(m) if !m.is_empty() && r.below(3) != 0 => {
            let k = m.keys().nth(r.below(m.len())).cloned().unwrap();
            match r.below(4) {
                0 => {
                    m.remove(&k);
                }
                1 => {
                    let like = m[&k].clone();
                    m.insert(k, odd(r, &like));
                }
                2 => {
                    let nk = pool[r.below(pool.len())].clone();
                    let x = odd(r, &Value::Null);
                    m.insert(nk, x);
                }
                _ => bend(r, m.get_mut(&k).unwrap(), pool),
            }
        }
        Value::Array(a) if !a.is_empty() && r.below(3) != 0 => {
            let i = r.below(a.len());
            if r.below(2) == 0 {
                let like = a[i].clone();
                a[i] = odd(r, &like);
            } else {
                bend(r, &mut a[i], pool);
            }
        }
        other => {
            let like = other.clone();
            *other = odd(r, &like);
        }
    }
}

fn read_all(v: &Value) {
    let _ = proto::parse(&v.to_string());
    let _ = proto::feed_row(v);
    let _ = proto::ticket_refs(v);
    let _ = proto::archive_refs(Some(v));
    let _ = proto::badges_from(Some(v));
    let _ = proto::origins_from(v);
    for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
        let _ = proto::pin_from(v, p);
    }
    for x in v.as_object().into_iter().flat_map(|m| m.values()) {
        let _ = proto::badges_from(Some(x));
        let _ = proto::archive_refs(Some(x));
        let _ = proto::pin_from(x, Platform::Kick);
        if let Some(s) = x.as_str() {
            let _ = proto::hex_color(s);
        }
    }
}

#[test]
fn a_bent_frame_is_read_or_dropped_never_a_panic() {
    let seeds = seeds();
    assert!(
        seeds.len() > 50,
        "the seeds come from proto.rs's tests: {}",
        seeds.len()
    );
    let mut pool = Vec::new();
    seeds.iter().for_each(|s| keys(s, &mut pool));
    let rounds: usize = std::env::var("FRAME_FUZZ_ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(4000);
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..rounds {
        let mut v = seeds[r.below(seeds.len())].clone();
        for _ in 0..1 + r.below(4) {
            bend(&mut r, &mut v, &pool);
        }
        let frame = v.to_string();
        let caught = std::panic::catch_unwind(|| read_all(&v));
        assert!(caught.is_ok(), "this frame panics the reader: {frame}");
    }
}
