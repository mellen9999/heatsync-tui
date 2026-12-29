//! a `/me` line reads `name words` with nothing between but a space ("mellen goes to the store"): no colon after
//! the name. read back from what the terminal draws, for the line you just sent (the stand-in, then its echo), for
//! one that came live, and for one the scrollback told.

use super::*;
use heatsync_core::Channel;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use ratatui::Terminal;
use std::sync::mpsc::channel;
use std::time::Instant;

const ID: &str = "b6c4ce3d-4361-4169-88f8-211b9dfcb0ba";

/// a twitch tab on `x_7` with the relay socket up and a twitch sign-in on this machine
type Tab = (
    App,
    std::sync::mpsc::Sender<net::ChatEvent>,
    std::sync::mpsc::Receiver<crate::twitch::Ask>,
);

fn tab() -> Tab {
    let mut a = crate::special::tests::app();
    let (tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
    a.out = Some(channel().0);
    let (ttx, trx) = channel();
    a.twitch_tx = Some(ttx);
    a.channels[0] = Channel::new("x_7", Platform::Twitch, 50);
    a.focus = 0;
    a.mode = InputMode::Insert;
    (a, tx, trx)
}

fn drawn(a: &App) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(60, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

fn rows(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect()
        })
        .collect()
}

/// the one row that says `name`, trimmed
fn row_of(buf: &Buffer, name: &str) -> String {
    let all = rows(buf);
    all.iter()
        .find(|r| r.contains(name))
        .unwrap_or_else(|| panic!("no row for {name}:\n{}", all.join("\n")))
        .trim()
        .to_string()
}

fn live_me(words: &str) -> String {
    format!(
        r#"{{"type":"irc:message","channel":"x_7","message":{{"type":"privmsg","id":"m1","username":"kevin00n","isAction":true,"content":"{words}","timestamp":{}}}}}"#,
        crate::clock::now_ms().unsigned_abs()
    )
}

// the line you just sent, standing in until its echo lands
#[test]
fn a_me_line_you_just_sent_has_no_colon_and_no_slash_me() {
    let (mut a, _tx, _rx) = tab();
    a.line.replace_range(0, 0, "/me goes to the store");
    send_focused(&mut a);
    let status = a.status.clone();
    let m = a.channels[0]
        .messages
        .front()
        .unwrap_or_else(|| panic!("no stand-in; status {status:?}"));
    assert!(m.extra.action, "the stand-in is an action");
    assert_eq!(
        m.text, "/me goes to the store",
        "a refusal still gets the typed words back"
    );
    let row = row_of(&drawn(&a), "goes to the store");
    assert!(row.contains("you goes to the store"), "{row}");
    assert!(!row.contains("you:") && !row.contains("/me"), "{row}");
}

// ... and when its echo takes the stand-in's place
#[test]
fn the_echo_of_a_me_line_you_sent_has_no_colon() {
    let (mut a, tx, _rx) = tab();
    a.me = vec!["you".into()];
    a.line.replace_range(0, 0, "/me goes to the store");
    send_focused(&mut a);
    let raw = live_me("goes to the store").replace("kevin00n", "you");
    assert!(net::forward(heatsync_core::proto::parse(&raw), &tx));
    crate::feed::drain_feed(&mut a);
    assert_eq!(
        a.channels[0].messages.len(),
        1,
        "the echo took the stand-in's place"
    );
    let m = &a.channels[0].messages[0];
    assert!(m.extra.action && m.extra.send.is_none());
    let row = row_of(&drawn(&a), "goes to the store");
    assert!(row.contains("you goes to the store"), "{row}");
    assert!(!row.contains("you:"), "{row}");
}

// a /me line from live chat: no colon, the words in the name's colour, italic
#[test]
fn a_live_me_line_has_no_colon_and_its_words_are_italic() {
    let (mut a, tx, _rx) = tab();
    assert!(net::forward(
        heatsync_core::proto::parse(&live_me("waves hello")),
        &tx
    ));
    crate::feed::drain_feed(&mut a);
    let buf = drawn(&a);
    let row = row_of(&buf, "waves hello");
    assert!(row.contains("kevin00n waves hello"), "{row}");
    assert!(!row.contains(':'), "{row}");
    let y = rows(&buf)
        .iter()
        .position(|r| r.contains("waves hello"))
        .unwrap();
    let x = rows(&buf)[y].find("waves").unwrap();
    let x = rows(&buf)[y][..x].chars().count() as u16;
    assert!(buf[(x, y as u16)].modifier.contains(Modifier::ITALIC));
}

// and a plain line beside it keeps its colon
#[test]
fn a_plain_line_keeps_its_colon() {
    let (mut a, tx, _rx) = tab();
    let raw = live_me("waves hello").replace(r#""isAction":true,"#, "");
    assert!(net::forward(heatsync_core::proto::parse(&raw), &tx));
    crate::feed::drain_feed(&mut a);
    let row = row_of(&drawn(&a), "waves hello");
    assert!(row.contains("kevin00n: waves hello"), "{row}");
}

// a /me line the scrollback tells: the archive's row has no wrapper and no flag, twitch's own line for it does
#[test]
fn a_me_line_from_the_scrollback_has_no_colon() {
    let (mut a, _tx, _rx) = tab();
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "kevin00n", "waves hello", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m.id = Some(ID.into());
    let body = serde_json::json!({"messages": [format!(
        "@color=#ff0000;id={ID};mod=0 :kevin00n!kevin00n@kevin00n.tmi.twitch.tv PRIVMSG #x_7 :\u{1}ACTION waves hello\u{1}"
    )]});
    let mut hist = vec![m];
    crate::histflags::mark(&mut hist, &crate::histflags::read(&body));
    a.channels[0].backfill("x_7", hist);
    let row = row_of(&drawn(&a), "waves hello");
    assert!(row.contains("kevin00n waves hello"), "{row}");
    assert!(!row.contains(':'), "{row}");
}
