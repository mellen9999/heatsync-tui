//! the feed row: drawn at the top of the tab's own area whichever side the tab bar sits on, the view on screen
//! in reverse, a click on a name picks it, the empty follows line shows under it.

use crate::app::{App, Feed};
use crate::config::TabPos;
use crate::feedview::View;
use heatsync_core::TabKind;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use ratatui::Terminal;

const W: u16 = 70;
const H: u16 = 12;
const ROW: &str = "1 follows  2 hot  3 new";

/// a live app focused on its feed tab, following view up, the tab bar on `side`.
fn app_on(side: TabPos) -> App {
    let mut a = crate::special::tests::app();
    crate::special::add(&mut a, TabKind::Feed);
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.focus = crate::special::find(&a, TabKind::Feed).unwrap();
    a.special.feed_view = View::Following;
    a.tab_pos = side;
    a
}

fn drawn(a: &App) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

fn line(b: &Buffer, y: u16) -> String {
    (0..W).map(|x| b[(x, y)].symbol()).collect()
}

/// where the row's text starts: (column, line), found in the frame.
fn find_row(b: &Buffer) -> (u16, u16) {
    for y in 0..H {
        if let Some(at) = line(b, y).find(ROW) {
            return (at as u16, y);
        }
    }
    panic!("no row in the frame");
}

fn reversed(b: &Buffer, x: u16, y: u16) -> bool {
    b[(x, y)].modifier.contains(Modifier::REVERSED)
}

#[test]
fn the_row_sits_at_the_top_of_the_feed_area_with_the_tab_bar_on_every_side() {
    // (side, the line the tab bar leaves the feed area's top on, the column its left edge is on)
    for (side, y, x) in [
        (TabPos::Top, 1, 0),
        (TabPos::Bottom, 0, 0),
        (TabPos::Left, 0, 16),
        (TabPos::Right, 0, 0),
    ] {
        let a = app_on(side);
        let b = drawn(&a);
        assert_eq!(find_row(&b), (x, y), "{}", side.as_str());
        // the active name is reversed and the others are not
        assert!(reversed(&b, x, y) && reversed(&b, x + 8, y), "follows lit");
        assert!(
            !reversed(&b, x + 11, y) && !reversed(&b, x + 19, y),
            "hot, new plain"
        );
        // nothing else shares the line: the row owns it (the tab bar on the left or right is its own columns)
        let rest: String = line(&b, y)
            .chars()
            .skip(x as usize + ROW.len())
            .collect::<String>();
        let bar_cols = if matches!(side, TabPos::Right) { 16 } else { 0 };
        assert!(rest.trim().len() <= bar_cols, "{}: {rest:?}", side.as_str());
    }
}

#[test]
fn the_lit_name_follows_the_view_and_a_tag_lights_none() {
    for (v, lit) in [
        (View::Following, Some(0u16)),
        (View::Hot, Some(11)),
        (View::New, Some(18)),
        (View::Tag("linux".into()), None),
    ] {
        let mut a = app_on(TabPos::Top);
        a.special.feed_view = v.clone();
        let b = drawn(&a);
        let (x, y) = find_row(&b);
        for at in [0u16, 11, 18] {
            assert_eq!(reversed(&b, x + at, y), lit == Some(at), "{v:?} at {at}");
        }
    }
}

#[test]
fn a_click_on_a_name_picks_that_view_on_every_side_and_a_click_beside_it_does_not() {
    for side in [TabPos::Top, TabPos::Bottom, TabPos::Left, TabPos::Right] {
        let mut a = app_on(side);
        let (x, y) = find_row(&drawn(&a));
        // "2 hot" starts 11 columns in; the gap between names and the cell after the row are no names
        crate::mouse::click(&mut a, x + 10, y);
        assert_eq!(
            a.special.feed_view,
            View::Following,
            "{}: the gap",
            side.as_str()
        );
        crate::mouse::click(&mut a, x + ROW.len() as u16 + 3, y);
        assert_eq!(
            a.special.feed_view,
            View::Following,
            "{}: past the row",
            side.as_str()
        );
        crate::mouse::click(&mut a, x + 12, y);
        assert_eq!(a.special.feed_view, View::Hot, "{}", side.as_str());
        assert_eq!(a.special.feed_pick, Some(View::Hot));
        // the frame after wears the new pick, and the next click finds the new cells
        let b = drawn(&a);
        assert_eq!(find_row(&b), (x, y));
        assert!(reversed(&b, x + 11, y) && !reversed(&b, x, y));
        crate::mouse::click(&mut a, x + 19, y);
        assert_eq!(a.special.feed_view, View::New, "{}", side.as_str());
    }
}

#[test]
fn a_chat_tab_has_no_row_and_no_cells_to_click() {
    let mut a = app_on(TabPos::Top);
    a.focus = 1;
    assert_eq!(a.channels[1].kind, TabKind::Channel);
    let b = drawn(&a);
    assert!((0..H).all(|y| !line(&b, y).contains(ROW)));
    assert!(a.special.feed_row.borrow().is_empty());
}

#[test]
fn a_narrow_pane_keeps_the_row_whole_or_cuts_it_without_a_dead_cell() {
    let mut a = app_on(TabPos::Top);
    let mut t = Terminal::new(TestBackend::new(14, H)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    // only the names that fit entire are cells: "1 follows" (9 wide) and no more
    let cells = a.special.feed_row.borrow().len();
    assert_eq!(cells, 1, "only what fits can be clicked");
    a.special.feed_view = View::New;
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    assert!(a
        .special
        .feed_row
        .borrow()
        .iter()
        .all(|(r, _)| r.right() <= 14));
}

#[test]
fn the_empty_follows_line_shows_under_the_row_once_its_read_is_back() {
    let mut a = app_on(TabPos::Top);
    let b = drawn(&a);
    let say = heatsync_core::i18n::tr("feedview.follows_none");
    assert!(
        (0..H).all(|y| !line(&b, y).contains(say)),
        "not while the read is out"
    );
    a.special.feed_settled = true;
    let b = drawn(&a);
    let (_, row) = find_row(&b);
    assert!(line(&b, row + 1).contains(say), "{:?}", line(&b, row + 1));
    // hot never says it
    a.special.feed_view = View::Hot;
    let b = drawn(&a);
    assert!((0..H).all(|y| !line(&b, y).contains(say)));
}
