//! runs core/tests/filter-rules.vectors.json: the per-rule hide / highlight engine. each case is a list
//! of raw rules as the setting stores them, one line, the tab it is in and the verdict the rules give it.
//! the file is the site's contract (vendored byte for byte, see scripts/sync-emote-vectors.sh). a field,
//! platform or verdict this runner does not know is a failure, never a skip.
//!
//! this app paints the seven ansi colours: a rule's colour is the nearest of them, so what is held is
//! that there is one. the sound is a name the engine reads; a terminal rings its bell for all of them.

use heatsync_core::rules::{Rules, Sound, Verdict};
use heatsync_core::{Badge, Extra, Message, Platform};
use serde_json::{Map, Value};

mod common;
use common::{known, obj, sha256};

const FILE: &str = include_str!("filter-rules.vectors.json");
const MSG_FIELDS: [&str; 8] = [
    "text",
    "user",
    "badges",
    "platform",
    "isFirstMsg",
    "isAction",
    "bits",
    "replyTo",
];

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("filter-rules.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

fn word(o: &Map<String, Value>, k: &str, default: &'static str) -> String {
    o.get(k)
        .map_or(default, |v| {
            v.as_str().unwrap_or_else(|| panic!("{k} is not text"))
        })
        .to_owned()
}

/// a vector line as this app holds it.
fn message(o: &Map<String, Value>) -> Message {
    known(o, &MSG_FIELDS, "msg").unwrap();
    let platform = match word(o, "platform", "twitch").as_str() {
        "twitch" => Platform::Twitch,
        "kick" => Platform::Kick,
        "youtube" => Platform::Youtube,
        p => panic!("a platform this runner does not know: {p}"),
    };
    // twitch and kick hold "set/ver,set/ver"; youtube holds a list of names
    let pair = |s: &str| {
        let (set, ver) = s.split_once('/').unwrap_or((s, ""));
        Badge::from_name(set, ver.parse().unwrap_or(0))
    };
    let badges: Vec<Badge> = match o.get("badges") {
        None => Vec::new(),
        Some(Value::String(s)) => s
            .split(',')
            .filter(|b| !b.is_empty())
            .filter_map(pair)
            .collect(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|b| pair(b.as_str().expect("a badge is text")))
            .collect(),
        Some(b) => panic!("a badges shape this runner does not know: {b}"),
    };
    // the extension reads a reply that names nobody as no reply
    let reply_to = match o.get("replyTo") {
        None | Some(Value::Null) => None,
        Some(r) => {
            let to = r.get("user").and_then(Value::as_str).expect("replyTo.user");
            (!to.is_empty()).then(|| to.to_owned())
        }
    };
    Message {
        platform,
        user: word(o, "user", "alice"),
        text: word(o, "text", ""),
        color: None,
        badges,
        reply_to,
        id: None,
        gone: None,
        note: None,
        uid: None,
        extra: Extra {
            action: o.get("isAction").and_then(Value::as_bool) == Some(true),
            first: o.get("isFirstMsg").and_then(Value::as_bool) == Some(true),
            bits: o
                .get("bits")
                .map_or(0, |b| b.as_u64().expect("bits is a count") as u32),
            ..Extra::default()
        },
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
    }
}

#[test]
fn every_line_is_judged_as_the_site_judges_it() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    known(f.as_object().unwrap(), &["about", "cases"], "the file").unwrap();
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 100, "only {} cases", cases.len());
    let mut misses: Vec<String> = Vec::new();
    for c in cases {
        let o = obj(c, "a case").unwrap();
        let name = o["name"].as_str().expect("name");
        known(o, &["name", "rules", "msg", "channel", "want"], name).unwrap();
        // the engine reads the setting's text, as the extension writes it
        let rules = Rules::parse(&o["rules"].to_string())
            .unwrap_or_else(|| panic!("{name}: the rules do not parse"));
        let m = message(o["msg"].as_object().expect("msg"));
        let got = rules.judge(&m, o.get("channel").and_then(Value::as_str).unwrap_or(""));
        let want = o["want"].as_object().expect("want");
        known(
            want,
            &["hide", "color", "notify", "sound", "soundVolume"],
            name,
        )
        .unwrap();
        let mut miss = |what: &str, ok: bool| {
            if !ok {
                misses.push(format!("{name}: {what}"));
            }
        };
        miss(
            "hide",
            (got.verdict == Verdict::Hide) == (want["hide"] == true),
        );
        if want["hide"] == true {
            continue;
        }
        miss("colour", got.ink.is_some() != want["color"].is_null());
        miss("notify", got.notify == (want["notify"] == true));
        let (sound, custom) =
            match want["sound"].as_str() {
                None => (None, false),
                Some("custom") => (None, true),
                Some(s) => (
                    Some(Sound::parse(s).unwrap_or_else(|| {
                        panic!("{name}: a sound this runner does not know: {s}")
                    })),
                    false,
                ),
            };
        miss("sound", (got.sound, got.custom) == (sound, custom));
        miss(
            "volume",
            got.volume.map(u64::from) == want["soundVolume"].as_u64(),
        );
    }
    assert!(
        misses.is_empty(),
        "{} of {} cases differ from the site:\n{}",
        misses.len(),
        cases.len(),
        misses.join("\n")
    );
}
