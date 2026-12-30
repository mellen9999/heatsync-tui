use super::*;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn say(a: &mut App, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", user, text, 1);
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

fn link_hits(a: &App) -> Vec<(u16, u16, u16, String)> {
    drawn(a);
    a.hits
        .borrow()
        .iter()
        .filter_map(|h| match &h.what {
            What::Link(u) => Some((h.y, h.x0, h.x1, u.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_link_wrapped_over_two_rows_opens_the_whole_url_from_either_row() {
    let mut a = app();
    a.focus = 0;
    a.mouse = true;
    a.mode = InputMode::Normal;
    let url = format!("https://example.org/{}", "a-long-path/".repeat(8));
    say(&mut a, "alice", &format!("see {url} now"));
    let hits = link_hits(&a);
    assert_eq!(hits.len(), 2, "the url sits on two rows: {hits:?}");
    assert_ne!(hits[0].0, hits[1].0);
    assert!(
        hits.iter().all(|h| h.3 == url),
        "both carry the whole url: {hits:?}"
    );
    for (y, x0, _, _) in &hits {
        click(&mut a, *x0, *y);
    }
    assert_eq!(
        crate::openurl::opened(),
        [url.clone(), url],
        "row 1 and row 2 each open it all"
    );
}

#[test]
fn two_links_on_one_line_each_open_their_own() {
    let mut a = chat();
    a.channels[0].messages.clear();
    say(
        &mut a,
        "alice",
        "first https://one.example.org/a then https://two.example.org/b end",
    );
    let hits = link_hits(&a);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0].3, "https://one.example.org/a");
    assert_eq!(hits[1].3, "https://two.example.org/b");
    let before = crate::openurl::opened().len();
    click(&mut a, hits[1].1, hits[1].0);
    click(&mut a, hits[0].1, hits[0].0);
    let o = crate::openurl::opened();
    assert_eq!(
        &o[before..],
        ["https://two.example.org/b", "https://one.example.org/a"]
    );
}

// the setting takes effect the moment it flips: no restart
#[test]
fn flipping_the_mouse_setting_asks_for_clicks_or_gives_them_back_at_once() {
    let mut a = app();
    a.fb = None;
    a.mouse = false;
    a.mouse_pref = false;
    WROTE.with(|w| w.borrow_mut().clear());
    let wrote = || WROTE.with(|w| std::mem::take(&mut *w.borrow_mut()));
    // off and still off: nothing is written
    follow(&mut a, "xterm-256color");
    assert!(!a.mouse && wrote().is_empty());
    // on: the terminal is asked
    a.mouse_pref = true;
    follow(&mut a, "xterm-256color");
    assert!(a.mouse);
    assert_eq!(wrote(), ON);
    // on and still on: not asked twice
    follow(&mut a, "xterm-256color");
    assert!(wrote().is_empty());
    // off again: given back
    a.mouse_pref = false;
    follow(&mut a, "xterm-256color");
    assert!(!a.mouse);
    assert_eq!(wrote(), OFF);
}

// a terminal that cannot report clicks (the console, a dumb one) is never asked, whatever the setting says
#[test]
fn a_terminal_that_cannot_report_clicks_is_not_asked() {
    let mut a = app();
    a.mouse = false;
    a.mouse_pref = true;
    WROTE.with(|w| w.borrow_mut().clear());
    follow(&mut a, "linux");
    follow(&mut a, "dumb");
    follow(&mut a, "");
    assert!(!a.mouse);
    assert!(WROTE.with(|w| w.borrow().is_empty()));
}
