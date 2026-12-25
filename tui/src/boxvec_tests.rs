//! runs core/tests/box.vectors.json against the terminal's message box: typed keys, the text the box
//! holds after each one, and the line as the row draws it. the file is the site's contract (vendored byte
//! for byte by scripts/sync-emote-vectors.sh, its pin held by core/tests/box_vectors.rs). the terminal's box
//! is text, so what a box "draws" (a picture, a stack, a strip) is never asked of it: its keys, its text and
//! its row are. a case the terminal differs on is a GAP below, and the runner asserts it is STILL one, so a
//! fix turns it red until the line is moved to Run. a field or case the runner does not know is a failure.

use super::*;
use heatsync_core::emote::{Emote, EmoteSet, Segment};
use serde_json::Value;
use std::sync::mpsc::channel;
use std::time::Instant;

const FILE: &str = heatsync_core::vectors::BOX;

/// what the terminal does with a case.
enum Mine {
    /// every key, text and row of it must come out as the file says
    Run,
    /// the terminal differs, and says so here; the run must still differ
    Gap(&'static str),
    /// the case is about something the terminal has no such thing as
    Na(&'static str),
}

fn mine(id: &str) -> Mine {
    match id {
        "held-overlay-tab"
        | "tab-through-zero-name"
        | "keycap-not-overlay"
        | "lone-emoji-overlay"
        | "emoji-overlay-stack" => Mine::Run,
        "emoji-overlay-on-emote" => Mine::Gap(
            "a text terminal cannot lay a glyph on a picture: the emoji is drawn beside the emote, the 0 never shown (the test below)",
        ),
        "catalog-only-base" => Mine::Run,
        "twitch-own-box-zero-name" => Mine::Na("twitch's own box is the extension's"),
        "me-line" => Mine::Na("the archive is the site's server"),
        "phone-strip-modifier" | "phone-strip-tint" | "phone-strip-late-set" => {
            Mine::Na("the terminal has no phone preview strip")
        }
        other => panic!("{other}: a case this runner has no verdict for"),
    }
}

const CASE_FIELDS: &[&str] = &[
    "id", "name", "world", "steps", "sent", "apps", "native", "archive",
];
const STEP_FIELDS: &[&str] = &["type", "key", "caret", "land", "box", "text", "strip"];
const APPS: &[&str] = &["site", "ext", "desktop", "all"];

fn emote(n: &str, zero: bool) -> Emote {
    let mut e =
        heatsync_core::emote::msg_ref(n, &format!("https://cdn/{n}.webp"), "7tv", zero).unwrap();
    e.id = n.into();
    e
}

fn press(a: &mut App, code: KeyCode) {
    let m = if code == KeyCode::BackTab {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(a, crossterm::event::KeyEvent::new(code, m));
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap_or(&Vec::new())
        .iter()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect()
}

/// the value of a field that is one value for every app or `{site, ext, desktop, all}`: the terminal is
/// asked what `all` says, never what one app's own box draws.
fn all_of<'a>(v: &'a Value, at: &str) -> Option<&'a Value> {
    match v.as_object() {
        Some(o) if !o.is_empty() && o.keys().all(|k| APPS.contains(&k.as_str())) => o.get("all"),
        Some(o) if o.keys().any(|k| APPS.contains(&k.as_str())) => {
            panic!("{at}: a mix of app names and other fields")
        }
        _ => Some(v),
    }
}

/// every search the box made is answered as the site's mock does: the catalog names that hold the query.
fn answer_searches(a: &mut App, catalog: &[String]) -> Vec<String> {
    let asked = a.found.asked_words();
    for q in &asked {
        let q = q.clone();
        let rows: Vec<Value> = catalog
            .iter()
            .filter(|n| n.to_lowercase().contains(&q.to_lowercase()))
            .enumerate()
            .map(|(i, n)| {
                serde_json::json!({"name": n, "id": format!("01F6X47D7G0000374S98XE8M{i:02}"), "pop": 1, "cw_cats": [], "nsfw": false})
            })
            .collect();
        let hits =
            heatsync_core::catalog::parse(&serde_json::json!({"results": {"7tv": rows}}), &q);
        a.found.answer(&q, Some(hits));
        crate::found::pump(a);
    }
    asked
}

/// one stack as the file counts it: the emoji it stands on (none on an emote), its pictures, the emoji over it.
type Stack = (Option<String>, usize, Vec<String>);

/// the stacks of the sent line as the file counts them: the emote stacks, then the emoji ones.
fn stacks_of(line: &str, segs: &[Segment]) -> Vec<Stack> {
    segs.iter()
        .filter_map(|g| match g {
            Segment::Stack(st) => Some((None, st.layers.len(), Vec::new())),
            Segment::Text(_) => None,
        })
        .chain(
            heatsync_core::emote::emoji_stacks(line)
                .into_iter()
                .map(|s| (Some(s.base), 0, s.over)),
        )
        .collect()
}

/// one case against the real box and the real row: Err names the first thing that came out differently.
fn run(c: &Value) -> Result<(), String> {
    let id = c["id"].as_str().unwrap();
    let w = &c["world"];
    let zero = strs(&w["zeroWidth"]);
    let catalog = strs(&w["catalog"]);
    let room: Vec<Emote> = strs(&w["room"])
        .iter()
        .map(|n| emote(n, zero.contains(n)))
        .collect();
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] = EmoteSet::from_list(room).into();
    a.focus = 0;
    a.mode = InputMode::Insert;
    // the file is about what tab does with the answers it asks for: typed keys ask nothing here
    a.found.typing = false;
    for (i, s) in c["steps"].as_array().unwrap().iter().enumerate() {
        let at = format!("{id} step {}", i + 1);
        for k in s.as_object().unwrap().keys() {
            assert!(
                STEP_FIELDS.contains(&k.as_str()),
                "{at}: \"{k}\" is not a field this runner understands"
            );
        }
        if let Some(t) = s.get("type").and_then(Value::as_str) {
            for ch in t.chars() {
                press(&mut a, KeyCode::Char(ch));
            }
        } else if let Some(k) = s.get("key").and_then(Value::as_str) {
            match k {
                "Tab" => press(&mut a, KeyCode::Tab),
                "ShiftTab" => press(&mut a, KeyCode::BackTab),
                other => panic!("{at}: a key this runner does not know: {other}"),
            }
            answer_searches(&mut a, &catalog);
        } else if let Some(k) = s.get("caret").and_then(Value::as_str) {
            press(
                &mut a,
                match k {
                    "left" => KeyCode::Left,
                    "right" => KeyCode::Right,
                    other => panic!("{at}: a caret this runner does not know: {other}"),
                },
            );
        } else if s.get("land").is_none() {
            panic!("{at}: a step with no type, key, caret or land");
        }
        // the box's text (a trailing space is ignored); what the box draws is not the terminal's to say
        if let Some(want) = s.get("text").and_then(|t| all_of(t, &at)) {
            let want = want.as_str().ok_or(format!("{at}: text is not a string"))?;
            let got = a.line.text();
            if got.trim_end() != want.trim_end() {
                return Err(format!(
                    "{at}: the box holds {got:?}, the file says {want:?}"
                ));
            }
        }
    }
    // the line as the row draws it: its stacks (the emoji ones are the file's to name, the row has none)
    let sent = &c["sent"];
    let line = a.line.text();
    let line = line.trim_end();
    let want_line = sent["line"].as_str().unwrap();
    if line != want_line {
        return Err(format!("the box holds {line:?}, the line is {want_line:?}"));
    }
    let refs = EmoteSet::from_list(a.picks.sent(line));
    let room = a.emotes[0].clone();
    let segs = heatsync_core::emote::segments_with(line, &room, &refs);
    let want: Vec<Stack> = sent["stacks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["emoji"].as_str().map(str::to_string),
                s["pics"].as_u64().unwrap() as usize,
                strs(&s["over"]),
            )
        })
        .collect();
    if stacks_of(line, &segs) != want {
        return Err(format!(
            "the row draws {:?}, the file says {want:?}",
            stacks_of(line, &segs)
        ));
    }
    // a line that holds no emote shows its words: the 0 after a lone emoji goes, a keycap stays
    if let Some(shows) = sent.get("shows").and_then(Value::as_str) {
        let drawn: String = segs
            .iter()
            .map(|g| match g {
                Segment::Text(t) => t.clone(),
                Segment::Stack(st) => st.base.clone(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        if drawn != shows {
            return Err(format!("the row shows {drawn:?}, the file says {shows:?}"));
        }
    }
    Ok(())
}

#[test]
fn every_box_case_comes_out_as_the_site_says_or_is_a_gap_that_still_is_one() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    assert_eq!(
        f["version"], 1,
        "a version of the file this runner does not know"
    );
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 10, "only {} cases", cases.len());
    let (mut ran, mut gaps, mut nas) = (0, 0, 0);
    for c in cases {
        for k in c.as_object().expect("a case is an object").keys() {
            assert!(
                CASE_FIELDS.contains(&k.as_str()),
                "\"{k}\" is not a case field this runner knows"
            );
        }
        let id = c["id"].as_str().expect("id");
        match mine(id) {
            Mine::Run => {
                ran += 1;
                if let Err(e) = run(c) {
                    panic!("{id}: {e}");
                }
            }
            Mine::Gap(why) => {
                gaps += 1;
                assert!(
                    run(c).is_err(),
                    "{id} is no longer a gap ({why}): move it to Run"
                );
            }
            Mine::Na(why) => {
                nas += 1;
                assert!(!why.is_empty());
            }
        }
    }
    assert_eq!(
        (ran, gaps, nas),
        (6, 1, 5),
        "a case was added or moved: say what the terminal does with it"
    );
}

