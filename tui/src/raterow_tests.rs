//! the chat's speed at the end of the tab bar: `237/m` in yellow, dropped before a tab is touched.

use super::*;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::Terminal;

fn drawn(a: &App, w: u16) -> (String, Vec<Color>) {
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_tabs(f, f.area(), a)).unwrap();
    let b = t.backend().buffer();
    (
        (0..w).map(|x| b[(x, 0)].symbol()).collect(),
        (0..w).map(|x| b[(x, 0)].fg).collect(),
    )
}

/// `n` chat lines landing now in the tab in front.
fn busy(a: &mut App, n: usize) {
    let now = crate::clock::now_ms().unsigned_abs();
    for i in 0..n {
        let m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "someone", &format!("l{i}"), 1);
        a.channels[a.focus].record(m, now);
    }
}

#[test]
fn the_speed_sits_at_the_right_end_in_yellow() {
    let mut a = app();
    busy(&mut a, 237);
    let (row, fg) = drawn(&a, 60);
    println!("{row:?}");
    assert!(row.ends_with("237/m"), "{row:?}");
    let at = row.chars().count() - "237/m".len();
    assert!(fg[at..].iter().all(|c| *c == Color::Yellow), "{fg:?}");
    assert!(
        fg[..at - 1].iter().all(|c| *c != Color::Yellow),
        "the tabs are not yellow: {fg:?}"
    );
}

#[test]
fn a_quiet_room_shows_nothing() {
    let a = app();
    let (row, _) = drawn(&a, 60);
    assert!(!row.contains("/m"), "{row:?}");
}

#[test]
fn a_room_quiet_for_a_minute_shows_nothing() {
    let mut a = app();
    let m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "someone", "old", 1);
    a.channels[0].record(m, crate::clock::now_ms().unsigned_abs() - 61_000);
    let (row, _) = drawn(&a, 60);
    assert!(!row.contains("/m"), "{row:?}");
}

#[test]
fn a_big_number_is_compact() {
    let mut a = app();
    busy(&mut a, 1200);
    let (row, _) = drawn(&a, 60);
    assert!(row.ends_with("1.2k/m"), "{row:?}");
}

#[test]
fn it_is_the_tab_in_front_that_speaks() {
    let mut a = app();
    busy(&mut a, 40);
    a.focus = 1;
    let (row, _) = drawn(&a, 60);
    assert!(!row.contains("/m"), "{row:?}");
}

#[test]
fn a_row_with_no_room_drops_the_speed_and_never_a_tab_name() {
    let mut a = app();
    busy(&mut a, 237);
    let tabs: usize = [" x_7·T ", " ex_p5·K "]
        .iter()
        .map(|t| t.chars().count() + 1)
        .sum();
    // tabs fit exactly, speed does not
    let (row, _) = drawn(&a, tabs as u16);
    assert!(!row.contains("/m"), "{row:?}");
    assert!(row.contains("x_7") && row.contains("ex_p5"), "{row:?}");
    // a column short of fitting it: still gone
    let (row, _) = drawn(&a, (tabs + 4) as u16);
    assert!(!row.contains("/m"), "{row:?}");
    // room for the whole of it: shown, names intact
    let (row, _) = drawn(&a, (tabs + 5) as u16);
    assert!(row.ends_with("237/m") && row.contains("ex_p5·K"), "{row:?}");
}

#[test]
fn a_cut_tab_bar_has_no_speed() {
    let mut a = app();
    for n in ["alpha", "bravo", "charlie", "delta", "echo"] {
        a.channels.push(Channel::new(n, Platform::Twitch, 5));
        a.emotes.push(EmoteSet::new().into());
    }
    busy(&mut a, 237);
    let (row, _) = drawn(&a, 30);
    assert!(!row.contains("/m"), "{row:?}");
}

#[test]
fn system_rows_do_not_count() {
    let mut a = app();
    for _ in 0..30 {
        let m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "", "a notice", 1);
        a.channels[0].system(m);
    }
    let (row, _) = drawn(&a, 60);
    assert!(!row.contains("/m"), "{row:?}");
}
