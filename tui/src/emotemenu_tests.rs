//! `e` in the message cursor: the menu of the emotes on the line under it. the page opens in the browser
//! (the test opener only records it), add / remove go through the login's `/api/cli/emotes` calls (a fake
//! transport records them), rename fills the box, block files a block.

use super::*;
use crate::hsauth::testkit::{client, Fake};
use heatsync_core::emote::{msg_ref, Emote, EmoteSet};
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const ULID: &str = "01F6MQ33FG000FFJ97ZB8MWDBY";

fn em(n: &str, provider: &str, id: &str) -> Emote {
    let mut e = msg_ref(
        n,
        &format!("https://cdn.example/{provider}/{id}/2x.webp"),
        provider,
        false,
    )
    .unwrap();
    e.id = id.into();
    e
}

/// a live twitch tab, one line saying `text`, the message cursor on it. the room has PogU (7tv) and Kappa
/// (twitch's own).
fn app(text: &str) -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] =
        EmoteSet::from_list([em("PogU", "7tv", ULID), em("Kappa", "twitch", "25")]).into();
    let mut m = crate::sendmark::stand_in(heatsync_core::Platform::Twitch, "x_7", "bob", text, 1);
    m.extra.send = None;
    m.id = Some("m1".into());
    a.channels[0].record(m, 1);
    a.focus = 0;
    a.mode = InputMode::Normal;
    a
}

fn press(a: &mut App, c: char) {
    handle_key(
        a,
        crossterm::event::KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
    );
}

/// the cursor on the line, then `e`.
fn menu(a: &mut App) {
    press(a, 'v');
    assert_eq!(a.mode, InputMode::Cursor);
    press(a, 'e');
}

fn seen(f: &std::sync::Arc<Fake>) -> Vec<(String, String)> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| (s.0.clone(), s.1.clone()))
        .collect()
}

