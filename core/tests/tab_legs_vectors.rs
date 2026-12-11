//! runs core/tests/tab-legs.vectors.json: the channels a tab holds, the extras a link carries, and what a build that
//! only knows t, k and y makes of the same link. the file is the site's contract (vendored byte for byte, see
//! scripts/sync-emote-vectors.sh). a field or platform this runner does not know is a failure, never a skip.

use heatsync_core::layout;
use heatsync_core::tablegs::{
    clean_more, extra_code_platform, extra_link_segments, legs, link_value, Entry, MAX_LEGS,
    MAX_YOUTUBE_LEGS,
};
use heatsync_core::Platform;
use serde_json::{json, Value};

mod common;
use common::sha256;

const FILE: &str = include_str!("tab-legs.vectors.json");

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

fn only(c: &Value, known: &[&str]) {
    for k in c.as_object().expect("a case is an object").keys() {
        assert!(
            known.contains(&k.as_str()),
            "{}: a field this runner does not know: {k}",
            c["name"]
        );
    }
}

fn plat(s: &str) -> Platform {
    Platform::from_id(s).unwrap_or_else(|| panic!("a platform this runner does not know: {s}"))
}

/// a synced entry as the site stores it, read into what the rule takes: the three primaries when they are text,
/// and the `more` items that are one key of a known platform with a text value. (a `more` that is not an array,
/// or an item that is not shaped so, is nothing: that is the site's reading and it stays here, where json is.)
fn parts(entry: &Value) -> ([Option<String>; 3], Vec<(Platform, String)>) {
    let text = |k: &str| entry.get(k).and_then(Value::as_str).map(str::to_owned);
    let primary = [text("twitch"), text("kick"), text("youtube")];
    let mut more = Vec::new();
    if let Some(items) = entry.get("more").and_then(Value::as_array) {
        for item in items {
            let Some(o) = item.as_object().filter(|o| o.len() == 1) else {
                continue;
            };
            let (k, v) = o.iter().next().expect("one key");
            if let (Some(p), Some(v)) = (Platform::from_id(k), v.as_str()) {
                more.push((p, v.to_owned()));
            }
        }
    }
    (primary, more)
}

fn with<R>(entry: &Value, f: impl FnOnce(&Entry) -> R) -> R {
    let (primary, more) = parts(entry);
    f(&Entry {
        primary: [
            primary[0].as_deref(),
            primary[1].as_deref(),
            primary[2].as_deref(),
        ],
        more: &more,
    })
}

