use super::*;
use crate::app::InputMode;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn line(platform: Platform, id: &str, ts: u64) -> Message {
    let mut m = crate::sendmark::stand_in(platform, "xqc", "bob", "hi there", 1);
    m.extra.send = None;
    m.id = (!id.is_empty()).then(|| id.to_string());
    m.extra.ts = ts;
    m
}

const DAY: u64 = 1_796_000_000; // 2026-11-30 23:33 utc

#[test]
fn the_day_is_the_lines_own_utc_day() {
    assert_eq!(utc_day(0), "1970-01-01");
    assert_eq!(utc_day(DAY), "2026-11-30");
    assert_eq!(utc_day(1_709_164_799), "2024-02-28");
    assert_eq!(utc_day(1_709_164_800), "2024-02-29");
    assert_eq!(utc_day(1_709_251_200), "2024-03-01");
    assert_eq!(utc_day(951_782_400), "2000-02-29");
}

#[test]
fn a_chat_line_links_to_its_room_day_and_id_and_nothing_else_does() {
    let m = line(Platform::Twitch, "abc-123", DAY);
    assert_eq!(
        link(&m, "XQC").as_deref(),
        Some("https://heatsync.org/search/logs/twitch/xqc/2026-11-30?m=abc-123")
    );
    assert!(link(&line(Platform::Kick, "id", DAY), "some-one")
        .unwrap()
        .contains("/kick/some-one/"));
    assert!(link(&line(Platform::Youtube, "id", DAY), "@mellen")
        .unwrap()
        .contains("/youtube/mellen/"));
    assert_eq!(
        link(&line(Platform::Youtube, "id", DAY), "4tDC0sKhTnA"),
        None,
        "a video room has no archive page"
    );
    assert_eq!(link(&line(Platform::Twitch, "", DAY), "xqc"), None, "no id");
    assert_eq!(
        link(&line(Platform::Twitch, "id", 0), "xqc"),
        None,
        "no time"
    );
    assert_eq!(
        link(&line(Platform::Twitch, "id", DAY), "a/b"),
        None,
        "no odd room"
    );
    assert!(link(&line(Platform::Twitch, "a b/c?d", DAY), "xqc")
        .unwrap()
        .ends_with("?m=a%20b%2Fc%3Fd"));
}

fn at_the_last_line() -> App {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    a.channels[0].record(line(Platform::Twitch, "m1", DAY), 1);
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
    );
    assert_eq!(a.mode, InputMode::Cursor);
    a
}

#[test]
fn the_cursor_keys_reach_the_copies_and_say_what_they_did() {
    let mut a = at_the_last_line();
    assert_eq!(
        line_link(&a).as_deref(),
        Some("https://heatsync.org/search/logs/twitch/xqc/2026-11-30?m=m1")
    );
    // no clipboard tool in the test box: whatever copy answers, the status names what was copied or why not
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT),
    );
    assert!(a.status.is_some(), "Y answers");
    a.status = None;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT),
    );
    assert!(a.status.is_some(), "L answers");
    // a line with no id has no link, and says so
    a.channels[0].messages.back_mut().unwrap().id = None;
    a.status = None;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT),
    );
    assert_eq!(a.status.as_deref(), Some(tr("copy.no_link")));
}