/// the fake saw `n` calls (the account's thread ran).
fn wait_for(f: &std::sync::Arc<Fake>, n: usize) {
    let t = Instant::now();
    while seen(f).len() < n {
        assert!(t.elapsed() < Duration::from_secs(5), "calls: {:?}", seen(f));
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn e_opens_the_menu_on_the_emotes_of_the_line_and_h_l_pick_between_them() {
    let mut a = app("hi PogU Kappa PogU");
    menu(&mut a);
    let m = a.emote_menu.as_ref().expect("a menu");
    assert_eq!(m.head(), "PogU 1/2");
    press(&mut a, 'l');
    assert_eq!(a.emote_menu.as_ref().unwrap().head(), "Kappa 2/2");
    press(&mut a, 'l');
    assert_eq!(a.emote_menu.as_ref().unwrap().head(), "PogU 1/2");
    press(&mut a, 'h');
    assert!(a.emote_menu.as_ref().unwrap().head().starts_with("Kappa"));
    press(&mut a, 'x');
    assert!(a.emote_menu.is_none(), "an action closes it");
    assert_eq!(a.mode, InputMode::Cursor, "and the cursor stays");
}

#[test]
fn a_line_with_no_emote_says_so_and_esc_closes_the_menu() {
    let mut a = app("hi there");
    menu(&mut a);
    assert!(a.emote_menu.is_none());
    assert_eq!(a.status.as_deref(), Some("no emote on this line"));
    let mut a = app("PogU");
    menu(&mut a);
    handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    );
    assert!(a.emote_menu.is_none());
    assert_eq!(
        a.mode,
        InputMode::Cursor,
        "esc closed the menu, not the cursor"
    );
}

#[test]
fn o_opens_its_page_on_the_providers_site_and_a_platforms_own_emote_has_none() {
    let mut a = app("PogU");
    menu(&mut a);
    press(&mut a, 'o');
    assert_eq!(
        crate::openurl::opened(),
        [format!("https://7tv.app/emotes/{ULID}")]
    );
    let mut a = app("Kappa");
    menu(&mut a);
    press(&mut a, 'o');
    assert_eq!(
        a.status.as_deref(),
        Some("that emote has no page of its own")
    );
}

#[test]
fn y_copies_the_name() {
    let mut a = app("PogU");
    menu(&mut a);
    press(&mut a, 'y');
    assert_eq!(a.status.as_deref(), Some("name copied"));
}

#[test]
fn a_adds_the_emote_on_the_line_to_your_emotes() {
    let mut a = app("PogU");
    let f = Fake::new(vec![Ok((
        200,
        json!({"success": true, "emote": {"slot_number": 4, "custom_name": "PogU"}}),
    ))]);
    a.hs = Some(client(&f));
    menu(&mut a);
    press(&mut a, 'a');
    wait_for(&f, 1);
    let sent = f.seen.lock().unwrap()[0].clone();
    assert_eq!(
        (sent.0.as_str(), sent.1.as_str()),
        ("POST", "https://h.test/api/cli/emotes")
    );
    let body = sent.3.expect("a body");
    assert_eq!(body["emoteName"], "PogU");
    assert_eq!(body["source"], "7tv");
    assert_eq!(body["sourceId"], ULID);
    // signed out: it is saved on this device, nothing called
    let mut b = app("PogU");
    menu(&mut b);
    press(&mut b, 'a');
    assert_eq!(b.status.as_deref(), Some("saved PogU"));
    assert!(b.inventory.iter().any(|e| e.name == "PogU"));
}

#[test]
fn r_and_x_are_for_your_own_emotes_only() {
    let mut a = app("PogU");
    menu(&mut a);
    press(&mut a, 'r');
    assert!(
        a.status
            .as_deref()
            .is_some_and(|s| s.contains("you don't have")),
        "{:?}",
        a.status
    );
    assert_eq!(a.mode, InputMode::Cursor);
    let mut a = app("PogU");
    menu(&mut a);
    press(&mut a, 'x');
    assert!(a
        .status
        .as_deref()
        .is_some_and(|s| s.contains("you don't have")));
}

#[test]
fn r_fills_the_box_for_the_new_name_and_x_removes_it_from_your_emotes() {
    let mut a = app("PogU");
    a.inventory = vec![em("PogU", "7tv", ULID)];
    menu(&mut a);
    press(&mut a, 'r');
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "/emote mv PogU ");
    assert_eq!(a.line.cursor(), 15);

    let mut a = app("PogU");
    a.inventory = vec![em("PogU", "7tv", ULID)];
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"emotes": [{"slot_number": 7, "custom_name": "PogU", "source": "7tv"}]}),
        )),
        Ok((200, json!({"success": true}))),
    ]);
    a.hs = Some(client(&f));
    menu(&mut a);
    press(&mut a, 'x');
    wait_for(&f, 2);
    assert_eq!(
        seen(&f),
        [
            (
                "GET".to_string(),
                "https://h.test/api/cli/emotes".to_string()
            ),
            (
                "DELETE".to_string(),
                "https://h.test/api/cli/emotes/7".to_string()
            )
        ]
    );
}

#[test]
fn x_removes_a_saved_picture_the_room_draws_at_another_size() {
    // mellen 01-01: `cards`, saved from the extension (the account files its source as "extension", its id
    // is the server's hash), drawn as the room's copy of the same 7tv picture: the menu said it was not his
    let mine = "https://cdn.7tv.app/emote/01G1PZV2BG0009P4EEGHN9X79F/1x.webp";
    let room = "https://cdn.7tv.app/emote/01G1PZV2BG0009P4EEGHN9X79F/4x.webp";
    let set = || {
        let mut e = msg_ref("cards", room, "7tv", false).unwrap();
        e.id = "01G1PZV2BG0009P4EEGHN9X79F".into();
        EmoteSet::from_list([e])
    };
    let mut a = app("cards");
    a.emotes[0] = set().into();
    a.inventory = vec![{
        let mut e = msg_ref("cards", mine, "extension", false).unwrap();
        e.id = "31f2056c481f80a78e86118b91b217f7daf8acfb7a503848d92d6bc0d9e76194".into();
        e
    }];
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"emotes": [{"slot_number": 4, "custom_name": "cards", "source": "extension"}]}),
        )),
        Ok((200, json!({"success": true}))),
    ]);
    a.hs = Some(client(&f));
    menu(&mut a);
    press(&mut a, 'x');
    assert!(!a
        .status
        .as_deref()
        .is_some_and(|s| s.contains("you don't have")));
    wait_for(&f, 2);
    assert_eq!(seen(&f)[1].0, "DELETE");
    // another picture under the word is not his
    let mut b = app("cards");
    b.emotes[0] = set().into();
    b.inventory = vec![{
        let mut e = msg_ref(
            "cards",
            "https://cdn.7tv.app/emote/01ZZZZZZZZZZZZZZZZZZZZZZZZ/1x.webp",
            "extension",
            false,
        )
        .unwrap();
        e.id = "other".into();
        e
    }];
    menu(&mut b);
    press(&mut b, 'x');
    assert!(b
        .status
        .as_deref()
        .is_some_and(|s| s.contains("you don't have")));
}

