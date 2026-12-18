//! holiday emotes first: the season's own picture of a name is asked on a tab press only, in a month that
//! is a season and with the setting on, and joins the walk as the name's second row. no test here calls
//! out: under test the wire is a pair of queues.

use super::*;
use heatsync_core::emote::{Emote, EmoteSet, RefKind};
use heatsync_core::seasons::Season;
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::Instant;

const SANTA: &str = "01F6X47D7G0000374S98XE8M99";

fn em(n: &str) -> Emote {
    let mut e =
        heatsync_core::emote::msg_ref(n, &format!("https://cdn/{n}.webp"), "7tv", false).unwrap();
    e.id = n.into();
    e
}

/// a live twitch tab whose room has PogU and PogChamp, in december with the setting `on`.
fn app(on: bool) -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] = EmoteSet::from_list([em("PogU"), em("PogChamp")]).into();
    a.focus = 0;
    a.mode = InputMode::Insert;
    a.holiday_first = on;
    a.month = || 12;
    a
}

fn press(a: &mut App, code: KeyCode) {
    handle_key(a, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE));
}

fn keys(a: &mut App, text: &str) {
    for c in text.chars() {
        press(a, KeyCode::Char(c));
    }
}

/// what the route says for `name`: the santa copy, read by the real parser.
fn santa(name: &str) -> Vec<(String, Option<Emote>)> {
    let v = json!({"variants": {name: {"name": name, "provider": "7tv", "id": SANTA}}});
    heatsync_core::variants::parse(&v, Season::Christmas, &[name.to_string()])
}

fn answer(a: &mut App, found: Vec<(String, Option<Emote>)>) {
    a.found.season.answer(Season::Christmas, Some(found));
    crate::seasonask::pump(a);
}

#[test]
fn a_tab_press_asks_the_names_it_offers_once_and_never_while_typing() {
    let mut a = app(true);
    keys(&mut a, "hi pog");
    assert!(
        a.found.season.asked().is_empty(),
        "nothing is asked while typing"
    );
    press(&mut a, KeyCode::Tab);
    let asked = a.found.season.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, Season::Christmas);
    let mut names = asked[0].1.clone();
    names.sort();
    assert_eq!(
        names,
        ["PogChamp", "PogU"],
        "the emotes it offers, no chatter, no word"
    );
    // the same press again asks nothing more: a name is asked once a minute
    press(&mut a, KeyCode::Tab);
    assert!(a.found.season.asked().is_empty());
}

#[test]
fn nothing_is_asked_with_the_setting_off_or_out_of_season_or_in_the_demo() {
    let mut off = app(false);
    keys(&mut off, "pog");
    press(&mut off, KeyCode::Tab);
    assert!(off.found.season.asked().is_empty(), "setting off");
    let mut june = app(true);
    june.month = || 6;
    keys(&mut june, "pog");
    press(&mut june, KeyCode::Tab);
    assert!(june.found.season.asked().is_empty(), "not a season's month");
    // the demo's own feed: the app as the tests build it, never made live
    let mut demo = crate::special::tests::app();
    demo.emotes[0] = EmoteSet::from_list([em("PogU")]).into();
    demo.focus = 0;
    demo.mode = InputMode::Insert;
    demo.holiday_first = true;
    demo.month = || 12;
    keys(&mut demo, "pog");
    press(&mut demo, KeyCode::Tab);
    assert!(
        demo.found.season.asked().is_empty(),
        "the demo never calls out"
    );
}

#[test]
fn a_late_answer_is_the_names_second_row_and_stepping_onto_it_picks_the_santa_copy() {
    let mut a = app(true);
    keys(&mut a, "pogu");
    press(&mut a, KeyCode::Tab);
    assert_eq!(
        a.line.text(),
        "PogU ",
        "the first press lands the room's own"
    );
    assert!(a.picks.get("PogU").is_none());
    answer(&mut a, santa("PogU"));
    // the walk took it in after the cursor: nothing walked moved
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "PogU ", "the name is the same word");
    let pick = a
        .picks
        .get("PogU")
        .expect("stepping onto the santa copy picks it");
    assert_eq!((pick.id.as_str(), pick.kind), (SANTA, RefKind::Pick));
    // on round the walk gives the name back
    press(&mut a, KeyCode::Tab);
    assert!(a.picks.get("PogU").is_none());
}

#[test]
fn the_next_press_has_the_santa_copy_in_the_laws_order_before_the_plain_one() {
    let mut a = app(true);
    keys(&mut a, "pogu");
    press(&mut a, KeyCode::Tab);
    answer(&mut a, santa("PogU"));
    // a fresh walk: the box is cleared and the word typed again
    a.line.replace_range(0, a.line.text().chars().count(), "");
    a.completion = None;
    crate::found::end_walk(&mut a);
    keys(&mut a, "pogu");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "PogU ");
    assert_eq!(
        a.picks.get("PogU").map(|e| e.id.clone()),
        Some(SANTA.to_string()),
        "the santa copy stands right before the plain one"
    );
    press(&mut a, KeyCode::Tab);
    assert!(
        a.picks.get("PogU").is_none(),
        "the plain copy is next, and it is no pick"
    );
}
