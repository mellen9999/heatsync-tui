//! OSC 8 hyperlinks for the follow pages ("follow on twitch", "follow on kick", "subscribe on youtube"):
//! a terminal that knows the sequence makes the address a link you can click; one that does not shows
//! the address as plain text, which is why the words always carry it.
//!
//! the frame is drawn as ever. afterwards the finished buffer is read for an address that is exactly one
//! of the pages `heatsync_core::followlink` writes, with a blank after it (a wrapped one is cut short and
//! is not a page); those cells are written between the open and the close of a link to that same text.
//! nothing here builds an address: the target is the text that is on screen, and only when it passes
//! the same check that wrote it.

use ratatui::buffer::Buffer;

/// a stretch of one screen row, columns `x0..x1`, and where it points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) y: u16,
    pub(crate) x0: u16,
    pub(crate) x1: u16,
    pub(crate) url: String,
}

/// does this terminal take the sequence? a real terminal, not the console (which would print what follows
/// the `8` as text) or a dumb one.
pub(crate) fn available(term: &str, console: bool) -> bool {
    !console && !matches!(term, "" | "linux" | "dumb")
}

/// start of a link to `url`.
pub(crate) fn open(url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\")
}

/// end of the link.
pub(crate) const CLOSE: &str = "\x1b]8;;\x1b\\";

fn url_byte(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-._~%:/@".contains(c)
}

/// the follow pages written out on the screen: each one whole, in reading order.
pub(crate) fn scan(buf: &Buffer) -> Vec<Span> {
    let mut out = Vec::new();
    let area = buf.area;
    for y in area.y..area.y + area.height {
        // one char per cell: a single ascii symbol as itself, anything else (a wide glyph, a picture) as a gap
        let row: Vec<char> = (area.x..area.x + area.width)
            .map(|x| {
                let mut it = buf[(x, y)].symbol().chars();
                match (it.next(), it.next()) {
                    (Some(c), None) if c.is_ascii() => c,
                    _ => '\u{0}',
                }
            })
            .collect();
        let mut i = 0;
        while i + 8 <= row.len() {
            if !row[i..].starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/']) {
                i += 1;
                continue;
            }
            let end = row[i..]
                .iter()
                .position(|c| !url_byte(*c))
                .map_or(row.len(), |n| i + n);
            let whole = row.get(end).is_some_and(|c| *c == ' ');
            let text: String = row[i..end].iter().collect();
            if whole && heatsync_core::followlink::is_page(&text) {
                out.push(Span {
                    y,
                    x0: area.x + i as u16,
                    x1: area.x + end as u16,
                    url: text,
                });
            }
            i = end.max(i + 1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    fn buf(rows: &[&str]) -> Buffer {
        let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as u16;
        let mut b = Buffer::empty(Rect::new(0, 0, w + 2, rows.len() as u16));
        for (y, r) in rows.iter().enumerate() {
            b.set_string(0, y as u16, r, ratatui::style::Style::new());
        }
        b
    }

    #[test]
    fn a_follow_page_on_screen_is_a_link_to_itself() {
        let b = buf(&[
            " follow on twitch: https://www.twitch.tv/zq7",
            "x https://kick.com/zq-7 y",
        ]);
        let got = scan(&b);
        assert_eq!(
            got,
            [
                Span {
                    y: 0,
                    x0: 19,
                    x1: 44,
                    url: "https://www.twitch.tv/zq7".into()
                },
                Span {
                    y: 1,
                    x0: 2,
                    x1: 23,
                    url: "https://kick.com/zq-7".into()
                },
            ]
        );
    }

    #[test]
    fn nothing_else_is_made_a_link() {
        for line in [
            "see https://example.com/zq7 now",
            "https://www.twitch.tv/zq7/videos ok",
            "https://kick.com/zq7. ok",
            "https://kick.com/ZQ7 ok",
            "https://kick.com.evil.example/zq7 ok",
            "https://kick.com/zq7?x=1 ok",
        ] {
            assert_eq!(scan(&buf(&[line])), [], "{line}");
        }
    }

    #[test]
    fn a_page_cut_short_by_the_edge_is_not_a_page() {
        // the row ends inside the name: a longer name wrapped onto the next row
        let mut b = Buffer::empty(Rect::new(0, 0, 25, 1));
        b.set_string(
            0,
            0,
            "https://www.twitch.tv/zq7",
            ratatui::style::Style::new(),
        );
        assert_eq!(scan(&b), [], "no blank after it: it may go on");
    }

    #[test]
    fn the_sequence_is_the_standard_one() {
        assert_eq!(
            open("https://kick.com/x"),
            "\x1b]8;;https://kick.com/x\x1b\\"
        );
        assert_eq!(CLOSE, "\x1b]8;;\x1b\\");
    }

    #[test]
    fn the_console_and_a_dumb_terminal_are_never_asked() {
        assert!(available("xterm-256color", false));
        assert!(available("tmux-256color", false));
        assert!(!available("xterm-256color", true));
        assert!(!available("linux", false));
        assert!(!available("dumb", false));
        assert!(!available("", false));
    }
}
