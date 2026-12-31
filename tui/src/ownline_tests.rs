//! your own line, "deliver us to the promised land Praying 🏜️ RainTime fog0": its two zero-width words are
//! 7tv personal emotes held in the sender's heatsync set (`/api/users/emotes/batch`, the same read the site
//! and the apps make). they draw on the line whether the set lands before the line or after it, and a live
//! colour heard for the sender first never keeps the set from being read. fakes only: no real id.

use crate::paints::Paints;
use heatsync_core::emote::{segments_fold, EmoteSet, Segment};
use heatsync_core::{Channel, Message, Platform};
use serde_json::json;
use std::collections::HashSet;

const ME: &str = "424242";
const LINE: &str = "deliver us to the promised land Praying \u{1F3DC}\u{FE0F} RainTime fog0";

fn set() -> Vec<heatsync_core::senderset::Held> {
    let row = |name: &str, id: &str| {
        json!({"custom_name": name, "url": format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "source": "7tv", "zero_width": true})
    };
    heatsync_core::senderset::parse(&json!([row("RainTime", "AAA"), row("fog0", "BBB")]), 0)
}

fn room() -> EmoteSet {
    let mut e = set()[0].emote.clone();
    e.name = "Praying".into();
    e.zero_width = false;
    e.url = "https://cdn.7tv.app/emote/CCC/1x.webp".into();
    EmoteSet::from_list([e])
}

fn own_line() -> Message {
    Message {
        platform: Platform::Twitch,
        user: "me".into(),
        text: LINE.into(),
        color: None,
        badges: Vec::new(),
        reply_to: None,
        id: None,
        gone: None,
        note: None,
        uid: Some(ME.into()),
        extra: Default::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
    }
}

/// what the line draws as: the words left as text, and the overlay words each picture took.
fn read(m: &Message, fold: bool) -> (String, Vec<Vec<String>>) {
    let mut text = String::new();
    let mut taken = Vec::new();
    for s in segments_fold(&m.text, &room(), m.refs(), fold) {
        match s {
            Segment::Text(t) => text.push_str(&t),
            Segment::Stack(s) => taken.push(s.overlays),
        }
    }
    (text, taken)
}

fn drawn(m: &Message) {
    drawn_fold(m, false);
}

fn drawn_fold(m: &Message, fold: bool) {
    let (text, taken) = read(m, fold);
    assert!(
        !text.contains("RainTime") && !text.contains("fog0"),
        "an overlay word left as text: {text:?}"
    );
    assert_eq!(
        taken.last().cloned(),
        Some(vec!["RainTime".to_string(), "fog0".to_string()]),
        "the overlays lie on the emoji before them: {taken:?}"
    );
}

fn tab(m: Message) -> [Channel; 1] {
    let mut ch = Channel::new("room", Platform::Twitch, 10);
    ch.names.note(&m);
    ch.messages.push_back(m);
    [ch]
}

#[test]
fn a_set_that_landed_before_the_line_draws_the_overlays_on_the_emoji() {
    let mut p = Paints::new();
    p.hold_for_test(ME, set());
    let mut m = own_line();
    let extra = p.sender_refs(Some(ME), &m.text, 1_000_000, true);
    m.emotes = Some(std::sync::Arc::new(EmoteSet::none().with_refs(extra)));
    drawn(&m);
}

#[test]
fn a_set_that_lands_after_the_line_redraws_it_with_the_pictures() {
    let mut p = Paints::new();
    let mut chans = tab(own_line());
    let (text, taken) = read(&chans[0].messages[0], false);
    assert!(
        text.contains("RainTime"),
        "before the set the words are text"
    );
    assert!(taken.iter().all(|t| t.is_empty()));
    p.hold_for_test(ME, set());
    assert!(p.rescan(&mut chans, &HashSet::from([ME.to_string()]), true));
    drawn(&chans[0].messages[0]);
}

#[test]
fn a_live_colour_heard_first_does_not_keep_the_senders_set_from_being_read() {
    let mut p = Paints::new();
    // the heatsync socket pushes a colour for a chatter before their line: that look holds a colour only
    p.set_color(Some(ME), &["me".to_string()], "#ff0000");
    p.want(ME);
    assert_eq!(
        p.pending_for_test(),
        [ME.to_string()],
        "the sender's emote set is still asked for"
    );
    // and what that look held stays when the batch lands
    assert_eq!(
        p.cached(ME).and_then(|l| l.color.as_deref()),
        Some("#ff0000")
    );
}

#[test]
fn a_sender_already_read_is_not_asked_again_by_every_line() {
    let mut p = Paints::new();
    p.insert_for_test(ME, Default::default());
    p.want(ME);
    assert!(p.pending_for_test().is_empty());
}

#[test]
fn the_personal_switch_off_leaves_the_words_and_the_line_said_before_the_word_was_theirs_too() {
    let mut p = Paints::new();
    p.hold_for_test(ME, set());
    assert!(p.sender_refs(Some(ME), LINE, 1_000_000, false).is_empty());
    // a word the sender got ten minutes after the line was said never draws on it
    let late = heatsync_core::senderset::parse(
        &json!([{"custom_name": "RainTime", "url": "https://cdn.7tv.app/emote/AAA/1x.webp",
            "source": "7tv", "zero_width": true, "added_at": 2_000_000u64}]),
        10_000_000,
    );
    p.hold_for_test("9", late);
    assert!(p.sender_refs(Some("9"), LINE, 1_000_000, true).is_empty());
    assert!(!p.sender_refs(Some("9"), LINE, 2_000_000, true).is_empty());
}

#[test]
fn a_set_holding_another_case_draws_on_the_word_only_while_the_case_reading_is_on() {
    // the case reading (`case_insensitive_emotes`, off by default) is the one switch for this, as for every
    // emote: the set holds "Raintime" and "Fog0", the line typed "RainTime" and "fog0"
    let mut p = Paints::new();
    let row = |name: &str, id: &str| {
        json!({"custom_name": name, "url": format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "source": "7tv", "zero_width": true})
    };
    p.hold_for_test(
        ME,
        heatsync_core::senderset::parse(&json!([row("Raintime", "AAA"), row("Fog0", "BBB")]), 0),
    );
    let mut chans = tab(own_line());
    assert!(p.rescan(&mut chans, &HashSet::from([ME.to_string()]), true));
    drawn_fold(&chans[0].messages[0], true);
    let (text, _) = read(&chans[0].messages[0], false);
    assert!(
        text.contains("RainTime"),
        "case reading off: the word stays text"
    );
}
