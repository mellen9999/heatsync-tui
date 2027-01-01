//! tab on a bare word or `@word` reaches every name the tab has seen, not the newest 50: a name that spoke long
//! ago, or only sits in the history, follows the emotes; `@` offers it at once. a merged tab counts every leg.

use crate::app::{App, InputMode};
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{Channel, Platform};

fn em(n: &str, id: &str) -> Emote {
    let url = format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    let mut e = heatsync_core::emote::msg_ref(n, &url, "7tv", false).unwrap();
    e.id = id.into();
    e
}

fn said(a: &mut App, platform: Platform, user: &str, ts: u64) {
    let mut m = crate::sendmark::stand_in(platform, "x_7", user, "hi", 1);
    m.extra.send = None;
    m.extra.ts = ts;
    m.extra.said_ms = ts * 1000;
    a.channels[0].record(m, 1);
}

/// a busy merged tab (twitch + kick + youtube): `sleepyshaman___` spoke on kick, `age` seconds ago, and 400
/// others (twitch and youtube) have spoken since
fn busy(age: u64) -> App {
    let mut a = crate::special::tests::app();
    a.channels[0] = Channel::new("x_7", Platform::Twitch, 1000);
    a.emotes[0] = EmoteSet::from_list([
        em("sleepyshA", "60a1b2c3d4e5f60718293a4b"),
        em("sleepyshB", "60a1b2c3d4e5f60718293a4c"),
    ])
    .into();
    a.focus = 0;
    a.mode = InputMode::Insert;
    let now = crate::clock::now_secs();
    said(&mut a, Platform::Kick, "sleepyshaman___", now - age);
    for i in 0..400 {
        let platform = if i % 2 == 0 {
            Platform::Twitch
        } else {
            Platform::Youtube
        };
        said(&mut a, platform, &format!("viewer{i}"), now - 5);
    }
    said(&mut a, Platform::Twitch, "sleepyshfan", now - 5);
    a
}

fn walk(a: &mut App, word: &str) -> Vec<String> {
    let n = a.line.text().chars().count();
    a.line.replace_range(0, n, word);
    crate::input::local_walk(a).map_or(Vec::new(), |c| c.items().to_vec())
}

#[test]
fn a_name_heard_long_ago_follows_the_emotes_and_the_lately_spoken() {
    // half an hour ago, and with only history (a backfilled line) the same: older than ten minutes
    let mut a = busy(30 * 60);
    let items = walk(&mut a, "sleepysh");
    let at = |n: &str| items.iter().position(|x| x == n);
    let old = at("sleepyshaman___").unwrap_or_else(|| panic!("the old name is offered: {items:?}"));
    let last = ["sleepyshA", "sleepyshB", "sleepyshfan"]
        .iter()
        .map(|n| at(n).unwrap_or_else(|| panic!("{n} is offered: {items:?}")))
        .max()
        .unwrap();
    assert!(
        old > last,
        "older names come after the emotes and the people who spoke lately: {items:?}"
    );
}

#[test]
fn at_offers_every_name_seen_the_lately_spoken_first() {
    let mut a = busy(3 * 3600);
    let items = walk(&mut a, "@sleepysh");
    assert_eq!(items, ["@sleepyshfan", "@sleepyshaman___"]);
    // a name beyond the newest 50 is there too
    assert_eq!(
        walk(&mut a, "@viewer39").len(),
        11,
        "viewer39 and viewer390..399"
    );
}

#[test]
fn a_name_a_minute_old_is_still_one_of_the_people_who_spoke_lately() {
    let mut a = busy(60);
    let items = walk(&mut a, "sleepysh");
    assert_eq!(
        items,
        ["sleepyshA", "sleepyshB", "sleepyshaman___", "sleepyshfan"]
    );
}

#[test]
fn a_press_in_a_huge_tab_gathers_a_bounded_list() {
    let mut a = busy(3 * 3600);
    for i in 0..3000 {
        said(&mut a, Platform::Twitch, &format!("zz{i}"), 1);
    }
    assert!(walk(&mut a, "@zz").len() <= 2000);
}

#[test]
fn the_key_path_tab_reaches_it_with_one_more_press() {
    let mut a = busy(3 * 3600);
    a.line.replace_range(0, 0, "sleepysh");
    let mut seen = Vec::new();
    for _ in 0..4 {
        handle_key(&mut a, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        seen.push(a.line.text().trim().to_string());
    }
    assert!(seen.iter().any(|s| s == "sleepyshaman___"), "{seen:?}");
}
