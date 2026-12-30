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
        &[
            ("what", tr("settings.l_zebra")),
            ("state", tr("input.state_on")),
        ],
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
fn the_time_row_is_set_as_timestamps_and_its_old_names_still_work() {
    let (mut a, dir) = saving();
    send(&mut a, "/set timestamps 12h+seconds");
    assert!(
        a.stamps && a.twelve && a.stamp_seconds,
        "its words set the row"
    );
    let words = "off · 24h · 24h+seconds · 12h · 12h+seconds";
    send(&mut a, "/set timestamps");
    let is = trf(
        "slash.set_is",
        &[
            ("key", "timestamps"),
            ("value", "12h+seconds"),
            ("words", words),
        ],
    );
    assert_eq!(a.status.as_deref(), Some(is.as_str()));
    // `on` and `off` reach the stored switch as before, the format and the seconds stay
    send(&mut a, "/set timestamps off");
    assert!(!a.stamps && a.twelve && a.stamp_seconds);
    send(&mut a, "/set timestamps on");
    assert!(a.stamps && a.twelve && a.stamp_seconds);
    // the old name of the row
    send(&mut a, "/set clock 24h");
    assert!(a.stamps && !a.twelve && !a.stamp_seconds);
    let f = file_in(&dir);
    assert!(f.contains("timestamps=on") && !f.contains("clock"), "{f}");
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
        &[("key", "timestamps"), ("value", "24h"), ("words", words)],
    );
    assert_eq!(a.status.as_deref(), Some(is.as_str()));
    send(&mut a, "/set clock 13h");
    let takes = trf(
        "slash.set_takes",
        &[("key", "timestamps"), ("words", words)],
    );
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

/// the names a merge or a cut took off the screen still set the key they always set.
#[test]
fn a_retired_name_still_sets_its_stored_key_from_a_script_or_habit() {
    use heatsync_core::events::Switch;
    let (mut a, dir) = saving();
    let said = |a: &App, key: &str, state: &str| {
        trf("input.status_switch", &[("what", key), ("state", state)])
            == a.status.clone().unwrap_or_default()
    };
    send(&mut a, "/set timestamps on");
    assert!(a.stamps && said(&a, "timestamps", tr("input.state_on")));
    send(&mut a, "/set timestamps off");
    assert!(!a.stamps);
    send(&mut a, "/set timestamp_format 12h");
    assert!(a.twelve && said(&a, "timestamp_format", "12h"));
    send(&mut a, "/set timestamp-format 24h");
    assert!(!a.twelve);
    send(&mut a, "/set timestamp_seconds on");
    assert!(a.stamp_seconds);
    send(&mut a, "/set timestamp_seconds off");
    assert!(!a.stamp_seconds);
    send(&mut a, "/set search_while_typing off");
    assert!(!a.found.typing && a.found.on, "only the child moved");
    send(&mut a, "/set search_while_typing on");
    assert!(a.found.typing);
    send(&mut a, "/set community_mute_threshold 100");
    assert_eq!(a.crowd.threshold, 100);
    assert!(!a.crowd.on, "the number alone does not turn the switch on");
    for (key, sw) in [
        ("event_yt_superchat", Switch::YtSuperchat),
        ("event_yt_supersticker", Switch::YtSupersticker),
        ("event_yt_membership", Switch::YtMembership),
        ("event_yt_milestone", Switch::YtMilestone),
        ("event_yt_gifts", Switch::YtGifts),
    ] {
        send(&mut a, &format!("/set {key} off"));
        assert!(!a.events.get(sw), "{key}");
        let on = heatsync_core::events::ALL
            .iter()
            .filter(|s| format!("{s:?}").starts_with("Yt") && a.events.get(**s))
            .count();
        assert_eq!(on, 4, "{key}: the other four stay as they were");
        send(&mut a, &format!("/set {key} on"));
        assert!(a.events.get(sw), "{key}");
    }
    // the file kept each under its own name
    send(&mut a, "/set timestamp_format 12h");
    send(&mut a, "/set community_mute_threshold 50");
    let text = file_in(&dir);
    for line in ["timestamp_format=12h\n", "community_mute_threshold=50\n"] {
        assert!(text.contains(line), "{line}: {text}");
    }
    // no value says what it is; a wrong one says what it takes
    send(&mut a, "/set timestamp_format");
    let is = trf(
        "slash.set_is",
        &[
            ("key", "timestamp_format"),
            ("value", "12h"),
            ("words", "24h · 12h"),
        ],
    );
    assert_eq!(a.status.as_deref(), Some(is.as_str()));
    send(&mut a, "/set timestamp_format 13h");
    let takes = trf(
        "slash.set_takes",
        &[("key", "timestamp_format"), ("words", "24h · 12h")],
    );
    assert_eq!(a.status.as_deref(), Some(takes.as_str()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn set_color_is_still_a_known_name_and_takes_the_three_words() {
    // `auto` is what a run holds already, so this never moves the process-wide setting under other tests
    let (mut a, dir) = saving();
    send(&mut a, "/set color auto");
    let done = trf(
        "input.status_switch",
        &[("what", "color"), ("state", "auto")],
    );
    assert_eq!(a.status.as_deref(), Some(done.as_str()));
    send(&mut a, "/set color");
    let is = trf(
        "slash.set_is",
        &[
            ("key", "color"),
            ("value", "auto"),
            ("words", "auto · never · always"),
        ],
    );
    assert_eq!(a.status.as_deref(), Some(is.as_str()));
    send(&mut a, "/set color sideways");
    let takes = trf(
        "slash.set_takes",
        &[("key", "color"), ("words", "auto · never · always")],
    );
    assert_eq!(a.status.as_deref(), Some(takes.as_str()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn on_and_off_still_work_on_the_two_rows_that_took_a_child() {
    let (mut a, dir) = saving();
    send(&mut a, "/set emote_search off");
    assert!(!a.found.on);
    send(&mut a, "/set emote_search on");
    assert!(a.found.on && a.found.typing, "on, the child as it was");
    send(&mut a, "/set community_mute_threshold 10");
    send(&mut a, "/set community_mutes true");
    assert!(a.crowd.on && a.crowd.threshold == 10);
    send(&mut a, "/set community_mutes off");
    assert!(!a.crowd.on);
    send(&mut a, "/set emote_search tab");
    assert!(a.found.on && !a.found.typing);
    let _ = std::fs::remove_dir_all(dir);
}
