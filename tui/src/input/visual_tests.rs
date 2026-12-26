//! a count before a cursor move (`5j`) and the visual range (`v` in the cursor, `y` / `L` on it).

use super::{handle_key, visual};
use crate::app::{App, InputMode};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::{scroll, Platform};

fn press(a: &mut App, c: char) {
    handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

fn esc(a: &mut App) {
    handle_key(a, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
}

/// ten lines by u0..u9 ("l0".."l9") in tab 0, the cursor on the newest.
fn ten() -> App {
    let mut a = app();
    for i in 0..10 {
        let mut m = crate::sendmark::stand_in(
            Platform::Twitch,
            "x_7",
            &format!("u{i}"),
            &format!("l{i}"),
            1,
        );
        m.extra.send = None;
        m.extra.sent = None;
        a.channels[0].record(m, 1);
    }
    a.focus = 0;
    a.mode = InputMode::Normal;
    press(&mut a, 'v');
    assert_eq!(a.mode, InputMode::Cursor);
    a
}

fn on(a: &App) -> String {
    super::cursor_line(a)
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

#[test]
fn a_count_moves_that_many_lines_and_is_spent_by_the_move() {
    let mut a = ten();
    assert_eq!(on(&a), "l9");
    press(&mut a, '3');
    assert_eq!(
        a.status.as_deref(),
        Some("3"),
        "the count shows while it waits"
    );
    press(&mut a, 'k');
    assert_eq!(on(&a), "l6");
    assert_eq!(a.status, None);
    press(&mut a, 'k');
    assert_eq!(on(&a), "l5", "spent: the next move is one line");
    press(&mut a, '1');
    press(&mut a, '2');
    press(&mut a, 'k');
    assert_eq!(on(&a), "l0", "a count past the top stops at the top");
    press(&mut a, '2');
    press(&mut a, 'j');
    assert_eq!(on(&a), "l2");
    // a leading 0 is no count, and a key that is no move spends one too
    press(&mut a, '0');
    assert_eq!(a.count, 0);
    press(&mut a, '4');
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT),
    );
    press(&mut a, 'j');
    assert_eq!(on(&a), "l3");
}

#[test]
fn v_in_the_cursor_takes_a_range_that_y_copies_as_lines_and_esc_ends() {
    let mut a = ten();
    press(&mut a, 'k');
    press(&mut a, 'v');
    assert!(a.range.is_some());
    press(&mut a, '2');
    press(&mut a, 'k');
    let ch = &a.channels[0];
    let at = |n: usize| scroll::abs_of(ch.seq, ch.messages.len(), n);
    assert_eq!(visual::bounds(&a), Some((6, 8)));
    assert_eq!((a.cursor, a.range), (at(6), Some(at(8))));
    assert_eq!(visual::copied(&a), ["u6: l6", "u7: l7", "u8: l8"]);
    press(&mut a, 'y');
    assert_eq!(a.status.as_deref(), Some("3 lines copied"));
    assert_eq!(a.range, None, "the copy ends the range");
    assert_eq!(a.mode, InputMode::Cursor, "the cursor stays");
    // esc ends a range first, the cursor second
    press(&mut a, 'v');
    esc(&mut a);
    assert_eq!((a.range, a.mode), (None, InputMode::Cursor));
    esc(&mut a);
    assert_eq!(a.mode, InputMode::Normal);
    // a range left behind never comes back with the next cursor
    press(&mut a, 'v');
    press(&mut a, 'v');
    press(&mut a, 'q');
    press(&mut a, 'v');
    assert_eq!(a.range, None);
}

#[test]
fn l_on_a_range_copies_each_lines_link_or_says_there_is_none() {
    let mut a = ten();
    press(&mut a, 'v');
    press(&mut a, 'k');
    press(&mut a, 'L');
    // the demo's lines carry no id, so no log link: said, and the range ends
    assert_eq!(a.status.as_deref(), Some("no log link for this line"));
    assert_eq!(a.range, None);
}

/// the screen as drawn, one string per row.
fn screen(a: &App, w: u16, h: u16) -> Vec<(String, bool)> {
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| {
        let mode = crate::draw::emote_mode(a);
        crate::draw::draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let b = t.backend().buffer().clone();
    (0..h)
        .map(|y| {
            let text: String = (0..w).map(|x| b[(x, y)].symbol()).collect();
            (text, b[(0, y)].bg == Color::White)
        })
        .collect()
}

#[test]
fn every_line_of_the_range_wears_the_plate_and_the_newest_stays_on_screen() {
    let mut a = ten();
    press(&mut a, 'v');
    press(&mut a, 'k');
    press(&mut a, 'k');
    let plated: Vec<String> = screen(&a, 40, 12)
        .into_iter()
        .filter(|(_, white)| *white)
        .map(|(t, _)| t.trim_end().to_string())
        .collect();
    assert_eq!(
        plated,
        ["u7: l7", "u8: l8", "u9: l9"],
        "the anchor below the cursor stays drawn"
    );
}

#[test]
fn c_copies_the_whole_thread_around_the_line_oldest_first_and_says_when_there_is_none() {
    let mut a = app();
    a.focus = 0;
    for (id, parent, user, text) in [
        ("a", "", "amy", "root"),
        ("x", "", "zed", "aside"),
        ("b", "a", "bob", "re"),
    ] {
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", user, text, 1);
        m.extra.send = None;
        m.extra.sent = None;
        m.id = Some(id.into());
        m.extra.parent = parent.into();
        m.extra.root = parent.into();
        a.channels[0].record(m, 1);
    }
    a.mode = InputMode::Normal;
    press(&mut a, 'v');
    assert_eq!(on(&a), "re");
    let rows = visual::thread_text(&a).unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows[0].ends_with(": root") && rows[1].ends_with(": re"),
        "{rows:?}"
    );
    press(&mut a, 'C');
    assert_eq!(
        a.status,
        Some(heatsync_core::i18n::trf(
            "input.status_visual_lines",
            &[("n", "2")]
        ))
    );
    press(&mut a, 'k');
    assert_eq!(on(&a), "aside");
    press(&mut a, 'C');
    assert_eq!(
        a.status.as_deref(),
        Some(heatsync_core::i18n::tr("chain.no_thread"))
    );
}
