use super::*;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn say(a: &mut App, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
    m.extra.send = None;
    m.uid = Some("7".into());
    a.channels[0].record(m, 1);
}

fn drawn(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..12)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

fn chat() -> App {
    let mut a = app();
    a.focus = 0;
    a.mouse = true;
    a.mode = InputMode::Normal;
    say(&mut a, "alice", "look at https://example.org/page ok");
    say(&mut a, "bob", "plain words");
    a
}

fn where_is(a: &App, y_of: impl Fn(&Hit) -> bool) -> (u16, u16) {
    drawn(a);
    let h = a.hits.borrow();
    let hit = h.iter().find(|h| y_of(h)).expect("a hit");
    (hit.x0, hit.y)
}

#[test]
fn a_click_on_a_link_opens_it_and_on_blank_space_does_nothing() {
    let mut a = chat();
    let (x, y) = where_is(&a, |h| matches!(h.what, What::Link(_)));
    click(&mut a, x + 2, y);
    assert_eq!(crate::openurl::opened(), ["https://example.org/page"]);
    // beside the link, and on a row with nothing: nothing opens
    click(&mut a, 0, y);
    click(&mut a, 70, y);
    click(&mut a, 3, 0);
    assert_eq!(crate::openurl::opened().len(), 1);
}

#[test]
fn a_click_on_a_name_opens_that_persons_card_and_esc_comes_back() {
    let mut a = chat();
    let (x, y) = where_is(&a, |h| matches!(&h.what, What::Name(_, u) if u == "bob"));
    click(&mut a, x, y);
    assert_eq!(a.mode, InputMode::Card);
    assert_eq!(a.card.as_ref().map(|c| c.user.as_str()), Some("bob"));
    handle_key(&mut a, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(a.mode, InputMode::Normal);
}

#[test]
fn with_the_mouse_off_nothing_is_recorded_and_a_list_or_card_swallows_no_click() {
    let mut a = chat();
    a.mouse = false;
    drawn(&a);
    assert!(a.hits.borrow().is_empty());
    a.mouse = true;
    let (x, y) = where_is(&a, |h| matches!(h.what, What::Name(..)));
    a.mode = InputMode::Card;
    click(&mut a, x, y);
    assert!(
        a.card.is_none(),
        "a card is not opened through another screen"
    );
}

#[test]
fn it_is_not_asked_for_unless_opted_in_and_exactly_two_modes_go_on_and_off() {
    assert!(
        !wanted(false, "xterm-256color", false),
        "off by default: no bytes at start"
    );
    assert!(wanted(true, "xterm-256color", false));
    assert!(!wanted(true, "linux", false));
    assert_eq!(
        ON, "\x1b[?1000h\x1b[?1006h",
        "press and release, sgr: nothing else"
    );
    assert_eq!(OFF, "\x1b[?1006l\x1b[?1000l");
    // the restore every exit path writes turns both off, and the panic hook shares it
    let mut out = Vec::new();
    crate::alert::restore_terminal_to(&mut out);
    let s = String::from_utf8(out).unwrap();
    assert!(s.contains(OFF), "{s:?}");
}

#[test]
fn the_console_and_dumb_terminals_are_never_asked() {
    assert!(available("xterm-256color", false));
    assert!(available("foot", false));
    assert!(!available("linux", false));
    assert!(!available("xterm-256color", true));
    assert!(!available("", false));
    assert!(!available("dumb", false));
}

#[test]
fn a_click_while_typing_never_loses_the_draft() {
    let mut a = chat();
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "half a message");
    let (x, y) = where_is(&a, |h| matches!(&h.what, What::Name(_, u) if u == "bob"));
    click(&mut a, x, y);
    assert_eq!(a.mode, InputMode::Card);
    assert_eq!(
        a.line.text(),
        "half a message",
        "the box is untouched under the card"
    );
    handle_key(&mut a, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(a.mode, InputMode::Insert, "back in the box");
    assert_eq!(a.line.text(), "half a message");
    let (x, y) = where_is(&a, |h| matches!(h.what, What::Link(_)));
    click(&mut a, x, y);
    assert_eq!(
        a.line.text(),
        "half a message",
        "a link click leaves it too"
    );
    assert_eq!(a.mode, InputMode::Insert);
}