#[test]
fn tab_on_a_name_ending_in_0_asks_the_search_for_the_name_without_it() {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] = EmoteSet::from_list([emote("Kappa", false)]).into();
    a.focus = 0;
    a.mode = InputMode::Insert;
    a.found.typing = false;
    for ch in "Kappa ".chars().chain("Name0".chars()) {
        press(&mut a, KeyCode::Char(ch));
    }
    press(&mut a, KeyCode::Tab);
    // the word is left as typed; the find is the draft's pick, and leaves the box with its word
    let asked = answer_searches(&mut a, &["Name".to_string()]);
    assert_eq!(asked, ["name"]);
    assert_eq!(a.line.text().trim_end(), "Kappa Name0");
    assert!(a.picks.get("Name").is_some());
    a.picks.prune("Kappa");
    assert!(a.picks.get("Name").is_none());
}

/// a case the site's box.vectors.json does not hold yet (the lead passes it on so the shared file gains it): an
/// emoji with a 0 laid on an EMOTE. the row draws the emoji beside the picture, never the 0 as text, and the
/// line that is sent is as typed. run through the same runner as the file's own cases.
#[test]
fn an_emoji_laid_on_an_emote_is_drawn_beside_it_without_the_0_and_sent_as_typed() {
    let case = serde_json::json!({
        "id": "emoji-overlay-on-emote",
        "name": "an emoji + 0 after an emote draws the emoji beside the picture, the 0 never shown",
        "world": {"room": ["Kappa"]},
        "steps": [{"type": "Kappa \u{1F525}0", "text": "Kappa \u{1F525}0"}],
        "sent": {"line": "Kappa \u{1F525}0", "stacks": [{"pics": 1, "over": []}], "shows": "Kappa \u{1F525}"},
    });
    run(&case).unwrap();
}
