//! the message box as the desktop app draws it: wrapped over up to four rows that grow upward, a bar for a
//! cursor while typing, "type to chat" while empty, no tag and no prompt, `n/limit` near the cap.

use crate::app::{App, InputMode};
use crate::composer::{cell_of, height, wrap, MAX_ROWS};
use crate::cursorbar::Pretend;
use crate::draw::draw_footer;
use crate::palette;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

fn typing(text: &str) -> App {
    let mut a = app();
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, text);
    a
}

/// the box drawn at `w` columns in the height it asks for: its rows, the buffer, and the cursor.
fn draw(a: &App, w: u16) -> (Vec<String>, Buffer, (u16, u16)) {
    let h = height(a, w, 24);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 6, &[])).unwrap();
    let b = t.backend().buffer().clone();
    let rows = (0..h)
        .map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect();
    let pos = t.get_cursor_position().unwrap();
    (rows, b, (pos.x, pos.y))
}

fn rows_of(ranges: &[std::ops::Range<usize>], c: &[char]) -> Vec<String> {
    ranges
        .iter()
        .map(|r| c[r.clone()].iter().collect())
        .collect()
}

#[test]
fn a_word_that_fits_moves_to_the_next_row_whole_and_a_longer_one_is_cut() {
    let c = chars("aaa bbbb cc");
    assert_eq!(rows_of(&wrap(&c, 0, 6), &c), ["aaa ", "bbbb ", "cc"]);
    let long = chars("abcdefghij");
    assert_eq!(rows_of(&wrap(&long, 0, 4), &long), ["abcd", "efgh", "ij"]);
}

#[test]
fn the_first_row_gives_the_lead_its_cells() {
    let c = chars("one two three");
    assert_eq!(rows_of(&wrap(&c, 4, 10), &c), ["one ", "two three"]);
}

#[test]
fn the_end_of_the_draft_has_a_cell_for_the_cursor_a_full_row_gets_another() {
    let c = chars("abcd");
    assert_eq!(rows_of(&wrap(&c, 0, 4), &c), ["abcd", ""]);
    assert_eq!(rows_of(&wrap(&c, 0, 5), &c), ["abcd"]);
    let empty = wrap(&[], 0, 5);
    assert_eq!((empty.len(), empty[0].len()), (1, 0));
}

#[test]
fn a_wide_letter_never_straddles_the_edge() {
    let c = chars("ab日本");
    // two cells each: 日 would end on cell 5 of 4
    assert_eq!(rows_of(&wrap(&c, 0, 5), &c), ["ab日", "本"]);
}

#[test]
fn the_cursor_cell_is_found_on_its_row() {
    let c = chars("one two three");
    let r = wrap(&c, 4, 10);
    assert_eq!(cell_of(&c, &r, 4, 0), (0, 4));
    assert_eq!(cell_of(&c, &r, 4, 4), (1, 0));
    assert_eq!(cell_of(&c, &r, 4, c.len()), (1, 9));
}

#[test]
fn an_empty_box_says_type_to_chat_with_no_tag_and_no_prompt() {
    let _bar = Pretend::bar(true);
    let a = typing("");
    let (rows, b, cursor) = draw(&a, 40);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].trim_end(), "type to chat");
    assert!(
        !rows[0].contains('❯') && !rows[0].contains("x_7"),
        "{rows:?}"
    );
    // the bar stands where the words start, and the words are the text's own colour
    assert_eq!(cursor, (0, 0));
    assert_eq!(b[(0, 0)].fg, palette::DIM.fg.unwrap());
}

#[test]
fn a_long_draft_wraps_and_the_box_grows_upward_to_four_rows() {
    let _bar = Pretend::bar(true);
    let words = "lorem ipsum dolor sit amet ".repeat(4);
    let a = typing(words.trim_end());
    let (rows, _, cursor) = draw(&a, 40);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|r| r.trim_end().chars().count() <= 40));
    let joined: String = rows
        .iter()
        .map(|r| r.trim_end())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        joined.split_whitespace().collect::<Vec<_>>().join(" "),
        words.trim_end()
    );
    // the cursor is after the last letter, on the last row
    assert_eq!(cursor.1, 2);
    assert_eq!(usize::from(cursor.0), rows[2].trim_end().chars().count());
    // never more than four
    let a = typing(&"word ".repeat(100));
    assert_eq!(usize::from(height(&a, 40, 24)), MAX_ROWS);
}

