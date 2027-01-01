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

// an emote of yours leaves your set: the lines you said while you held it keep its picture, live and after a
// restart, and a line said after it left is the plain word (the site's rule: removing is no eraser).

const CARDS: &str = "hi cards";
// the clock the rows are read at: a start or an end in the future of it is a clock fault and reads as unknown
const NOW: u64 = 10_000_000;

fn cards_row(extra: serde_json::Value) -> serde_json::Value {
    let mut r = json!({"custom_name": "cards", "url": "https://cdn.7tv.app/emote/MINE/1x.webp",
        "source": "extension", "added_at": 1_000_000u64});
    r.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    r
}

fn has_cards(p: &Paints, said: u64) -> bool {
    !p.sender_refs(Some(ME), CARDS, said, true).is_empty()
}

#[test]
fn a_removed_emote_keeps_its_picture_on_the_lines_said_while_it_was_held_and_not_on_later_ones() {
    let mut p = Paints::new();
    p.hold_for_test(
        ME,
        heatsync_core::senderset::parse(&json!([cards_row(json!({}))]), NOW),
    );
    assert!(has_cards(&p, 2_000_000));
    // the read after the removal no longer names it
    p.hold_for_test(ME, Vec::new());
    assert!(
        has_cards(&p, 2_000_000),
        "a line said while it was held keeps it"
    );
    assert!(
        !has_cards(&p, u64::MAX / 2),
        "a line said after it left is the word"
    );
}

#[test]
fn a_restart_reads_the_servers_last_use_and_agrees_with_the_live_tombstone() {
    // live: the tombstone our own clock wrote when the read after the removal lacked the name
    let mut live = Paints::new();
    let held = heatsync_core::senderset::parse(&json!([cards_row(json!({}))]), NOW);
    let merged = heatsync_core::senderset::merge(&held, Vec::new(), 5_000_000);
    live.hold_for_test(ME, merged);
    // restart: nothing in memory; the server's answer keeps the emote with the time it was last used
    let mut fresh = Paints::new();
    fresh.hold_for_test(
        ME,
        heatsync_core::senderset::parse(&json!([cards_row(json!({"until": 5_000_000u64}))]), NOW),
    );
    for said in [500_000u64, 1_500_000, 4_000_000, 9_000_000_000] {
        assert_eq!(
            has_cards(&live, said),
            has_cards(&fresh, said),
            "said {said}"
        );
    }
    assert!(has_cards(&live, 4_000_000) && !has_cards(&live, 9_000_000_000));
}

#[test]
fn a_room_emote_of_the_same_name_stays_whatever_happens_to_your_copy() {
    let mut p = Paints::new();
    p.hold_for_test(
        ME,
        heatsync_core::senderset::parse(&json!([cards_row(json!({}))]), NOW),
    );
    let mut room = set()[0].emote.clone();
    room.name = "cards".into();
    room.zero_width = false;
    room.url = "https://cdn.7tv.app/emote/ROOM/1x.webp".into();
    let room = EmoteSet::from_list([room]);
    let shows = |p: &Paints, said: u64| {
        let mut m = own_line();
        m.text = CARDS.into();
        let extra = p.sender_refs(Some(ME), &m.text, said, true);
        m.emotes = Some(std::sync::Arc::new(EmoteSet::none().with_refs(extra)));
        segments_fold(&m.text, &room, m.refs(), false)
            .iter()
            .filter_map(|s| match s {
                Segment::Stack(s) => s.layers.first().map(|l| l.url.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let room_url = vec!["https://cdn.7tv.app/emote/ROOM/1x.webp".to_string()];
    assert_eq!(shows(&p, 2_000_000), room_url);
    p.hold_for_test(ME, Vec::new());
    assert_eq!(
        shows(&p, 2_000_000),
        room_url,
        "before the removal: the room's"
    );
    assert_eq!(shows(&p, u64::MAX / 2), room_url, "after: still the room's");
}
