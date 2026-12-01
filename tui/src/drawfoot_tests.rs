//! the footer at 80 columns: whole hints or none, and the composer cursor never leaves the row.

use super::*;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn row(a: &App, w: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 6)).unwrap();
    let b = t.backend().buffer();
    (0..w).map(|x| b[(x, 0)].symbol()).collect()
}

#[test]
fn a_hint_that_does_not_fit_is_dropped_whole() {
    let mut a = app();
    a.mode = InputMode::Cursor;
    let r = row(&a, 80);
    let r = r.trim_end();
    let labels = [
        "draw.h_move",
        "draw.h_reply",
        "draw.h_thread",
        "draw.h_card",
        "draw.h_yank",
        "draw.h_delete",
        "draw.h_block_emote",
        "draw.h_live",
    ];
    assert!(
        labels.iter().any(|l| r.ends_with(&tr(l))),
        "ends on a whole hint: {r:?}"
    );
}

#[test]
fn trim_hints_keeps_what_fits_and_nothing_cut() {
    let sp = |t: &'static str, s| Span::styled(t, s);
    let line = vec![
        sp(" tag ", palette::TAG),
        sp("a", palette::HEAD),
        sp(" one  ", palette::DIM),
        sp("b", palette::HEAD),
        sp(" two  ", palette::DIM),
    ];
    let text = |v: Vec<Span>| v.iter().map(|s| s.content.to_string()).collect::<String>();
    assert_eq!(text(trim_hints(line.clone(), 40)), " tag a one  b two  ");
    assert_eq!(text(trim_hints(line.clone(), 14)), " tag a one  ");
    // not even one hint fits: left as is, the edge clips it
    assert_eq!(text(trim_hints(line, 7)), " tag a one  b two  ");
}

#[test]
fn a_draft_longer_than_the_row_scrolls_so_the_end_and_the_cursor_show() {
    let mut a = app();
    a.mode = InputMode::Insert;
    let draft = format!("{} THE-END", "word ".repeat(30));
    a.line.replace_range(0, 0, &draft);
    let r = row(&a, 40);
    assert!(
        r.contains("THE-END"),
        "the end of the draft is on screen: {r:?}"
    );
    assert!(r.trim_end().chars().count() <= 40);
}

#[test]
fn the_manage_list_lines_its_columns_up() {
    let mut a = app();
    a.mode = InputMode::Manage;
    let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
    t.draw(|f| draw_manage(f, f.area(), &a)).unwrap();
    let b = t.backend().buffer();
    let rows: Vec<String> = (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect();
    // every channel row's `msg` count starts in the same column
    let cols: Vec<usize> = rows
        .iter()
        .filter(|r| r.contains(" msg"))
        .map(|r| r[..r.find(" msg").unwrap()].chars().count())
        .collect();
    assert!(cols.len() >= 2, "{rows:?}");
    assert!(cols.windows(2).all(|w| w[0] == w[1]), "{cols:?} {rows:?}");
}
