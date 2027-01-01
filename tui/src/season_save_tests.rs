//! holiday emotes first offers the season's own picture of a name. taking it is this line's pick and nothing
//! more: it ships with the line and is never saved to your emotes, signed in or out, whatever the setting says
//! by then. and a `/w`, `/dm` or `/r` line goes to a person, not a room: tab offers what the sent whisper draws.

use crate::app::{App, Feed, InputMode};
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::catalog::Picks;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::seasons::Season;
use std::sync::mpsc::channel;
use std::time::Instant;

const PLAIN: &str = "60a1b2c3d4e5f60718293a4b";
const XMAS: &str = "5f1a2b3c4d5e6f708192a3b4";

fn em(n: &str, id: &str) -> Emote {
    let url = format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    let mut e = heatsync_core::emote::msg_ref(n, &url, "7tv", false).unwrap();
    e.id = id.into();
    e
}

fn live(room: &[Emote], globals: &[Emote]) -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] = EmoteSet::from_list(room.iter().cloned()).into();
    a.globals = EmoteSet::from_global_list(globals.iter().cloned());
    a.focus = 0;
    a.mode = InputMode::Insert;
    a
}

fn typed(a: &mut App, text: &str) {
    for c in text.chars() {
        handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

fn offered(a: &App) -> Vec<String> {
    crate::input::local_walk(a).map_or(Vec::new(), |c| c.items().to_vec())
}

fn santa() -> Emote {
    let mut e = em("oh", XMAS);
    e.season = Some(Season::Christmas);
    e
}

/// a draft whose `oh` is the season's picture, with the plain copy it stood beside (or none)
fn season_pick(plain: Option<Emote>) -> Picks {
    let mut p = Picks::default();
    p.put(santa());
    p.set_plain("oh", plain);
    p
}

fn sent(a: &mut App, p: &Picks) {
    let s = crate::found::saves(a, p, "oh");
    crate::found::keep_picks(a, &s);
}

#[test]
fn a_season_copy_is_never_saved_its_plain_copy_is() {
    let mut a = live(&[], &[]);
    // no plain copy known: nothing
    sent(&mut a, &season_pick(None));
    assert!(a.device.entries().is_empty() && a.inventory.is_empty());
    // the plain search answer it stood beside: saved in its place, the season's own never
    sent(&mut a, &season_pick(Some(em("oh", PLAIN))));
    assert_eq!(a.device.entries().len(), 1);
    assert!(
        a.device.entries()[0].key().contains(PLAIN),
        "{:?}",
        a.device.entries()[0].key()
    );
    assert_eq!(a.inventory[0].name, "oh");
    assert!(!a.inventory[0].url.contains(XMAS));
}

#[test]
fn the_plain_copy_never_covers_a_name_you_own_or_the_room_answers() {
    // owned: unchanged
    let mut a = live(&[], &[]);
    a.inventory = vec![em("oh", "60a1b2c3d4e5f60718293a4d")];
    let before = a.inventory.clone();
    sent(&mut a, &season_pick(Some(em("oh", PLAIN))));
    assert_eq!(a.inventory, before);
    assert!(a.device.entries().is_empty());
    // the room has it
    let mut a = live(&[em("oh", "60a1b2c3d4e5f60718293a4d")], &[]);
    sent(&mut a, &season_pick(Some(em("oh", PLAIN))));
    assert!(a.device.entries().is_empty() && a.inventory.is_empty());
}

#[test]
fn a_plain_catalog_pick_is_saved_as_before_and_the_setting_changes_nothing() {
    let mut a = live(&[], &[]);
    a.holiday_first = false;
    let mut p = Picks::default();
    p.put(em("oh", PLAIN));
    sent(&mut a, &p);
    assert_eq!(a.device.entries().len(), 1);
    // the setting off since the pick: a season pick's plain copy is still saved, the season's own never
    let mut b = live(&[], &[]);
    b.holiday_first = false;
    sent(&mut b, &season_pick(Some(em("oh", PLAIN))));
    assert_eq!(b.inventory.len(), 1);
    assert!(b.inventory[0].url.contains(PLAIN));
}

#[test]
fn a_whisper_line_in_a_room_reads_no_room_for_tab() {
    let mut a = live(&[em("Zorkle", PLAIN)], &[em("Gloob", XMAS)]);
    typed(&mut a, "hi Zo");
    assert_eq!(offered(&a), ["Zorkle"], "a chat line reads the room");
    for line in ["/w amy Zo", "/dm amy Zo", "/r Zo", "/whisper amy Zo"] {
        a.line.replace_range(0, a.line.text().chars().count(), line);
        assert!(
            offered(&a).is_empty(),
            "{line}: the room's emote is not offered"
        );
    }
    a.line
        .replace_range(0, a.line.text().chars().count(), "/w amy Gl");
    assert_eq!(offered(&a), ["Gloob"], "a global is what a whisper draws");
    a.line
        .replace_range(0, a.line.text().chars().count(), "/me Zo");
    assert_eq!(offered(&a), ["Zorkle"], "/me is a room's line");
}

/// a season copy sent in december is a recent picture. the list reaches only what is held, and the season's picture
/// of a name is held nowhere (it is only ever offered, fetched), so on nov 1 and jan 1 it is no recent: nothing
/// seasonal comes back whatever the setting says. a favorite is the person's own pin and is a different list
#[test]
fn a_december_season_copy_is_no_recent_in_january() {
    use heatsync_core::emote::Shelf;
    let a = live(&[em("oh", PLAIN)], &[]);
    let key = heatsync_core::law::key_of(&santa());
    for season in [Some(Season::Christmas), None] {
        let sections =
            a.set_here()
                .browse(&[], &[], std::slice::from_ref(&key), None, season, false);
        let recent = sections.iter().find(|s| s.shelf == Shelf::Recent);
        assert!(recent.is_none_or(|s| s.rows.is_empty()), "{season:?}");
    }
}

/// the season ends with the year on the device's own clock: a season copy picked in december and still in the box
/// at the turn of the year is no pick. the line ships the room's copy, the setting is as it was, and nothing saved
/// is touched. the clock is the app's own month, pinned (december, then january)
#[test]
fn a_season_pick_left_in_the_box_over_new_year_sends_the_plain_word() {
    let mut a = live(&[em("oh", PLAIN)], &[]);
    a.holiday_first = true;
    a.month = || 12;
    a.picks = season_pick(Some(em("oh", PLAIN)));
    let url_of = |a: &App| {
        let line = a.set_here().ship("oh", &a.inventory, &a.picks.sent("oh"));
        line.refs
            .iter()
            .find(|(w, _)| w == "oh")
            .map(|(_, e)| e.url.clone())
    };
    crate::feed::tick_advance(&mut a, &mut crate::feed::Sweep::default());
    assert!(a.picks.get("oh").is_some(), "december: the pick stands");
    assert!(
        url_of(&a).is_some_and(|u| u.contains(XMAS)),
        "december: the santa copy ships"
    );
    a.month = || 1;
    crate::feed::tick_advance(&mut a, &mut crate::feed::Sweep::default());
    assert!(a.picks.get("oh").is_none(), "january: no longer a pick");
    assert!(a.picks.plain("oh").is_none());
    assert!(
        url_of(&a).is_none_or(|u| u.contains(PLAIN)),
        "january: the room's copy, never santa"
    );
    assert!(a.holiday_first, "the setting is not touched");
}

/// a plain pick (no season) is never touched by the end of a season
#[test]
fn a_plain_pick_outlives_the_season() {
    let mut a = live(&[], &[]);
    a.holiday_first = true;
    a.month = || 1;
    a.picks.put(em("oh", PLAIN));
    crate::feed::tick_advance(&mut a, &mut crate::feed::Sweep::default());
    assert!(a.picks.get("oh").is_some());
}
