//! cheer words as twitch's art: a twitch line with bits asks for its room's art once, the lines already
//! drawn and the lines to come wear it, and a plain line that says a cheer word stays text. no test here
//! calls out: under test the wire is a pair of queues.

use super::*;
use crate::emote::render::EmoteStore;
use crate::layout::{layout_message, EmoteMode, Look};
use heatsync_core::cheer::{Art, HOST};
use heatsync_core::emote::EmoteSet;
use heatsync_core::proto;
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::Instant;

fn url(min: u32) -> String {
    format!("https://{HOST}/actions/cheer/dark/static/{min}/2.png")
}

fn art() -> Art {
    let t = |min: u32| json!({"min": min, "still": {"1": url(min).replace("/2.png", "/1.png"), "2": url(min)}});
    Art::parse(&json!({"prefixes": {"Cheer": [t(1), t(100), t(1000)]}})).expect("art")
}

fn live() -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.focus = 0;
    a
}

/// a twitch line in the room of the first tab, with `bits` (0 = a plain line).
fn land(a: &mut App, bits: u32, text: &str) {
    let room = a.channels[0].name.clone();
    let b = if bits > 0 {
        format!(r#","bits":{bits}"#)
    } else {
        String::new()
    };
    let raw = format!(
        r#"{{"type":"irc:message","channel":"{room}","message":{{"username":"fan","content":"{text}"{b}}}}}"#
    );
    let proto::Event::Chat(l) = proto::parse(&raw) else {
        panic!("not a chat line")
    };
    crate::feed::deliver(a, l, 1);
}

fn pic(a: &App, i: usize) -> Option<String> {
    let m = a.channels[0].messages.iter().rev().nth(i)?;
    m.refs().get("Cheer100").map(|e| e.url.clone())
}

#[test]
fn the_first_cheer_line_asks_its_room_once_and_the_art_dresses_it_and_the_next_lines() {
    let mut a = live();
    let room = a.channels[0].name.to_ascii_lowercase();
    land(&mut a, 100, "Cheer100 nice");
    land(&mut a, 100, "Cheer100 again");
    assert_eq!(a.found.cheers.asked(), std::slice::from_ref(&room), "once");
    assert!(pic(&a, 0).is_none() && pic(&a, 1).is_none(), "no art yet");

    a.found.cheers.answer(&room, Some(art()));
    crate::cheers::pump(&mut a);
    assert_eq!(pic(&a, 0), Some(url(100)), "the line on screen is dressed");
    assert_eq!(pic(&a, 1), Some(url(100)));

    land(&mut a, 100, "Cheer100 more");
    assert_eq!(
        pic(&a, 0),
        Some(url(100)),
        "a new line is dressed as it lands"
    );
    assert!(a.found.cheers.asked().is_empty(), "known room, no ask");
}

#[test]
fn a_plain_line_that_says_a_cheer_word_asks_nothing_and_stays_text() {
    let mut a = live();
    land(&mut a, 0, "Cheer100 hello");
    assert!(a.found.cheers.asked().is_empty());
    let room = a.channels[0].name.to_ascii_lowercase();
    a.found.cheers.answer(&room, Some(art()));
    crate::cheers::pump(&mut a);
    land(&mut a, 0, "Cheer100 hello");
    assert!(pic(&a, 0).is_none() && pic(&a, 1).is_none());
}

#[test]
fn an_empty_answer_backs_the_room_off_and_the_demo_asks_nothing() {
    let mut a = live();
    let room = a.channels[0].name.to_ascii_lowercase();
    land(&mut a, 100, "Cheer100 x");
    let _ = a.found.cheers.asked();
    a.found.cheers.answer(&room, None);
    crate::cheers::pump(&mut a);
    land(&mut a, 100, "Cheer100 y");
    assert!(a.found.cheers.asked().is_empty(), "backed off for a minute");

    let mut demo = crate::special::tests::app();
    land(&mut demo, 100, "Cheer100 z");
    assert!(
        demo.found.cheers.asked().is_empty(),
        "the demo never calls out"
    );
}

fn flat(rows: &[crate::layout::RowPlan]) -> String {
    rows.iter()
        .flat_map(|r| r.line.spans.iter().map(|s| s.content.as_ref()))
        .collect()
}

#[test]
fn the_amount_is_drawn_after_the_picture_in_its_tiers_colour_and_only_for_a_cheer() {
    let mut a = live();
    let room = a.channels[0].name.to_ascii_lowercase();
    a.found.cheers.answer(&room, Some(art()));
    crate::cheers::pump(&mut a);
    land(&mut a, 1500, "Cheer1500 go");
    land(&mut a, 0, "Cheer1500 go");
    let mut store = EmoteStore::test_store(8, 16);
    store.test_ready_sixel(&url(1000), &[60]);
    store.begin_frame();
    let mode = EmoteMode::Term(&store);
    let set = EmoteSet::new();
    let look = Look::default();
    let rows = |i: usize| {
        let m = a.channels[0].messages.iter().rev().nth(i).unwrap();
        layout_message(m, &set, mode, 80, &look)
    };
    let cheer = rows(1);
    assert_eq!(
        cheer.iter().map(|r| r.places.len()).sum::<usize>(),
        1,
        "one picture"
    );
    let amount = cheer
        .iter()
        .flat_map(|r| r.line.spans.iter())
        .rfind(|s| s.content.trim() == "1500")
        .expect("the amount");
    assert_eq!(amount.style, crate::palette::cheer_amount(1500));
    assert_ne!(amount.style, crate::palette::TEXT);
    assert!(flat(&cheer).contains(" go"), "the rest of the line follows");
    let plain = rows(0);
    assert!(!flat(&plain).contains("1500 1500"), "{}", flat(&plain));
    assert!(
        plain.iter().all(|r| r.places.is_empty()),
        "no picture on a plain line"
    );
}