fn more_json(items: &[(Platform, String)]) -> Value {
    Value::Array(items.iter().map(|(p, v)| json!({ p.id(): v })).collect())
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("tab-legs.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn the_caps_and_the_sections_are_the_ones_written_down() {
    assert_eq!((MAX_LEGS, MAX_YOUTUBE_LEGS), (6, 2));
    for k in file().as_object().unwrap().keys() {
        assert!(
            ["about", "legs", "clean", "link", "code", "value", "layouts", "old"]
                .contains(&k.as_str()),
            "a section this runner does not know: {k}"
        );
    }
}

#[test]
fn every_legs_vector_keeps_the_same_legs() {
    let f = file();
    let cases = f["legs"].as_array().expect("legs");
    assert!(cases.len() >= 15, "only {} cases", cases.len());
    for c in cases {
        only(c, &["name", "entry", "want"]);
        let got: Vec<String> = with(&c["entry"], |e| legs(e).0)
            .into_iter()
            .map(|l| l.key)
            .collect();
        let want: Vec<String> = c["want"]
            .as_array()
            .expect("want")
            .iter()
            .map(|v| v.as_str().expect("a key").to_owned())
            .collect();
        assert_eq!(got, want, "{}", c["name"]);
    }
}

#[test]
fn every_clean_vector_writes_the_same_more_and_it_is_a_fixed_point() {
    for c in file()["clean"].as_array().expect("clean") {
        only(c, &["name", "entry", "want"]);
        let got = with(&c["entry"], clean_more);
        assert_eq!(more_json(&got), c["want"], "{}", c["name"]);
        // cleaning what a writer sent changes nothing
        let (primary, _) = parts(&c["entry"]);
        let e = Entry {
            primary: [
                primary[0].as_deref(),
                primary[1].as_deref(),
                primary[2].as_deref(),
            ],
            more: &got,
        };
        assert_eq!(
            more_json(&clean_more(&e)),
            c["want"],
            "{}: twice",
            c["name"]
        );
    }
}

#[test]
fn every_link_vector_writes_the_same_segments() {
    for c in file()["link"].as_array().expect("link") {
        only(c, &["name", "entry", "segs"]);
        assert_eq!(
            json!(with(&c["entry"], extra_link_segments)),
            c["segs"],
            "{}",
            c["name"]
        );
    }
}

#[test]
fn every_code_and_value_vector_reads_the_same() {
    let f = file();
    for c in f["code"].as_array().expect("code") {
        only(c, &["code", "want"]);
        let got = extra_code_platform(c["code"].as_str().expect("code")).map(Platform::id);
        assert_eq!(got, c["want"].as_str(), "{}", c["code"]);
    }
    for c in f["value"].as_array().expect("value") {
        only(c, &["platform", "raw", "want"]);
        let got = link_value(
            plat(c["platform"].as_str().expect("platform")),
            c["raw"].as_str().expect("raw"),
        );
        assert_eq!(got, c["want"].as_str().expect("want"), "{c}");
    }
}

/// a tab as the vectors write it: only what it has, `more` as `{platform: value}` items.
fn written(t: &layout::Tab) -> Value {
    let mut o = serde_json::Map::new();
    for (k, v) in [
        ("twitch", &t.twitch),
        ("kick", &t.kick),
        ("youtube", &t.youtube),
    ] {
        if let Some(v) = v {
            o.insert(k.into(), json!(v));
        }
    }
    if !t.more.is_empty() {
        o.insert("more".into(), more_json(&t.more));
    }
    Value::Object(o)
}

#[test]
fn every_layout_vector_opens_the_same_tabs() {
    let cases = file()["layouts"].as_array().expect("layouts").clone();
    assert!(cases.len() >= 8, "only {} cases", cases.len());
    for c in &cases {
        only(c, &["name", "layout", "want"]);
        let got: Vec<Value> = layout::parse(c["layout"].as_str().expect("layout"))
            .iter()
            .map(written)
            .collect();
        assert_eq!(Value::Array(got), c["want"], "{}", c["name"]);
    }
}

/// the parser before extras existed: the first three segments of a tab, the codes t, k and y only (what an
/// older build runs). kept here as the oracle for what `old` says such a build opens.
fn old_parse(link: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for tab in link.split('+').take(layout::MAX_TABS) {
        let mut o = serde_json::Map::new();
        for seg in tab.split(',').take(3) {
            let Some((code, rest)) = seg.split_once(':') else {
                continue;
            };
            let exact = rest.trim().trim_start_matches('@');
            let low = exact.to_ascii_lowercase();
            let name = (1..=30).contains(&low.len())
                && low.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                });
            match code.trim().to_ascii_lowercase().as_str() {
                "t" if name => o.insert("twitch".into(), json!(low)),
                "k" if name => o.insert("kick".into(), json!(low)),
                "y" if heatsync_core::ytname::channel_id(exact) => {
                    o.insert("youtube".into(), json!(exact))
                }
                "y" if (1..=40).contains(&low.len())
                    && low.bytes().all(|b| {
                        b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || matches!(b, b'_' | b'.' | b'-')
                    }) =>
                {
                    o.insert("youtube".into(), json!(low))
                }
                _ => None,
            };
        }
        let w = Value::Object(o);
        if w != json!({}) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

#[test]
fn every_old_vector_still_opens_the_primaries_in_an_older_build() {
    let cases = file()["old"].as_array().expect("old").clone();
    assert!(cases.len() >= 4, "only {} cases", cases.len());
    for c in &cases {
        only(c, &["name", "layout", "old"]);
        assert_eq!(
            Value::Array(old_parse(c["layout"].as_str().expect("layout"))),
            c["old"],
            "{}",
            c["name"]
        );
    }
}

#[test]
fn a_link_we_build_for_a_tab_with_extras_reads_back_the_same_and_an_older_build_opens_its_primaries(
) {
    let tab = layout::Tab {
        twitch: Some("a".into()),
        kick: Some("k1".into()),
        youtube: Some("yone".into()),
        more: vec![
            (Platform::Twitch, "b".into()),
            (Platform::Kick, "k2".into()),
            (Platform::Youtube, "ytwo".into()),
        ],
    };
    let link = layout::build(std::slice::from_ref(&tab));
    assert_eq!(link, "t:a,k:k1,y:yone,t2:b,k2:k2,y2:ytwo");
    assert_eq!(layout::parse(&link), vec![tab]);
    assert_eq!(
        old_parse(&link),
        [json!({"twitch": "a", "kick": "k1", "youtube": "yone"})]
    );
}
