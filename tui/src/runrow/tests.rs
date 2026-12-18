use super::*;
use crate::app::InputMode;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::proto::{self, Event};
use heatsync_core::Platform;

/// the mod-log row a `timeout` frame makes, as the feed would hand it to the tab.
fn removal(who: &str, secs: Option<u64>) -> heatsync_core::Message {
    let dur = secs.map_or(String::new(), |s| format!(r#","banDuration":{s}"#));
    let raw = format!(
        r##"{{"type":"irc:message","channel":"xqc","message":{{"type":"clearchat","targetUsername":"{who}"{dur}}}}}"##
    );
    let Event::Delete { line: Some(l), .. } = proto::parse(&raw) else {
        panic!("not a removal: {raw}")
    };
    heatsync_core::Message {
        platform: l.platform,
        user: l.user,
        text: l.content,
        color: l.color,
        badges: l.badges,
        id: l.id,
        gone: None,
        reply_to: l.reply_to,
        note: l.note,
        extra: l.extra,
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: l.uid,
    }
}

fn chatty(a: &mut App) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "u", "hello", 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
}

fn screen(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

#[test]
fn timeouts_in_a_row_fold_into_one_row_and_a_chat_line_ends_the_run() {
    let mut a = app();
    a.mode = InputMode::Normal;
    chatty(&mut a);
    for who in ["bob", "cat", "dan"] {
        a.channels[0].system(removal(who, Some(60)));
    }
    assert_eq!(a.channels[0].messages.len(), 2, "one chat line, one run");
    let s = screen(&a);
    assert!(
        s.iter().any(|r| r.contains("▸ 3 people timed out")),
        "{s:?}"
    );
    chatty(&mut a);
    a.channels[0].system(removal("eve", Some(60)));
    assert_eq!(
        a.channels[0].messages.len(),
        4,
        "a chat line between starts a new one"
    );
}

#[test]
fn a_lone_timeout_is_its_own_row_and_a_ban_turns_the_run_red() {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.channels[0].system(removal("bob", Some(60)));
    let s = screen(&a);
    assert!(s
        .iter()
        .any(|r| r.contains("bob") && r.contains("timed out")));
    assert!(!s.iter().any(|r| r.contains('▸')));
    a.channels[0].system(removal("cat", None));
    assert_eq!(a.channels[0].messages.len(), 1);
    let run = a.channels[0].messages[0].extra.run.as_deref().unwrap();
    assert!(run.red());
    assert_eq!(run.header(), "2 people timed out or banned");
}

#[test]
fn enter_in_the_message_cursor_opens_the_run_and_again_closes_it() {
    let mut a = app();
    a.mode = InputMode::Normal;
    for who in ["bob", "cat"] {
        a.channels[0].system(removal(who, Some(60)));
    }
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
    );
    assert_eq!(a.mode, InputMode::Cursor);
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let s = screen(&a);
    assert!(
        s.iter().any(|r| r.contains("▾ 2 people timed out")),
        "{s:?}"
    );
    assert!(s.iter().any(|r| r.contains("bob timed out")));
    assert!(s.iter().any(|r| r.contains("cat timed out")));
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(screen(&a)
        .iter()
        .any(|r| r.contains("▸ 2 people timed out")));
}

#[test]
fn the_footer_names_enter_once_on_a_run_in_the_cursor_and_once_in_manage() {
    let mut a = app();
    a.mode = InputMode::Normal;
    for who in ["bob", "cat"] {
        a.channels[0].system(removal(who, Some(60)));
    }
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
    );
    let open = format!("enter {}", heatsync_core::i18n::tr("draw.h_open"));
    let foot = |a: &App| screen(a).pop().unwrap();
    assert_eq!(foot(&a).matches("enter").count(), 1, "{}", foot(&a));
    assert!(foot(&a).contains(&open), "{}", foot(&a));
    // the manage list's enter opens a channel, whatever the message cursor sits on
    let kept = a.mode;
    a.mode = InputMode::Manage;
    assert_eq!(foot(&a).matches("enter").count(), 1, "{}", foot(&a));
    a.mode = kept;
    // not on a run: enter is the line's menu there, named once
    chatty(&mut a);
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
    );
    let menu = format!("enter {}", heatsync_core::i18n::tr("draw.h_menu"));
    assert_eq!(foot(&a).matches("enter").count(), 1, "{}", foot(&a));
    assert!(
        foot(&a).contains(&menu) && !foot(&a).contains(&open),
        "{}",
        foot(&a)
    );
}

#[test]
fn clearing_the_whole_chat_is_never_part_of_a_run() {
    let raw = r##"{"type":"irc:message","channel":"xqc","message":{"type":"clearchat"}}"##;
    let Event::Delete { line: Some(l), .. } = proto::parse(raw) else {
        panic!("not a clear")
    };
    assert!(l.extra.run.is_none());
}
