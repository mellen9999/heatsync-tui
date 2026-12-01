//! the message that crosses the top edge of the pane keeps its tail: no blank rows above the chat.

use super::*;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn say(a: &mut App, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
}

/// the chat body (everything under the heat bar) drawn at `w` x `h`.
fn body(a: &App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| {
        let mode = emote_mode(a);
        draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let b = t.backend().buffer();
    (1..h)
        .map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

/// an app whose first tab holds one tall old message and `n` one-row new ones.
fn tall_then(n: usize) -> App {
    let mut a = app();
    a.focus = 0;
    say(
        &mut a,
        "old",
        "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn oooo pppp qqqq rrrr",
    );
    for i in 0..n {
        say(&mut a, "new", &format!("line{i}"));
    }
    a
}

#[test]
fn a_top_message_that_does_not_fit_shows_its_last_rows_and_no_row_is_blank() {
    let a = tall_then(3);
    // the old one is several rows; give the pane 2 rows more than the three new lines
    let rows = body(&a, 24, 1 + 5);
    assert!(
        rows.iter().all(|r| !r.trim().is_empty()),
        "no blank row at the top: {rows:?}"
    );
    assert!(
        rows[0].contains("pppp")
            || rows[0].contains("qqqq")
            || rows[0].contains("rrrr")
            || rows[0].contains("oooo"),
        "{rows:?}"
    );
    assert!(rows[4].contains("line2"), "{rows:?}");
}

#[test]
fn a_whole_message_is_never_cut_and_page_fit_counts_whole_messages_only() {
    let a = tall_then(3);
    body(&a, 24, 1 + 5);
    assert_eq!(
        a.page_fit.get(),
        3,
        "the partial one is not a whole message"
    );
    let a = tall_then(2);
    body(&a, 24, 1 + 40);
    assert_eq!(a.page_fit.get(), 3, "all three fit: all three count");
}

#[test]
fn a_headless_tail_has_no_name_to_click() {
    let mut a = tall_then(3);
    a.mouse = true;
    body(&a, 24, 1 + 5);
    let hits = a.hits.borrow();
    assert!(
        !hits
            .iter()
            .any(|h| matches!(&h.what, crate::mouse::What::Name(_, u) if u == "old")),
        "the old message's head is off screen"
    );
    assert!(hits
        .iter()
        .any(|h| matches!(&h.what, crate::mouse::What::Name(_, u) if u == "new")));
}

#[test]
fn tail_keeps_whole_rows_from_the_bottom_and_nothing_when_even_the_last_does_not_fit() {
    let row = |h: u16| RowPlan {
        line: Line::default(),
        places: Vec::new(),
        h,
    };
    let hs = |v: Vec<RowPlan>| v.iter().map(|r| r.h).collect::<Vec<_>>();
    assert_eq!(hs(tail(vec![row(1), row(1), row(1)], 2)), [1, 1]);
    // a 2-row picture row that does not fit is dropped whole, leaving at most one blank row
    assert_eq!(hs(tail(vec![row(1), row(2), row(1)], 2)), [1]);
    assert_eq!(hs(tail(vec![row(1), row(2)], 1)), Vec::<u16>::new());
    assert_eq!(hs(tail(vec![row(2), row(2)], 4)), [2, 2]);
}
