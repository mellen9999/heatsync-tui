//! a chatter seen for the first time wears no yellow of their own, in any tab kind and on the console:
//! the only yellow on a frame is what the line's own role, heat or event asks for.

use crate::special::tests::app;
use heatsync_core::{Channel, Message, Platform, TabKind};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use ratatui::Terminal;

fn yellow(c: Color) -> bool {
    matches!(
        c,
        Color::Yellow | Color::LightYellow | Color::Indexed(3 | 11)
    ) || c == Color::Rgb(255, 255, 0)
        || c == Color::Rgb(0x80, 0x80, 0)
}

fn said(platform: Platform, user: &str, text: &str) -> Message {
    let mut m = crate::sendmark::stand_in(platform, "x_7", user, text, 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m
}

fn frame(a: &crate::app::App) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(60, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

/// (x, y, symbol, fg, bg) of every yellow cell on the rows that carry `needle`.
fn yellow_on_rows(buf: &Buffer, needle: &str) -> Vec<(u16, u16, String, Color, Color)> {
    let mut out = Vec::new();
    for y in 0..buf.area.height {
        let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        if !row.contains(needle) {
            continue;
        }
        for x in 0..buf.area.width {
            let c = &buf[(x, y)];
            if yellow(c.fg) || yellow(c.bg) {
                out.push((x, y, c.symbol().to_string(), c.fg, c.bg));
            }
        }
    }
    out
}

/// the ways a chatter's first line reaches a tab: a plain line from a name never heard, the platform's
/// first-message line, the new-chatter ritual row, and the same line told by history.
#[derive(Clone, Copy, Debug)]
enum How {
    Plain,
    FirstMessage,
    Ritual,
    History,
}

fn first_time(how: How) -> Message {
    let mut m = said(Platform::Twitch, "bob", "hello new");
    match how {
        How::FirstMessage => m.extra.first = true,
        How::Ritual => {
            m.text.clear();
            m.note = Some(heatsync_core::Note {
                kind: heatsync_core::NoteKind::Ritual,
                what: "is new here".into(),
            });
        }
        How::Plain | How::History => {}
    }
    m
}

#[test]
fn a_chatter_heard_for_the_first_time_wears_no_yellow_in_any_tab_kind_or_on_the_console() {
    let kinds = [
        None,
        Some(TabKind::Mentions),
        Some(TabKind::Whispers),
        Some(TabKind::Feed),
        Some(TabKind::ModLog),
        Some(TabKind::Replay),
    ];
    let mut checked = 0;
    for kind in kinds {
        for merged in [false, true] {
            for console in [false, true] {
                for rgb in [false, true] {
                    for how in [How::Plain, How::FirstMessage, How::Ritual, How::History] {
                        let mut a = app();
                        a.me = vec!["me".into()];
                        a.channels[0] = match kind {
                            Some(k) => Channel::special(k, 50),
                            None => Channel::new("x_7", Platform::Twitch, 50),
                        };
                        if merged {
                            a.channels[0].extra.push((Platform::Kick, "k".into()));
                        }
                        a.focus = 0;
                        crate::layout::pretend_colorterm(rgb);
                        let _tty =
                            console.then(|| crate::tmuxenv::pretend_client("linux", "/dev/tty1"));
                        let m = first_time(how);
                        match (kind, how) {
                            (Some(_), _) => a.channels[0].deliver(m),
                            (None, How::History) => a.channels[0].backfill("x_7", vec![m]),
                            (None, _) => {
                                a.channels[0].record(m, 1);
                            }
                        }
                        let mut buf = frame(&a);
                        if console {
                            crate::conglyph::console_frame(&mut buf);
                        }
                        // the line is really on screen, so the scan below is not vacuous
                        assert!(row_text(&buf).contains("bob"), "{kind:?} {how:?}");
                        let hits = yellow_on_rows(&buf, "bob");
                        assert!(
                            hits.is_empty(),
                            "{kind:?} merged={merged} console={console} rgb={rgb} {how:?}: {hits:?}"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 6 * 2 * 2 * 2 * 4);
}

fn row_text(buf: &Buffer) -> String {
    (0..buf.area.height)
        .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
        .map(|(x, y)| buf[(x, y)].symbol().to_string())
        .collect()
}

#[test]
fn the_yellow_check_sees_yellow() {
    // the scan is not blind: a yellow cell on a row with the name is found
    let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 10, 1));
    buf.set_string(0, 0, "bob: hi", ratatui::style::Style::new());
    assert!(yellow_on_rows(&buf, "bob").is_empty());
    buf[(0, 0)].set_fg(Color::Yellow);
    assert_eq!(yellow_on_rows(&buf, "bob").len(), 1);
    buf[(0, 0)].set_fg(Color::Indexed(11));
    assert_eq!(yellow_on_rows(&buf, "bob").len(), 1);
}
