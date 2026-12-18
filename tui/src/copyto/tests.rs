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
    // the test build never reaches the clipboard (it always takes the copy): the status says what was copied
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT),
    );
    assert_eq!(
        a.status.as_deref(),
        Some(tr("copy.name")),
        "Y copied the name"
    );
    a.status = None;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT),
    );
    assert_eq!(
        a.status.as_deref(),
        Some(tr("copy.link")),
        "L copied the link"
    );
    // a line with no id has no link, and says so
    a.channels[0].messages.back_mut().unwrap().id = None;
    a.status = None;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT),
    );
    assert_eq!(a.status.as_deref(), Some(tr("copy.no_link")));
}

// a feed post's link is its own page, as the site and the extension share it; a removed post, a post with no
// usable id and a dm have none
#[test]
fn a_post_links_to_its_own_page_and_l_copies_it() {
    use heatsync_core::{Tag, TagKind};
    let post = |id: &str, kind: TagKind| {
        let mut m = line(Platform::Twitch, id, DAY);
        m.tags = vec![Tag::new("[OP]", kind)];
        m
    };
    assert_eq!(
        post_link(&post("00004a", TagKind::Op)).as_deref(),
        Some("https://heatsync.org/thread/4a")
    );
    assert_eq!(
        post_link(&post("K3X9", TagKind::Reply)).as_deref(),
        Some("https://heatsync.org/thread/k3x9")
    );
    assert_eq!(
        post_link(&post("000", TagKind::ThreadOp)).as_deref(),
        Some("https://heatsync.org/thread/0")
    );
    for bad in ["", "a/b", "1234567890abc", "../x"] {
        assert_eq!(post_link(&post(bad, TagKind::Op)), None, "{bad:?}");
    }
    let mut gone = post("4a", TagKind::Op);
    gone.gone = Some(Default::default());
    assert_eq!(post_link(&gone), None, "a removed post");
    assert_eq!(post_link(&post("4a", TagKind::Dm)), None, "a dm is no post");
    assert_eq!(
        post_link(&line(Platform::Twitch, "4a", DAY)),
        None,
        "a chat line"
    );
    // L on a post in the cursor copies it
    let mut a = app();
    a.channels[0].kind = heatsync_core::TabKind::Feed;
    a.channels[0].record(post("4a", TagKind::Op), 0);
    a.mode = InputMode::Normal;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
    );
    assert_eq!(
        line_link(&a).as_deref(),
        Some("https://heatsync.org/thread/4a")
    );
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT),
    );
    assert_eq!(a.status.as_deref(), Some(tr("copy.link")));
}
