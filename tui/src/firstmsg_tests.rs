//! a chatter's first message in a room, as the extension and the desktop app draw it: a label line over the
//! words, both lines on the purple fill, the name on a black cutout. read back from what the terminal draws,
//! for a line that came live and for one the scrollback told.

use crate::app::{App, Feed};
use crate::palette::FILL_PURPLE;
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
    let flag = if first { r#""isFirstMsg":true,"# } else { "" };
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

#[test]
fn a_first_message_the_scrollback_tells_is_drawn_the_same() {
    let (mut a, _tx) = live();
    // the archive row, as the history reads it, then the recent-lines feed's word that it was twitch's first-msg
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "kevin00n", "It been a min", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m.id = Some("b6c4ce3d-4361-4169-88f8-211b9dfcb0ba".into());
    let body = serde_json::json!({"messages": [
        "@first-msg=1;id=b6c4ce3d-4361-4169-88f8-211b9dfcb0ba;mod=0 :kevin00n!kevin00n@kevin00n.tmi.twitch.tv PRIVMSG #x_7 :It been a min"
    ]});
    let mut rows = vec![m];
    crate::firstflag::mark(&mut rows, &crate::firstflag::ids(&body));
    a.channels[0].backfill("x_7", rows);
    assert_first_row(&drawn(&a));
}
