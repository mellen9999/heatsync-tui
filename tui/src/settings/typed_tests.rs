//! `/set` from the composer: the screen's rows, words and save, typed.

use crate::app::{App, Feed, InputMode};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use std::sync::mpsc::channel;
use std::time::Instant;

fn send(a: &mut App, text: &str) {
    a.mode = InputMode::Insert;
    a.line.replace_range(0, a.line.text().chars().count(), text);
    crate::input::handle_key(a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
}

/// an app that saves, into a settings folder only this test sees.
fn saving() -> (App, std::path::PathBuf) {
    let dir = crate::config::own_test_dir();
    let mut a = app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    (a, dir)
}

fn file_in(dir: &std::path::Path) -> String {
    crate::saver::flush();
    std::fs::read_to_string(dir.join("config")).unwrap_or_default()
}

#[test]
fn a_typed_set_changes_the_setting_says_so_and_saves_it() {
    let (mut a, dir) = saving();
    a.zebra = false;
    send(&mut a, "/set zebra on");
    assert!(a.zebra);
    let said = trf(
        "input.status_switch",
        &[("what", "zebra"), ("state", tr("input.state_on"))],
    );
    assert_eq!(a.status.as_deref(), Some(said.as_str()));
    assert!(a.line.text().is_empty(), "the command left the box");
    assert!(file_in(&dir).contains("zebra=on"), "{}", file_in(&dir));
    // the file's own words: true reads as on, a dash as the underscore
    send(&mut a, "/set clock 12h+seconds");
    assert!(a.stamps && a.twelve && a.stamp_seconds);
    send(&mut a, "/set zebra false");
    assert!(!a.zebra);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn no_value_says_what_it_is_and_a_wrong_one_says_what_it_takes() {
    let mut a = app();
    a.stamps = true;
    a.twelve = false;
    a.stamp_seconds = false;
    send(&mut a, "/set clock");
    let words = "off · 24h · 24h+seconds · 12h · 12h+seconds";
    let is = trf(
        "slash.set_is",
        &[("key", "clock"), ("value", "24h"), ("words", words)],
    );
    assert_eq!(a.status.as_deref(), Some(is.as_str()));
    send(&mut a, "/set clock 13h");
    let takes = trf("slash.set_takes", &[("key", "clock"), ("words", words)]);
    assert_eq!(a.status.as_deref(), Some(takes.as_str()));
    assert!(!a.twelve);
    send(&mut a, "/set lang klingon");
    let lang = trf(
        "slash.set_takes",
        &[("key", "lang"), ("words", tr("slash.set_lang"))],
    );
    assert_eq!(a.status.as_deref(), Some(lang.as_str()));
    send(&mut a, "/set nope on");
    let none = trf("slash.set_unknown", &[("key", "nope")]);
    assert_eq!(a.status.as_deref(), Some(none.as_str()));
    send(&mut a, "/set");
    assert_eq!(a.status.as_deref(), Some(tr("slash.usage_set")));
}

#[test]
fn an_adult_row_opens_the_screen_on_its_question_first() {
    let (mut a, dir) = saving();
    send(&mut a, "/set show_hate on");
    assert_eq!(a.mode, InputMode::Settings);
    assert_eq!(a.settings.age_ask, Some("show_hate"));
    assert_eq!(a.status, Some(crate::adult::ask_line()));
    let _ = std::fs::remove_dir_all(dir);
}
