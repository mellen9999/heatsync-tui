//! a chatter's first message in a room, as the extension and the desktop app draw it: a label line over the
//! words, both lines on the purple fill, the name on a black cutout. read back from what the terminal draws,
//! for a line that came live and for one the scrollback told.

use crate::app::{App, Feed};
use crate::palette::{FILL_PURPLE, FILL_TEAL};
use crate::special::tests::app;
use heatsync_core::{Channel, Platform};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::sync::mpsc::channel;
use std::time::Instant;

const LABEL: &str = "◇ first message in this channel";

fn live() -> (App, std::sync::mpsc::Sender<crate::net::ChatEvent>) {
    let mut a = app();
    let (tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
    a.channels[0] = Channel::new("x_7", Platform::Twitch, 50);
    a.focus = 0;
    (a, tx)
}

fn irc(first: bool) -> String {
    irc_with(if first { r#""isFirstMsg":true,"# } else { "" })
}

/// a live twitch line with `flag` (a json fragment ending in a comma) among its fields
fn irc_with(flag: &str) -> String {
    format!(
        r#"{{"type":"irc:message","channel":"x_7","message":{{"type":"privmsg","id":"m1","username":"kevin00n",{flag}"content":"It been a min","timestamp":{}}}}}"#,
        crate::clock::now_ms().unsigned_abs()
    )
}

fn drawn(a: &App) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(60, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

fn text(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width)
        .map(|x| buf[(x, y)].symbol().to_string())
        .collect()
}

fn row_of(buf: &Buffer, needle: &str) -> Option<u16> {
    (0..buf.area.height).find(|&y| text(buf, y).contains(needle))
}

/// the label line and the line itself, both on the purple fill from the pane's first column to its last,
/// the label bold white, the name on black, the words white; a plain line beside it wears none of it.
fn assert_first_row(buf: &Buffer) {
    let label = row_of(buf, LABEL).unwrap_or_else(|| panic!("no label line:\n{}", dump(buf)));
    let line = row_of(buf, "kevin00n").expect("the line");
    assert_eq!(line, label + 1, "the label sits right over the line");
    // the label row is the fill from the first column to the last; the line's is too, but for the name's own
    // black cutout
    let w = buf.area.width;
    let on_fill = |y: u16| (0..w).filter(|&x| buf[(x, y)].bg == FILL_PURPLE).count();
    assert_eq!(on_fill(label), w as usize, "{}", dump(buf));
    assert_eq!(
        on_fill(line),
        w as usize - "kevin00n".len(),
        "{}",
        dump(buf)
    );
    let x = text(buf, label).find('◇').unwrap();
    let at = text(buf, label)[..x].chars().count() as u16;
    let c = &buf[(at, label)];
    assert_eq!(c.fg, Color::White);
    assert!(c.modifier.contains(Modifier::BOLD), "the label is bold");
    let nx = text(buf, line).find("kevin00n").unwrap();
    let nx = text(buf, line)[..nx].chars().count() as u16;
    assert_eq!(
        buf[(nx, line)].bg,
        Color::Black,
        "the name on a black cutout"
    );
    let wx = text(buf, line).find("It been").unwrap();
    let wx = text(buf, line)[..wx].chars().count() as u16;
    assert!(matches!(buf[(wx, line)].fg, Color::White | Color::Reset));
    assert_eq!(buf[(wx, line)].bg, FILL_PURPLE);
}

fn dump(buf: &Buffer) -> String {
    (0..buf.area.height)
        .map(|y| text(buf, y))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_first_message_that_comes_live_has_its_label_line_and_both_lines_on_the_purple_fill() {
    let (mut a, tx) = live();
    assert!(crate::net::forward(
        heatsync_core::proto::parse(&irc(true)),
        &tx
    ));
    crate::feed::drain_feed(&mut a);
    assert!(a.channels[0].messages[0].extra.first);
    assert_first_row(&drawn(&a));
}

#[test]
fn a_plain_line_beside_it_has_no_label_and_no_fill() {
    let (mut a, tx) = live();
    assert!(crate::net::forward(
        heatsync_core::proto::parse(&irc(false)),
        &tx
    ));
    crate::feed::drain_feed(&mut a);
    let buf = drawn(&a);
    assert!(row_of(&buf, LABEL).is_none());
    let line = row_of(&buf, "kevin00n").unwrap();
    assert!((0..buf.area.width).all(|x| buf[(x, line)].bg != FILL_PURPLE));
}

const ID: &str = "b6c4ce3d-4361-4169-88f8-211b9dfcb0ba";

/// the line as the scrollback tells it: the archive's row (no flags, no wrapper) plus twitch's own tags and
/// words for it from the recent-lines answer, read the way the history load reads them.
fn history(tags: &str, words: &str) -> App {
    let (mut a, _tx) = live();
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "kevin00n", "It been a min", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m.id = Some(ID.into());
    let body = serde_json::json!({"messages": [format!(
        "@{tags};id={ID};mod=0 :kevin00n!kevin00n@kevin00n.tmi.twitch.tv PRIVMSG #x_7 :{words}"
    )]});
    let mut rows = vec![m];
    crate::histflags::mark(&mut rows, &crate::histflags::read(&body));
    a.channels[0].backfill("x_7", rows);
    a
}

fn live_with(flag: &str) -> App {
    let (mut a, tx) = live();
    assert!(crate::net::forward(
        heatsync_core::proto::parse(&irc_with(flag)),
        &tx
    ));
    crate::feed::drain_feed(&mut a);
    a
}

#[test]
fn a_first_message_the_scrollback_tells_is_drawn_the_same() {
    let a = history("first-msg=1", "It been a min");
    assert_first_row(&drawn(&a));
}

/// the line's cells on the fill (all but the name's black cutout), and the cell of its words
fn line_cells(buf: &Buffer, fill: Color) -> (usize, ratatui::buffer::Cell) {
    let y = row_of(buf, "kevin00n").expect("the line");
    let on = (0..buf.area.width)
        .filter(|&x| buf[(x, y)].bg == fill)
        .count();
    let at = text(buf, y).find("It been").unwrap();
    let at = text(buf, y)[..at].chars().count() as u16;
    (on, buf[(at, y)].clone())
}

#[test]
fn a_highlighted_message_wears_its_teal_fill_live_and_from_the_scrollback() {
    let w = 60 - "kevin00n".len();
    let live = drawn(&live_with(r#""isHighlighted":true,"#));
    let hist = drawn(&history("msg-id=highlighted-message", "It been a min"));
    for buf in [&live, &hist] {
        assert_eq!(line_cells(buf, FILL_TEAL).0, w, "{}", dump(buf));
        assert!(
            row_of(buf, LABEL).is_none(),
            "a highlight has no label line"
        );
    }
    // a line twitch did not flag stays plain
    let plain = drawn(&history("msg-id=sub", "It been a min"));
    assert_eq!(line_cells(&plain, FILL_TEAL).0, 0);
}

#[test]
fn a_me_line_is_italic_live_and_from_the_scrollback() {
    let live = drawn(&live_with(r#""isAction":true,"#));
    let hist = drawn(&history("first-msg=0", "\u{1}ACTION It been a min\u{1}"));
    for buf in [&live, &hist] {
        let (_, c) = line_cells(buf, FILL_PURPLE);
        assert!(c.modifier.contains(Modifier::ITALIC), "{}", dump(buf));
    }
    let plain = drawn(&history("first-msg=0", "It been a min"));
    let (_, c) = line_cells(&plain, FILL_PURPLE);
    assert!(!c.modifier.contains(Modifier::ITALIC));
}

#[test]
fn with_the_first_message_switch_off_the_whole_row_goes_label_and_fill() {
    for mut a in [
        live_with(r#""isFirstMsg":true,"#),
        history("first-msg=1", "It been a min"),
    ] {
        a.marks.first = false;
        let buf = drawn(&a);
        assert!(row_of(&buf, LABEL).is_none(), "{}", dump(&buf));
        let y = row_of(&buf, "kevin00n").expect("the line is still there");
        assert!(
            (0..buf.area.width).all(|x| buf[(x, y)].bg != FILL_PURPLE),
            "{}",
            dump(&buf)
        );
    }
}