#[test]
fn past_four_rows_it_scrolls_to_keep_the_cursor_row_in_view() {
    use heatsync_core::key::{KeyCode, KeyEvent};
    let _bar = Pretend::bar(true);
    let draft = (0..60)
        .map(|i| format!("w{i:02}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut a = typing(&draft);
    let (rows, _, cursor) = draw(&a, 30);
    assert_eq!(rows.len(), MAX_ROWS);
    assert!(rows[3].contains("w59"), "the end shows: {rows:?}");
    assert_eq!(cursor.1, 3);
    for _ in 0..draft.chars().count() {
        a.line.key(KeyEvent::bare(KeyCode::Left));
    }
    let (rows, _, cursor) = draw(&a, 30);
    assert!(rows[0].contains("w00"), "the start shows: {rows:?}");
    assert_eq!(cursor, (0, 0));
}

#[test]
fn typing_draws_a_bar_not_a_block_and_the_console_keeps_the_block() {
    let a = typing("hi");
    let reversed =
        |b: &Buffer, w: u16| (0..w).any(|x| b[(x, 0)].modifier.contains(Modifier::REVERSED));
    {
        let _bar = Pretend::bar(true);
        let (_, b, cursor) = draw(&a, 20);
        assert!(
            !reversed(&b, 20),
            "no drawn block while the terminal's bar shows"
        );
        assert_eq!(cursor, (2, 0));
    }
    let _block = Pretend::bar(false);
    let (_, b, _) = draw(&a, 20);
    assert!(reversed(&b, 20), "the block is drawn in the cells");
}

#[test]
fn vi_normal_mode_keeps_the_block_and_shows_its_name_dimly_before_the_draft() {
    use heatsync_core::key::{KeyCode, KeyEvent};
    let _bar = Pretend::bar(true);
    let mut a = typing("hi");
    a.line.key(KeyEvent::bare(KeyCode::Esc));
    let (rows, b, _) = draw(&a, 30);
    assert!(rows[0].starts_with("NORMAL hi"), "{rows:?}");
    assert_eq!(b[(0, 0)].fg, palette::DIM_TAG.fg.unwrap());
    // the block sits on the letter the cursor is on
    let on = (0..30u16)
        .find(|x| b[(*x, 0)].modifier.contains(Modifier::REVERSED))
        .unwrap();
    assert_eq!(b[(on, 0)].symbol(), "i");
}

#[test]
fn a_reply_leads_the_draft_dimly_and_the_row_keeps_its_place() {
    let _bar = Pretend::bar(true);
    let mut a = typing("hello");
    a.reply = Some(("id1".into(), "amy".into()));
    let (rows, b, cursor) = draw(&a, 30);
    assert!(rows[0].starts_with("↪@amy hello"), "{rows:?}");
    assert_eq!(b[(0, 0)].fg, palette::DIM_TAG.fg.unwrap());
    assert_eq!(cursor, (11, 0));
}

#[test]
fn the_counter_shows_from_nine_tenths_of_the_limit_yellow_then_red_past_it() {
    let _bar = Pretend::bar(true);
    let right = |n: usize| {
        let a = typing(&"a".repeat(n));
        let (rows, b, _) = draw(&a, 80);
        (rows[rows.len() - 1].trim_end().to_string(), b)
    };
    assert!(!right(449).0.contains('/'), "{}", right(449).0);
    let (row, b) = right(450);
    assert!(row.ends_with("450/500"), "{row}");
    let (y, at) = (b.area.height - 1, row.chars().count() as u16 - 1);
    assert_eq!(b[(at, y)].fg, Color::Yellow);
    let (row, b) = right(501);
    assert!(row.ends_with("501/500"), "{row}");
    assert_eq!(
        b[(row.chars().count() as u16 - 1, b.area.height - 1)].fg,
        Color::Red
    );
}

#[test]
fn the_counter_takes_room_the_text_never_runs_under() {
    let _bar = Pretend::bar(true);
    let a = typing(&"a".repeat(460));
    let (rows, _, _) = draw(&a, 100);
    // 460 letters over rows of 100 minus the counter and its gap
    assert!(rows.len() >= 5.min(MAX_ROWS), "{}", rows.len());
    assert!(
        rows[rows.len() - 1].trim_end().ends_with("460/500"),
        "{rows:?}"
    );
}

#[test]
fn the_whole_screen_makes_room_for_the_rows_the_box_grows_to() {
    let _bar = Pretend::bar(true);
    let a = typing(&"word ".repeat(30));
    let mut t = Terminal::new(TestBackend::new(40, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let row = |y: u16| (0..40u16).map(|x| b[(x, y)].symbol()).collect::<String>();
    // the box is the last rows of the screen: the draft's end on the very last row
    assert!(row(11).starts_with("word"), "{:?}", row(11));
    assert!(row(9).starts_with("word"), "{:?}", row(9));
    assert!(!row(11).contains("type to chat"));
}

#[test]
fn what_each_key_costs_stays_in_the_microseconds() {
    // the box is laid out once per frame, on a draft of the longest a room takes: a few passes over its
    // letters, and no more rows than four. a regression here would show as typing that lags
    let a = typing(&"lorem ipsum dolor sit amet ".repeat(19));
    let n = 2000;
    let start = std::time::Instant::now();
    for _ in 0..n {
        std::hint::black_box(height(&a, 80, 40));
    }
    let each = start.elapsed() / n;
    eprintln!("composer height per key: {each:?}");
    assert!(each < std::time::Duration::from_micros(1500), "{each:?}");
}
