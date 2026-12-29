//! a crossterm backend that holds ratatui's diff instead of writing it, so the
//! caller can decide how it reaches the terminal: as-is, or after a real
//! terminal scroll that already moved the pixels and text (see scroll.rs).
//! everything but `draw` and the cursor position (remembered, never asked) is passed straight through.

use ratatui::backend::{Backend, ClearType, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use std::io::{self, Stdout, Write};
use unicode_width::UnicodeWidthStr;

use crate::hyperlink::{self, Span};
use crate::sched::FrameOut;
use crate::scroll::Shift;

type Held = Vec<(u16, u16, Cell)>;

pub struct HeldBackend<W: Write = FrameOut<Stdout>> {
    inner: CrosstermBackend<W>,
    held: Held,
    /// whether the terminal's cursor is shown, as this backend last left it: ratatui asks for it hidden
    /// on every frame, and asking again writes bytes into a screen that has not changed. none = not
    /// known (see [`HeldBackend::forget_cursor`]).
    shown: Option<bool>,
    /// where we last put the cursor: ratatui asks before a clear, and asking the
    /// terminal can time out (a late reply from tmux) — it is never asked.
    cursor: Position,
    /// the stretches of this frame that are hyperlinks (see hyperlink.rs): written between a link's open and close.
    links: Vec<Span>,
}

impl<W: Write> HeldBackend<W> {
    pub fn new(out: W) -> Self {
        Self {
            inner: CrosstermBackend::new(out),
            held: Vec::new(),
            shown: None,
            cursor: Position::ORIGIN,
            links: Vec::new(),
        }
    }

    /// the hyperlinks of the frame about to be written.
    pub(crate) fn set_links(&mut self, links: Vec<Span>) {
        self.links = links;
    }

    /// which link the cell at (x, y) belongs to.
    fn link_at(&self, x: u16, y: u16) -> Option<usize> {
        self.links
            .iter()
            .position(|l| l.y == y && (l.x0..l.x1).contains(&x))
    }

    /// something else may have changed the terminal's cursor (a stop and a continue, a clear): the next
    /// frame says again whether it is shown.
    pub fn forget_cursor(&mut self) {
        self.shown = None;
    }

    /// the bytes that put the terminal's cursor back where this backend last placed it: a picture
    /// (sixel, kitty, the animation of one) leaves it wherever it ended. nothing while the cursor is
    /// hidden, which is every frame but a text box with the bar cursor in it.
    pub fn cursor_restore(&self) -> Vec<u8> {
        if self.shown == Some(true) {
            format!("\x1b[{};{}H", self.cursor.y + 1, self.cursor.x + 1).into_bytes()
        } else {
            Vec::new()
        }
    }

    /// bytes for the terminal that are not cells (bell, title, notification), written now on
    /// the same writer the frames use. call between draws.
    pub fn write_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.inner.write_all(bytes)?;
        Backend::flush(&mut self.inner)
    }

    /// the cells the held diff writes, as (column, row).
    pub fn held_cells(&self) -> Vec<(u16, u16)> {
        self.held.iter().map(|(x, y, _)| (*x, *y)).collect()
    }

    /// write the held diff exactly as ratatui produced it.
    pub fn release(&mut self) -> io::Result<()> {
        let held = std::mem::take(&mut self.held);
        self.paint(&held)
    }

    /// scroll the rows `shift` names with a real terminal scroll, then write
    /// `cells` (the diff against the scrolled screen) instead of the held diff.
    pub fn scroll_then_paint(
        &mut self,
        shift: Shift,
        cells: &[(u16, u16, Cell)],
        erase: &[ratatui::layout::Rect],
    ) -> io::Result<()> {
        self.held.clear();
        // text over an image's cells is what makes a terminal drop it — and
        // only that: a scroll alone carries a sixel out of the region.
        write!(&mut self.inner, "\x1b[0m")?;
        for r in erase {
            for y in r.y..r.y + r.height {
                write!(
                    &mut self.inner,
                    "\x1b[{};{}H{}",
                    y + 1,
                    r.x + 1,
                    " ".repeat(r.width as usize)
                )?;
            }
        }
        // reset first: the scroll fills new rows with the current background.
        // DECSTBM homes the cursor and the region is reset right after, so
        // nothing leaks into the cell writes that follow (each starts with a move).
        write!(
            &mut self.inner,
            "\x1b[0m\x1b[{};{}r\x1b[{}S\x1b[r",
            shift.top + 1,
            shift.top + shift.h,
            shift.k
        )?;
        self.paint(cells)
    }

    fn paint(&mut self, cells: &[(u16, u16, Cell)]) -> io::Result<()> {
        // no cells, no bytes: the writer ends every draw with a colour reset, even for none
        if !cells.is_empty() {
            if self.links.is_empty() {
                self.inner.draw(no_trailing_blanks(cells))?;
            } else {
                self.paint_linked(cells)?;
            }
        }
        // a frame's links are that frame's
        self.links.clear();
        Backend::flush(&mut self.inner)
    }

    /// the cells in runs: each run of one link is written between that link's open and close, the rest as ever.
    fn paint_linked(&mut self, cells: &[(u16, u16, Cell)]) -> io::Result<()> {
        let items: Vec<(u16, u16, &Cell)> = no_trailing_blanks(cells).collect();
        let mut i = 0;
        while i < items.len() {
            let at = self.link_at(items[i].0, items[i].1);
            let mut j = i + 1;
            while j < items.len() && self.link_at(items[j].0, items[j].1) == at {
                j += 1;
            }
            if let Some(k) = at {
                let open = hyperlink::open(&self.links[k].url);
                self.inner.write_all(open.as_bytes())?;
            }
            self.inner.draw(items[i..j].iter().copied())?;
            if at.is_some() {
                self.inner.write_all(hyperlink::CLOSE.as_bytes())?;
            }
            i = j;
        }
        Ok(())
    }
}

