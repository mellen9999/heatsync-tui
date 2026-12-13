use super::*;
use crate::app::InputMode;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;

fn say(a: &mut App, id: &str, parent: &str, root: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "u", text, 1);
    m.extra.send = None;
    m.id = Some(id.to_string());
    m.extra.parent = parent.to_string();
    m.extra.root = root.to_string();
    a.channels[0].record(m, 1);
}

fn fed() -> App {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    say(&mut a, "a", "", "", "root words");
    say(&mut a, "x", "", "", "elsewhere one");
    say(&mut a, "b", "a", "a", "first reply");
    say(&mut a, "y", "", "", "elsewhere two");
    say(&mut a, "c", "b", "a", "second reply");
    a
}

fn press(a: &mut App, c: KeyCode) {
    handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

fn screen(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

fn on_the_last_reply(a: &mut App) {
    press(a, KeyCode::Char('v'));
    assert_eq!(a.mode, InputMode::Cursor);
}

#[test]
fn t_on_a_reply_shows_only_its_thread_and_the_footer_says_how_to_go_back() {
    let mut a = fed();
    on_the_last_reply(&mut a);
    press(&mut a, KeyCode::Char('t'));
    assert_eq!(a.thread.as_deref(), Some("a"));
    let s = screen(&a);
    for want in ["root words", "first reply", "second reply"] {
        assert!(s.iter().any(|r| r.contains(want)), "{want}: {s:?}");
    }
    assert!(!s.iter().any(|r| r.contains("elsewhere")));
    assert!(s.last().unwrap().contains("reply thread"), "{:?}", s.last());
}

#[test]
fn the_cursor_walks_the_thread_only_and_t_or_esc_goes_back_to_the_tab() {
    let mut a = fed();
    on_the_last_reply(&mut a);
    press(&mut a, KeyCode::Char('t'));
    press(&mut a, KeyCode::Char('k'));
    let ch = &a.channels[0];
    let at = scroll::index_of(ch.seq, ch.messages.len(), a.cursor).unwrap();
    assert_eq!(
        ch.messages[at].id.as_deref(),
        Some("b"),
        "skipped the line between"
    );
    press(&mut a, KeyCode::Char('g'));
    let ch = &a.channels[0];
    let at = scroll::index_of(ch.seq, ch.messages.len(), a.cursor).unwrap();
    assert_eq!(ch.messages[at].id.as_deref(), Some("a"));
    press(&mut a, KeyCode::Esc);
    assert!(a.thread.is_none());
    assert_eq!(a.mode, InputMode::Cursor, "esc went back a step, not out");
    assert!(screen(&a).iter().any(|r| r.contains("root words")));
    press(&mut a, KeyCode::Char('t'));
    assert!(a.thread.is_some());
    press(&mut a, KeyCode::Char('t'));
    assert!(a.thread.is_none(), "t again goes back");
}

#[test]
fn a_line_with_nothing_around_it_says_so_and_a_lone_line_without_an_id_cannot() {
    let mut a = fed();
    on_the_last_reply(&mut a);
    // the line just above is "elsewhere two"
    press(&mut a, KeyCode::Char('k'));
    press(&mut a, KeyCode::Char('t'));
    assert!(a.thread.is_none());
    assert_eq!(a.status.as_deref(), Some("no thread on that line"));
    let mut b = app();
    b.mode = InputMode::Normal;
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "u", "no id", 1);
    m.extra.send = None;
    m.id = None;
    b.channels[0].record(m, 1);
    press(&mut b, KeyCode::Char('v'));
    press(&mut b, KeyCode::Char('t'));
    assert_eq!(b.status.as_deref(), Some("that line can't be threaded"));
}

#[test]
fn a_reply_that_lands_while_the_thread_is_open_joins_it_and_others_do_not() {
    let mut a = fed();
    on_the_last_reply(&mut a);
    press(&mut a, KeyCode::Char('t'));
    press(&mut a, KeyCode::Char('G'));
    assert!(a.thread.is_none(), "G leaves the cursor and the thread");
    on_the_last_reply(&mut a);
    press(&mut a, KeyCode::Char('t'));
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Esc);
    // normal mode: reopen then a live reply
    on_the_last_reply(&mut a);
    press(&mut a, KeyCode::Char('t'));
    say(&mut a, "d", "c", "a", "third reply");
    say(&mut a, "z", "", "", "stranger");
    let ids = ids(&a).unwrap();
    assert!(ids.contains("d") && !ids.contains("z"));
}

#[test]
fn leaving_the_tab_drops_the_thread() {
    let mut a = fed();
    on_the_last_reply(&mut a);
    press(&mut a, KeyCode::Char('t'));
    press(&mut a, KeyCode::Char('G'));
    assert!(a.thread.is_none());
    a.thread = Some("a".into());
    a.mode = InputMode::Normal;
    press(&mut a, KeyCode::Char('j'));
    assert!(a.thread.is_none());
}

#[test]
fn stepping_in_a_thread_whose_lines_have_all_scrolled_away_does_nothing() {
    let mut a = fed();
    on_the_last_reply(&mut a);
    a.thread = Some("long-gone".into());
    let at = a.cursor;
    step(&mut a, 1);
    step(&mut a, -1);
    step(&mut a, i64::MIN);
    assert_eq!(a.cursor, at, "the cursor stays where it was");
}
