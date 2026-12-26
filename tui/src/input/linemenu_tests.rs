//! enter in the message cursor opens the line's menu: what shows for which line, and that a row does
//! exactly what its key does.

use super::handle_key;
use crate::app::{App, Feed, InputMode};
use crate::hsauth::testkit::{client, Fake};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::{Channel, Platform};
use serde_json::json;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn key(a: &mut App, code: KeyCode) {
    handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

fn press(a: &mut App, c: char) {
    let mods = if c.is_uppercase() {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(a, KeyEvent::new(KeyCode::Char(c), mods));
}

/// the demo feed, one line by bob with `text` in tab 0 (twitch x_7), the cursor on it.
fn on_line(text: &str) -> App {
    let mut a = app();
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", text, 1);
    m.extra.send = None;
    m.id = Some("m1".into());
    a.channels[0].record(m, 1);
    a.focus = 0;
    press(&mut a, 'v');
    assert_eq!(a.mode, InputMode::Cursor);
    a
}

/// live, with a heatsync login on `fake`, bob's line in a twitch room, the cursor on it.
fn live_line(fake: &Arc<Fake>) -> App {
    let mut a = app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.hs = Some(client(fake));
    a.channels.push(Channel::new("room", Platform::Twitch, 10));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    a.focus = a.channels.len() - 1;
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "room", "Bob", "hi there", 1);
    m.extra.send = None;
    m.id = Some("m1".into());
    a.channels[a.focus].record(m, 1);
    press(&mut a, 'v');
    a
}

fn ids(a: &App) -> Vec<&'static str> {
    a.tab_pick
        .as_ref()
        .filter(|p| p.is_menu())
        .map(|p| p.menu_ids())
        .unwrap_or_default()
}

fn screen(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..20)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect())
        .collect()
}

#[test]
fn enter_on_a_chat_line_opens_its_menu_and_the_footer_says_so_first() {
    let mut a = on_line("hi there https://example.com/a");
    assert!(
        screen(&a).last().unwrap().contains("enter menu"),
        "the cursor's footer names the menu"
    );
    key(&mut a, KeyCode::Enter);
    assert_eq!(
        ids(&a),
        [
            "card",
            "reply",
            "mention",
            "copy_name",
            "copy_message",
            "copy_to_input",
            "copy_link",
            "open",
            "mute",
            "block",
            "report",
            "whisper",
            "follow",
            "quote"
        ],
        "no login here: no mod rows"
    );
    let s = screen(&a);
    let all = s.join("\n");
    assert!(
        all.contains(" c  user card") && all.contains(" r  reply"),
        "{all}"
    );
    assert!(all.contains(" o  open a link"), "{all}");
    let foot = s.last().unwrap();
    assert!(
        foot.contains("enter pick") && foot.contains("esc close"),
        "{foot}"
    );
}

#[test]
fn a_row_does_what_its_key_does_picked_by_enter_or_by_its_key() {
    let mut a = on_line("hi there");
    key(&mut a, KeyCode::Enter);
    // walk to whisper: card reply copy_name copy_message copy_to_input (copy_link) mute block whisper
    let at = ids(&a).iter().position(|i| *i == "whisper").unwrap();
    for _ in 0..at {
        press(&mut a, 'j');
    }
    key(&mut a, KeyCode::Enter);
    assert!(a.tab_pick.is_none(), "a pick closes the menu");
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "/w bob ", "the same as w");

    let mut a = on_line("hi there");
    key(&mut a, KeyCode::Enter);
    press(&mut a, 'm');
    assert!(a.tab_pick.is_none());
    assert!(a
        .people
        .is_muted(Platform::Twitch, "bob", crate::clock::now_ms()));
    assert_eq!(a.mode, InputMode::Cursor, "the cursor stays, as after m");
}

#[test]
fn esc_closes_it_and_a_key_that_is_no_row_does_nothing_behind_it() {
    let mut a = on_line("hi there");
    key(&mut a, KeyCode::Enter);
    // not a row of this menu (no mod rows without a login): T, X, d and G change nothing
    for c in ['T', 'X', 'd', 'G', 'z'] {
        press(&mut a, c);
    }
    assert!(a.tab_pick.as_ref().is_some_and(|p| p.is_menu()), "still up");
    assert!(a.ban_ask.is_none());
    assert_eq!(a.mode, InputMode::Cursor);
    key(&mut a, KeyCode::Esc);
    assert!(a.tab_pick.is_none());
    assert_eq!(
        a.mode,
        InputMode::Cursor,
        "esc closes the menu, not the cursor"
    );
    assert!(!a
        .people
        .is_muted(Platform::Twitch, "bob", crate::clock::now_ms()));
}

#[test]
fn a_login_adds_the_mod_rows_last_and_the_ban_row_is_the_second_x() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live_line(&f);
    key(&mut a, KeyCode::Enter);
    let rows = ids(&a);
    assert_eq!(
        &rows[rows.len() - 4..],
        ["delete_message", "timeout", "ban", "pin"]
    );
    // the ban row asks, as X does; opening the menu again does not take the question back
    press(&mut a, 'X');
    assert!(a.ban_ask.is_some(), "asked");
    key(&mut a, KeyCode::Enter);
    assert!(a.ban_ask.is_some(), "the menu's enter is no answer");
    let at = ids(&a).iter().position(|i| *i == "ban").unwrap();
    for _ in 0..at {
        key(&mut a, KeyCode::Down);
    }
    key(&mut a, KeyCode::Enter);
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let sent: Vec<_> = f
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.1.ends_with("/api/cli/mod"))
        .filter_map(|s| s.3.clone())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["action"], "ban");
    assert_eq!(sent[0]["target"], "bob");
}

#[test]
fn an_event_row_offers_only_a_copy() {
    let mut a = app();
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "", "x_7 went live", 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
    press(&mut a, 'v');
    key(&mut a, KeyCode::Enter);
    assert_eq!(ids(&a), ["copy_message"]);
}

#[test]
fn i_puts_the_lines_words_into_the_box_at_the_caret_and_keeps_the_draft() {
    let mut a = on_line("hi there");
    a.line.replace_range(0, 0, "so");
    press(&mut a, 'i');
    assert_eq!(a.mode, InputMode::Insert, "the box is where you type");
    assert_eq!(
        a.line.text(),
        "so hi there",
        "one space between the draft and the words"
    );
    // from the menu: its row is the same key
    let mut a = on_line("hi there");
    key(&mut a, KeyCode::Enter);
    press(&mut a, 'i');
    assert_eq!(a.line.text(), "hi there");
    assert!(a.tab_pick.is_none());
}

#[test]
fn q_on_a_chat_line_starts_a_feed_post_quoting_its_log_link() {
    let mut a = on_line("hi there");
    let link = crate::copyto::line_link(&a).expect("the line has a log link");
    press(&mut a, 'Q');
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), format!("/op {link} "));
    // the menu names it for what it does here
    let mut a = on_line("hi there");
    key(&mut a, KeyCode::Enter);
    assert_eq!(ids(&a).last(), Some(&"quote"));
    for _ in 1..ids(&a).len() {
        press(&mut a, 'j');
    }
    let all = screen(&a).join("\n");
    assert!(all.contains(" Q  quote to feed"), "{all}");
}