/// the cells to write, less the blank ratatui adds after an emoji sequence with U+FE0F (a wide cell). it
/// writes that blank straight after the emoji as if the emoji took one cell; a terminal that draws it in
/// two (foot, kitty, wezterm) has already covered that column, so the blank landed one column on and
/// moved the rest of the line right, and the next frame cleared one column too few. skipped, the cell
/// after is written with a move of its own, and the terminal clears the emoji's second cell itself.
fn no_trailing_blanks(cells: &[(u16, u16, Cell)]) -> impl Iterator<Item = (u16, u16, &Cell)> {
    let mut wide_end: Option<(u16, u16)> = None;
    cells.iter().filter_map(move |(x, y, c)| {
        let trail = wide_end.is_some_and(|(wx, wy)| wy == *y && *x == wx);
        wide_end = None;
        if trail && c.symbol() == " " {
            return None;
        }
        let s = c.symbol();
        if s.contains('\u{FE0F}') && UnicodeWidthStr::width(s) > 1 {
            wide_end = Some((*x + 1, *y));
        }
        Some((*x, *y, c))
    })
}

impl<W: Write> Backend for HeldBackend<W> {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.held.extend(content.map(|(x, y, c)| (x, y, c.clone())));
        Ok(())
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        if self.shown == Some(false) {
            return Ok(());
        }
        self.inner.hide_cursor()?;
        self.shown = Some(false);
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        if self.shown == Some(true) {
            return Ok(());
        }
        self.inner.show_cursor()?;
        self.shown = Some(true);
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let position = position.into();
        self.inner.set_cursor_position(position)?;
        self.cursor = position;
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.forget_cursor();
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> io::Result<Size> {
        self.inner.size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        Backend::flush(&mut self.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sched::SyncGate;
    use ratatui::layout::Rect;
    use ratatui::widgets::Paragraph;
    use ratatui::{Terminal, TerminalOptions, Viewport};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// one frame the way the main loop writes it: open, draw, release, close. what reached the writer.
    fn frame(
        t: &mut Terminal<HeldBackend<crate::sched::FrameOut<Sink>>>,
        gate: &SyncGate,
        sink: &Sink,
        text: &str,
    ) -> String {
        sink.0.lock().unwrap().clear();
        gate.open();
        t.draw(|f| f.render_widget(Paragraph::new(text.to_string()), f.area()))
            .unwrap();
        t.backend_mut().release().unwrap();
        let mut end = gate.out(sink.clone());
        crate::sched::close_frame(gate, &mut end, true, false, |_| Ok(())).unwrap();
        String::from_utf8(sink.0.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn a_frame_of_a_screen_that_has_not_changed_writes_no_bytes() {
        let (gate, sink) = (SyncGate::default(), Sink::default());
        let mut t = Terminal::with_options(
            HeldBackend::new(gate.out(sink.clone())),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, 20, 2)),
            },
        )
        .unwrap();
        let first = frame(&mut t, &gate, &sink, "hello");
        assert!(
            first.starts_with("\x1b[?2026h") && first.ends_with("\x1b[?2026l"),
            "{first:?}"
        );
        assert!(first.contains("hello"), "{first:?}");
        // the same screen again, and again: nothing is written, not even an empty frame
        for _ in 0..3 {
            assert_eq!(frame(&mut t, &gate, &sink, "hello"), "");
        }
        // it changes: written again, whole
        let next = frame(&mut t, &gate, &sink, "hullo");
        assert!(
            next.starts_with("\x1b[?2026h") && next.ends_with("\x1b[?2026l"),
            "{next:?}"
        );
        assert!(next.contains('u'), "{next:?}");
        // the terminal's cursor may have been shown by something else: it is hidden again
        t.backend_mut().forget_cursor();
        assert!(frame(&mut t, &gate, &sink, "hullo").contains("\x1b[?25l"));
    }

    /// the screen of a terminal that draws an emoji presentation sequence (a base + U+FE0F, joined
    /// or not) in two cells, as foot, kitty and wezterm do: the bytes of one frame run through it.
    /// a char of width 0 rides the cell before it; a joiner makes the next char ride too.
    fn screen(bytes: &str, rows: &mut [Vec<char>]) {
        let (mut x, mut y, mut join) = (0usize, 0usize, false);
        let mut it = bytes.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\x1b' {
                let mut csi = String::new();
                for n in it.by_ref() {
                    if n.is_ascii_alphabetic() {
                        if n == 'H' {
                            let mut p = csi.split(';').map(|v| v.parse::<usize>().unwrap_or(1));
                            y = p.next().unwrap_or(1) - 1;
                            x = p.next().unwrap_or(1) - 1;
                        }
                        break;
                    }
                    csi.push(n);
                }
                continue;
            }
            let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if c == '\u{200d}' {
                join = true;
            } else if c == '\u{fe0f}' {
                // widens the one-cell char before it to two
                if x > 0 && x < rows[y].len() && rows[y][x - 1] != '\0' && rows[y][x] != '\0' {
                    rows[y][x] = '\0';
                    x += 1;
                }
            } else if w == 0 || join {
                join = false;
            } else if x + w <= rows[y].len() {
                rows[y][x] = c;
                // the second cell of a wide char holds nothing
                for k in 1..w {
                    rows[y][x + k] = '\0';
                }
                x += w;
            }
        }
    }

    fn text(rows: &[Vec<char>], y: usize) -> String {
        rows[y]
            .iter()
            .filter(|c| **c != '\0')
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// ratatui writes the blank cell after an emoji sequence with U+FE0F straight after it, as if the
    /// emoji took one cell: on a terminal that draws it in two, everything after it on the line sat one
    /// column right of where the frame put it, and the next frame cleared one column too few, leaving
    /// the line's last letter on the screen for good.
    #[test]
    fn a_text_emoji_does_not_move_the_words_after_it_and_leaves_nothing_behind() {
        let (gate, sink) = (SyncGate::default(), Sink::default());
        let mut t = Terminal::with_options(
            HeldBackend::new(gate.out(sink.clone())),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, 24, 2)),
            },
        )
        .unwrap();
        let mut rows = vec![vec![' '; 24]; 2];
        // a tab switch: the line goes over another tab's text
        screen(&frame(&mut t, &gate, &sink, &"x".repeat(24)), &mut rows);
        let line = "ab \u{1F3F3}\u{FE0F}\u{200D}\u{1F308} done \u{2764}\u{FE0F} end";
        screen(&frame(&mut t, &gate, &sink, line), &mut rows);
        // the words sit where the frame put them: each emoji is two cells wide
        assert_eq!(text(&rows, 0), "ab \u{1F3F3} done \u{2764} end");
        assert_eq!(rows[0][6], 'd', "{:?}", rows[0]);
        assert_eq!(rows[0][11], '\u{2764}', "{:?}", rows[0]);
        assert_eq!(rows[0][14], 'e', "{:?}", rows[0]);
        // the next frame is empty: the line is gone, all of it
        screen(&frame(&mut t, &gate, &sink, ""), &mut rows);
        assert_eq!(text(&rows, 0), "");
    }

    /// a clear asks where the cursor is; that answer comes from what we set, never
    /// from the terminal, whose late reply used to end the app.
    #[test]
    fn the_cursor_position_is_remembered_not_asked() {
        let mut b = HeldBackend::new(io::sink());
        assert_eq!(b.get_cursor_position().unwrap(), Position::ORIGIN);
        b.set_cursor_position(Position::new(3, 4)).unwrap();
        assert_eq!(b.get_cursor_position().unwrap(), Position::new(3, 4));
    }

    /// a picture leaves the cursor where it ended: a shown cursor (the box's bar) is put back, a hidden one
    /// asks for nothing.
    #[test]
    fn a_shown_cursor_is_put_back_after_the_pictures_and_a_hidden_one_is_not() {
        let mut b = HeldBackend::new(io::sink());
        b.set_cursor_position(Position::new(3, 4)).unwrap();
        assert!(b.cursor_restore().is_empty());
        b.show_cursor().unwrap();
        assert_eq!(b.cursor_restore(), b"\x1b[5;4H");
        b.hide_cursor().unwrap();
        assert!(b.cursor_restore().is_empty());
    }
}
