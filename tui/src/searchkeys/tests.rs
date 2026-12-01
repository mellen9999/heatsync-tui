use super::*;
use crate::input::handle_key;
use crate::special::tests::app;
use heatsync_core::Platform;

fn say(a: &mut App, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
}

fn fed() -> App {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    for i in 0..30 {
        let who = if i % 10 == 3 { "pogger" } else { "u" };
        let what = if i % 10 == 3 {
            format!("POG {i}")
        } else {
            format!("line {i}")
        };
        say(&mut a, who, &what);
    }
    a.page_fit.set(10);
    a
}

fn press(a: &mut App, code: KeyCode) {
    handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(a: &mut App, s: &str) {
    for c in s.chars() {
        press(a, KeyCode::Char(c));
    }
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
fn slash_opens_the_search_and_typing_narrows_the_tab_to_the_matches() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    assert_eq!(a.mode, InputMode::Search);
    typed(&mut a, "pog");
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("POG 23")));
    assert!(!s.iter().any(|r| r.contains("line 5")), "only matches show");
    assert!(s.last().unwrap().contains("/pog"), "{:?}", s.last());
    assert!(s.last().unwrap().contains("3 found"));
}

#[test]
fn hits_are_reversed_in_the_row() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let reversed: String = b
        .content()
        .iter()
        .filter(|c| c.modifier.contains(ratatui::style::Modifier::REVERSED))
        .map(|c| c.symbol())
        .collect();
    assert!(reversed.contains("POG"), "{reversed:?}");
}

#[test]
fn enter_keeps_it_and_n_and_capital_n_walk_the_matches_wrapping() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.mode, InputMode::Normal);
    assert!(a.search.on.is_some());
    let seq = a.channels[0].seq;
    let first = seq - a.channels[0].messages.len() as u64;
    // matches sit at 3, 13, 23 (of 30); with nothing parked n starts at the oldest
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.channels[0].view, Some(first + 3));
    assert_eq!(a.search.note, "1/3");
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.channels[0].view, Some(first + 13));
    press(&mut a, KeyCode::Char('N'));
    press(&mut a, KeyCode::Char('N'));
    assert_eq!(a.search.note, "3/3", "wrapped back to the newest");
}

#[test]
fn esc_clears_it_and_puts_the_view_back() {
    let mut a = fed();
    a.channels[0].view = Some(a.channels[0].seq - 1 - 5);
    let parked = a.channels[0].view;
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('n'));
    assert_ne!(a.channels[0].view, parked);
    press(&mut a, KeyCode::Esc);
    assert!(a.search.on.is_none());
    assert_eq!(a.channels[0].view, parked, "back where it was");
    assert!(
        screen(&a).iter().any(|r| r.contains("line 24")),
        "unfiltered again"
    );
}

#[test]
fn esc_while_typing_cancels_and_an_empty_enter_keeps_nothing() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "x");
    press(&mut a, KeyCode::Esc);
    assert_eq!((a.mode, a.search.on.is_some()), (InputMode::Normal, false));
    press(&mut a, KeyCode::Char('/'));
    press(&mut a, KeyCode::Enter);
    assert!(a.search.on.is_none());
    assert_eq!(a.mode, InputMode::Normal);
}

#[test]
fn n_and_capital_n_do_nothing_without_a_search_and_leaving_the_tab_drops_it() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.channels[0].view, None);
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('j'));
    assert!(a.search.on.is_none(), "a search belongs to its tab");
}

#[test]
fn at_name_keeps_one_persons_lines_in_the_tab() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "@pog");
    let s = screen(&a);
    assert!(s.iter().filter(|r| r.contains("POG ")).count() == 3);
    assert!(!s.iter().any(|r| r.contains("line ")));
}
