//! runs core/tests/emote-mods.vectors.json against heatsync_core::emote.
//!
//! the file is the site's contract for the words that change an emote (`w!`,
//! `ffzX`, a `c!#f00` tint, a `w!h!` chain): what a run of them adds up to, and
//! which emote of a line each one changes. vendored byte for byte (see
//! scripts/sync-emote-vectors.sh). every row runs; a field this runner does not
//! know is a failure, never a skip.
//!
//! the lines run twice: through the binding rule on its own (`emote::bind`), and
//! through the terminal's drawing path (`segments_with`, the call the layout
//! makes), so a bound word is checked to leave the line and change the emote it
//! names, not only to be paired with it.

use heatsync_core::emote::{self, compose, Effect, Emote, EmoteSet, Segment, Word};
use serde_json::{json, Map, Value};

mod common;
use common::sha256;

const FILE: &str = include_str!("emote-mods.vectors.json");

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

fn rows(key: &str) -> Vec<Value> {
    let rows = file()[key].as_array().expect(key).clone();
    assert!(rows.len() >= 40, "{key}: {} rows", rows.len());
    rows
}

fn known(obj: &Map<String, Value>, allowed: &[&str], at: &str) {
    for k in obj.keys() {
        assert!(
            allowed.contains(&k.as_str()),
            "{at}: field \"{k}\" is not one this runner understands"
        );
    }
}

/// the colour looks a run of words leaves, in the order typed. ffzRainbow is a
/// hue turn that is no turn at all until it moves, so the file lists none for it
fn paint(fx: &[Effect]) -> Vec<&'static str> {
    fx.iter()
        .filter_map(|f| match f {
            Effect::Cursed => Some("cursed"),
            Effect::Hyper => Some("hyper"),
            Effect::Party => Some("party"),
            _ => None,
        })
        .collect()
}

/// a run of modifier words as one look: every effect in the order typed, the last tint
fn added(words: &[&str]) -> Option<(Vec<Effect>, Option<u16>)> {
    let (mut fx, mut hue) = (Vec::new(), None);
    for w in words {
        let m = emote::modifier(w)?;
        fx.extend(m.fx);
        hue = m.hue.or(hue);
    }
    Some((fx, hue))
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    let got = sha256(FILE.as_bytes());
    println!("emote-mods.vectors.json sha256 {got}");
    assert_eq!(
        got,
        include_str!("emote-mods.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn the_file_has_only_fields_this_runner_understands() {
    let f = file();
    known(
        f.as_object().unwrap(),
        &["about", "words", "lines"],
        "the vector file",
    );
}

#[test]
fn every_word_adds_up_as_the_vectors_say() {
    for r in rows("words") {
        let w = r["words"].as_str().unwrap();
        known(
            r.as_object().unwrap(),
            &["words", "plain", "sx", "sy", "turn", "hue", "paint"],
            w,
        );
        let words: Vec<&str> = w.split(' ').collect();
        if r["plain"] == true {
            assert!(emote::modifier(w).is_none(), "{w:?} is an ordinary word");
            continue;
        }
        let (fx, hue) = added(&words).unwrap_or_else(|| panic!("{w:?}: every word is a modifier"));
        let g = compose(&fx);
        let got = json!({
            "words": w, "sx": g.sx, "sy": g.sy, "turn": g.rot / 90, "hue": hue, "paint": paint(&fx),
        });
        assert_eq!(got, r, "{w}");
    }
}

/// the words of a vector line as the rule reads them: a gap, a modifier word
/// (also a room emote, or not), an emote of the room, or a word
fn words<'a>(line: &'a str, emotes: &[&str]) -> Vec<(Word, &'a str)> {
    line.split(' ')
        .map(|w| {
            let kind = match (
                w.is_empty(),
                emote::modifier(w).is_some(),
                emotes.contains(&w),
            ) {
                (true, ..) => Word::Gap,
                (_, true, emote) => Word::Mod { emote },
                (_, _, true) => Word::Emote,
                _ => Word::Text,
            };
            (kind, w)
        })
        .collect()
}

fn lines() -> Vec<(String, String, Vec<String>, Value)> {
    rows("lines")
        .into_iter()
        .map(|r| {
            let o = r.as_object().unwrap();
            known(o, &["name", "line", "emotes", "want"], "line");
            let s = |k: &str| o[k].as_str().unwrap().to_string();
            let emotes = o["emotes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e.as_str().unwrap().to_string())
                .collect();
            (s("name"), s("line"), emotes, o["want"].clone())
        })
        .collect()
}

#[test]
fn every_line_binds_as_the_vectors_say() {
    for (name, line, emotes, want) in lines() {
        let emotes: Vec<&str> = emotes.iter().map(String::as_str).collect();
        let got: Map<String, Value> = emote::bind(&words(&line, &emotes))
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.map(|t| (i.to_string(), t.into())))
            .collect();
        assert_eq!(Value::Object(got), want, "{name}: {line:?}");
    }
}

/// one thing the terminal draws: a word of text, or an emote layer with its look
#[derive(Debug, PartialEq)]
enum Drawn {
    Word(String),
    Layer(String, (i32, i32, u32), Vec<Effect>, Option<u16>),
}

fn layer(name: &str, fx: &[Effect], hue: Option<u16>) -> Drawn {
    let g = compose(fx);
    let rest = fx.iter().copied().filter(|f| !f.is_geometry()).collect();
    Drawn::Layer(name.into(), (g.sx, g.sy, g.rot), rest, hue)
}

/// the room of a vector line: `Rain0` is the file's overlay, the rest plain emotes
fn room(emotes: &[&str]) -> EmoteSet {
    EmoteSet::from_list(emotes.iter().map(|n| Emote {
        name: (*n).into(),
        url: format!("u/{n}"),
        provider: "7tv".into(),
        id: (*n).into(),
        animated: false,
        zero_width: *n == "Rain0",
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }))
}

#[test]
fn the_terminals_drawing_path_draws_every_line_as_the_vectors_say() {
    for (name, line, emotes, want) in lines() {
        let emotes: Vec<&str> = emotes.iter().map(String::as_str).collect();
        let ws: Vec<&str> = line.split(' ').collect();
        let to = |i: usize| {
            want.get(i.to_string())
                .and_then(Value::as_u64)
                .map(|t| t as usize)
        };
        let mut expect = Vec::new();
        for (i, w) in ws.iter().enumerate().filter(|(_, w)| !w.is_empty()) {
            let is_mod = emote::modifier(w).is_some();
            if is_mod && to(i).is_some() {
                continue;
            }
            if emotes.contains(w) {
                let bound: Vec<&str> = (0..ws.len())
                    .filter(|&k| to(k) == Some(i))
                    .map(|k| ws[k])
                    .collect();
                let (fx, hue) = added(&bound).unwrap();
                expect.push(layer(w, &fx, hue));
            } else {
                expect.push(Drawn::Word((*w).into()));
            }
        }
        let mut got = Vec::new();
        for seg in emote::segments(&line, &room(&emotes)) {
            match seg {
                Segment::Text(t) => got.extend(t.split_whitespace().map(|w| Drawn::Word(w.into()))),
                Segment::Stack(s) => {
                    for l in &s.layers {
                        got.push(layer(l.url.trim_start_matches("u/"), &l.fx, l.hue));
                    }
                }
            }
        }
        assert_eq!(got, expect, "{name}: {line:?}");
    }
}
