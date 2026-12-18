//! `/nuke`: what it reads, what it picks, and that it asks before a single delete goes out.

use super::handle_key;
use super::nuke::{targets, MAX};
use crate::app::{App, Feed, InputMode};
use crate::hsauth::testkit::{client, Fake};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Channel, Message, Platform};
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// a line said in #xqc with `id`, landed at unix second `ts`.
fn line(p: Platform, user: &str, text: &str, id: &str, ts: u64) -> Message {
    let mut m = crate::sendmark::stand_in(p, "xqc", user, text, 1);
    m.extra.send = None;
    m.extra.channel = "xqc".into();
    m.id = Some(id.into());
    m.extra.ts = ts;
    m
}

const NOW: u64 = 1_800_000_000;

#[test]
fn it_takes_the_lines_that_still_stand_said_lately_with_the_word_oldest_first() {
    let mut ch = Channel::new("xqc", Platform::Twitch, 500);
    let mut gone = line(Platform::Twitch, "c", "SPAM", "3", NOW - 4);
    gone.gone = Some(String::new());
    let mut local = line(Platform::Twitch, "d", "spam", "4", NOW - 3);
    local.extra.local = true;
    for m in [
        line(Platform::Twitch, "a", "old spam", "1", NOW - 60),
        line(Platform::Twitch, "b", "buy SpAm now", "2", NOW - 5),
        gone,
        local,
        line(Platform::Twitch, "e", "hello", "5", NOW - 2),
        line(Platform::Twitch, "f", "spam again", "6", NOW - 1),
        line(Platform::Twitch, "f", "spam again", "6", NOW - 1),
    ] {
        ch.record(m, 1);
    }
    let (got, yt) = targets(&ch, "spam", 30, NOW);
    let ids: Vec<&str> = got.iter().map(|t| t.2.as_str()).collect();
    assert_eq!(ids, ["2", "6"]);
    assert!(got.iter().all(|t| t.0 == Platform::Twitch && t.1 == "xqc"));
    assert!(!yt);
    assert_eq!(targets(&ch, "spam", 300, NOW).0.len(), 3, "a wider window");
}

#[test]
fn youtube_lines_stay_and_are_named() {
    let mut ch = Channel::new("xqc", Platform::Youtube, 50);
    ch.record(line(Platform::Youtube, "a", "spam", "y1", NOW - 1), 1);
    let (got, yt) = targets(&ch, "spam", 30, NOW);
    assert!(got.is_empty());
    assert!(yt);
}

fn live(f: &std::sync::Arc<Fake>) -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.hs = Some(client(f));
    a.focus = 0;
    let now = crate::clock::now_secs();
    for (u, t, id) in [
        ("a", "spam spam", "m1"),
        ("b", "fine", "m2"),
        ("c", "SPAM", "m3"),
    ] {
        a.channels[0].record(line(Platform::Twitch, u, t, id, now), 1);
    }
    a
}

fn key(a: &mut App, code: KeyCode) {
    handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

fn send(a: &mut App, text: &str) {
    a.mode = InputMode::Insert;
    a.line.replace_range(0, a.line.text().chars().count(), text);
    key(a, KeyCode::Enter);
}

#[test]
fn it_counts_and_asks_then_the_same_line_again_deletes_each_one() {
    let ok = || Ok((200, json!({"ok": true})));
    let f = Fake::new(vec![ok(), ok()]);
    let mut a = live(&f);
    send(&mut a, "/nuke spam");
    let ask = trf(
        "input.nuke_ask",
        &[("n", "2"), ("term", "spam"), ("chan", "xqc")],
    );
    assert_eq!(a.status.as_deref(), Some(ask.as_str()));
    assert!(
        f.seen.lock().unwrap().is_empty(),
        "nothing goes before the answer"
    );
    assert_eq!(
        a.line.text(),
        "/nuke spam",
        "the draft stays for the answer"
    );
    key(&mut a, KeyCode::Enter);
    let note = a
        .hs_notes
        .recv_timeout(Duration::from_secs(5))
        .expect("note");
    assert_eq!(
        note.text,
        trf(
            "input.nuke_done",
            &[("n", "2"), ("total", "2"), ("term", "spam")]
        )
    );
    let seen = f.seen.lock().unwrap();
    let targets: Vec<&str> = seen
        .iter()
        .map(|s| {
            assert_eq!(
                (s.0.as_str(), s.1.as_str()),
                ("POST", "https://h.test/api/cli/mod")
            );
            s.3.as_ref().unwrap()["message_id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(targets, ["m1", "m3"]);
    assert!(a.line.text().is_empty());
    assert!(a.nuke_ask.is_none());
}

#[test]
fn any_other_key_takes_the_question_back() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    send(&mut a, "/nuke spam");
    assert!(a.nuke_ask.is_some());
    key(&mut a, KeyCode::Char(' '));
    key(&mut a, KeyCode::Backspace);
    assert!(a.nuke_ask.is_none());
    key(&mut a, KeyCode::Enter);
    assert!(
        f.seen.lock().unwrap().is_empty(),
        "enter asks again, it does not delete"
    );
    assert!(a.nuke_ask.is_some());
}

#[test]
fn a_tab_with_nothing_to_take_says_so_and_the_demo_takes_nothing() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    send(&mut a, "/nuke nothere 10");
    let none = trf("input.nuke_none", &[("term", "nothere"), ("secs", "10")]);
    assert_eq!(a.status.as_deref(), Some(none.as_str()));
    let mut d = crate::special::tests::app();
    send(&mut d, "/nuke spam");
    assert_eq!(d.status.as_deref(), Some(tr("input.status_demo_mod")));
}

#[test]
fn a_wave_past_the_cap_takes_its_oldest_and_says_how_many_of_how_many() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    a.channels[0] = Channel::new("xqc", Platform::Twitch, 500);
    let now = crate::clock::now_secs();
    for i in 0..MAX + 20 {
        a.channels[0].record(
            line(Platform::Twitch, "w", "spam", &format!("w{i}"), now),
            1,
        );
    }
    send(&mut a, "/nuke spam");
    let n = format!("{MAX}/{}", MAX + 20);
    let ask = trf(
        "input.nuke_ask",
        &[("n", &n), ("term", "spam"), ("chan", "xqc")],
    );
    assert_eq!(a.status.as_deref(), Some(ask.as_str()));
}
