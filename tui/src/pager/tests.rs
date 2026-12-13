use super::*;
use crate::app::InputMode;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;

/// where a fresh channel's numbering starts: line n is `O + n`.
const O: u64 = heatsync_core::scroll::ORIGIN;

fn line(i: &str) -> heatsync_core::Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "u", i, 1);
    m.extra.send = None;
    m
}

fn fed(n: usize) -> App {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    for i in 0..n {
        a.channels[0].record(line(&format!("line {i}")), 1);
    }
    a.page_fit.set(10);
    a
}

fn press(a: &mut App, code: KeyCode, m: KeyModifiers) {
    handle_key(a, KeyEvent::new(code, m));
}

#[test]
fn pgup_scrolls_a_page_and_new_lines_do_not_move_the_view() {
    let mut a = fed(100);
    press(&mut a, KeyCode::PageUp, KeyModifiers::NONE);
    let at = a.channels[0].view.expect("scrolled");
    assert_eq!(at, O + 99 - 9, "one page back, one line overlap");
    for i in 0..5 {
        a.channels[0].record(line(&format!("new {i}")), 1);
    }
    assert_eq!(a.channels[0].view, Some(at), "arrivals leave it parked");
}

#[test]
fn ctrl_u_and_ctrl_d_are_half_pages_and_pgdn_at_the_newest_is_live_again() {
    let mut a = fed(100);
    press(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert_eq!(a.channels[0].view, Some(O + 99 - 5));
    press(&mut a, KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert_eq!(a.channels[0].view, None, "back at the newest = live");
    press(&mut a, KeyCode::PageUp, KeyModifiers::NONE);
    press(&mut a, KeyCode::PageDown, KeyModifiers::NONE);
    assert_eq!(a.channels[0].view, None);
}

#[test]
fn g_goes_to_the_oldest_and_capital_g_or_end_returns_live() {
    let mut a = fed(100);
    press(&mut a, KeyCode::Char('g'), KeyModifiers::NONE);
    assert_eq!(
        a.channels[0].view,
        Some(a.channels[0].seq - a.channels[0].messages.len() as u64 + 9),
        "the oldest line that still fills a pane"
    );
    press(&mut a, KeyCode::Char('G'), KeyModifiers::SHIFT);
    assert_eq!(a.channels[0].view, None);
    press(&mut a, KeyCode::PageUp, KeyModifiers::NONE);
    press(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(a.channels[0].view, None);
}

#[test]
fn a_short_tab_never_scrolls_past_its_first_line() {
    let mut a = fed(4);
    press(&mut a, KeyCode::PageUp, KeyModifiers::NONE);
    assert_eq!(a.channels[0].view, None, "all of it already fits");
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
fn a_scrolled_view_ends_on_its_line_and_the_footer_counts_what_is_below() {
    let mut a = fed(40);
    let live = screen(&a);
    assert!(live.iter().any(|r| r.contains("line 39")));
    a.channels[0].view = Some(a.channels[0].seq - 1 - 10);
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("line 29")), "parked on it");
    assert!(!s.iter().any(|r| r.contains("line 39")));
    let foot = s.last().unwrap();
    assert!(foot.contains("10 new"), "{foot}");
    assert!(
        !live.last().unwrap().contains("new --"),
        "live has no count"
    );
    a.channels[0].record(line("fresh"), 1);
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("line 29")));
    assert!(s.last().unwrap().contains("11 new"));
}

#[test]
fn leaving_a_tab_marks_where_it_was_read_and_scrolled_back_leaves_the_old_mark() {
    let mut a = fed(30);
    assert_eq!(a.channels[0].read, None);
    press(&mut a, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_ne!(a.focus, 0, "left the tab");
    assert_eq!(a.channels[0].read, Some(O + 29));
    // back, scrolled up: leaving again must not claim the new lines were read
    a.focus = 0;
    for i in 0..5 {
        a.channels[0].record(line(&format!("new {i}")), 1);
    }
    a.channels[0].view = Some(O + 20);
    press(&mut a, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(a.channels[0].read, Some(O + 29));
}

#[test]
fn the_read_line_is_a_red_rule_between_the_last_read_and_the_first_new_line() {
    let mut a = fed(30);
    a.channels[0].read = Some(O + 29 - 3);
    let s = screen(&a);
    let at = s.iter().position(|r| r.starts_with("───")).expect("a rule");
    assert!(s[at - 1].contains("line 26"), "{:?}", &s[at - 2..=at]);
    assert!(s[at + 1].contains("line 27"));
    // nothing newer than the mark: no rule
    a.channels[0].read = Some(O + 29);
    assert!(!screen(&a).iter().any(|r| r.starts_with("───")));
}

#[test]
fn r_jumps_to_the_read_line_and_capital_r_clears_it() {
    let mut a = fed(100);
    let seq = a.channels[0].seq;
    a.channels[0].read = Some(seq - 40);
    press(&mut a, KeyCode::Char('r'), KeyModifiers::NONE);
    // the read line sits a quarter of the way down: the pane's bottom is 3/4 page past it
    assert_eq!(a.channels[0].view, Some(seq - 40 + 7));
    press(&mut a, KeyCode::Char('R'), KeyModifiers::SHIFT);
    assert_eq!(a.channels[0].read, None);
    // none set: r goes nowhere
    a.channels[0].view = None;
    press(&mut a, KeyCode::Char('r'), KeyModifiers::NONE);
    assert_eq!(a.channels[0].view, None);
}