#[test]
fn f_pins_the_emote_and_f_again_takes_it_off() {
    // the same favorites the emote list keeps (one store, this machine's, the account's behind it)
    let mut a = app("PogU");
    assert!(!crate::shelf::pinned(&a, &em("PogU", "7tv", ULID)));
    menu(&mut a);
    press(&mut a, 'f');
    assert_eq!(a.status.as_deref(), Some("PogU added to favorites"));
    assert!(crate::shelf::pinned(&a, &em("PogU", "7tv", ULID)));
    assert!(a.emote_menu.is_none());
    // the menu says what f would do now
    press(&mut a, 'e');
    assert_eq!(crate::emotemenu::fav_words(&a), "draw.h_unfavorite");
    press(&mut a, 'f');
    assert_eq!(a.status.as_deref(), Some("PogU removed from favorites"));
    assert!(!crate::shelf::pinned(&a, &em("PogU", "7tv", ULID)));
    press(&mut a, 'e');
    assert_eq!(crate::emotemenu::fav_words(&a), "draw.h_favorite");
}

#[test]
fn b_blocks_the_one_the_menu_points_at() {
    // the block store is process-wide: an emote of this test's own
    let mut a = app("PogU Kappa");
    a.emotes[0] = EmoteSet::from_list([
        em("PogU", "7tv", "01F6MQ33FG000FFJ97ZB8MWDB1"),
        em("MenuBlockMe", "7tv", "01F6MQ33FG000FFJ97ZB8MWDB2"),
    ])
    .into();
    a.channels[0].messages.clear();
    let mut m = crate::sendmark::stand_in(
        heatsync_core::Platform::Twitch,
        "x_7",
        "bob",
        "PogU MenuBlockMe",
        1,
    );
    m.extra.send = None;
    a.channels[0].record(m, 1);
    menu(&mut a);
    press(&mut a, 'l');
    press(&mut a, 'b');
    assert!(
        a.status
            .as_deref()
            .is_some_and(|s| s.contains("MenuBlockMe")),
        "{:?}",
        a.status
    );
    assert!(heatsync_core::block::is_blocked(&em(
        "MenuBlockMe",
        "7tv",
        "01F6MQ33FG000FFJ97ZB8MWDB2"
    )));
    assert!(!heatsync_core::block::is_blocked(&em(
        "PogU",
        "7tv",
        "01F6MQ33FG000FFJ97ZB8MWDB1"
    )));
}

/// the footer's source plate: the words of `source_of`, a solid fill in the source's colour, black text.
#[test]
fn the_footer_says_the_source_as_a_filled_plate_in_its_colour() {
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;
    let mut a = app("hi PogU Kappa");
    menu(&mut a);
    let row = |a: &App| {
        let mut t = Terminal::new(TestBackend::new(100, 1)).unwrap();
        t.draw(|f| crate::draw::draw_footer(f, f.area(), a, 1, &[]))
            .unwrap();
        t.backend().buffer().clone()
    };
    // the cell of the plate's first letter, found by its words
    let plate = |a: &App, word: &str| {
        let b = row(a);
        let text: String = (0..100).map(|x| b[(x, 0)].symbol()).collect();
        let at = text.find(&format!(" {word} ")).expect(&text) + 1;
        (b[(at as u16, 0)].fg, b[(at as u16, 0)].bg, text)
    };
    let (fg, bg, text) = plate(&a, "7tv");
    assert_eq!((fg, bg), (Color::Black, Color::Cyan), "{text}");
    assert!(text.contains("PogU 1/2"), "{text}");
    press(&mut a, 'l');
    let (fg, bg, text) = plate(&a, "twitch");
    assert_eq!((fg, bg), (Color::Black, crate::palette::TWITCH), "{text}");
}
