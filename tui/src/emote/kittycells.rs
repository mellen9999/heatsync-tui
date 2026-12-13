//! kitty pictures as ordinary buffer cells. ratatui-image's own widget puts a whole row of placeholders
//! (and, the first time, the picture's upload) into ONE cell's symbol and marks the cells after it
//! skipped. ratatui's diff takes that symbol's printed width for the cells it covers, so the text after
//! an emote on a row was never written and what was there before stayed on screen. here every cell of
//! the picture holds just its own placeholder: one column wide, row and column spelled out, the image
//! id in the cell's colour. the diff then treats it like any letter, and the upload goes out beside the
//! frame (see `take_transmit`), not inside a cell.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui_image::protocol::Protocol;
use ratatui_image::Image;
use std::cell::Cell;

/// the placeholder character kitty draws a piece of the picture at.
pub const PLACEHOLDER: char = '\u{10EEEE}';

/// kitty's row/column numbering marks: the first ones of its published list. a picture is at most a few
/// rows tall and a dozen columns wide, so these are plenty (a bigger one is not drawn as a picture).
const MARKS: [char; 32] = [
    '\u{305}', '\u{30D}', '\u{30E}', '\u{310}', '\u{312}', '\u{33D}', '\u{33E}', '\u{33F}',
    '\u{346}', '\u{34A}', '\u{34B}', '\u{34C}', '\u{350}', '\u{351}', '\u{352}', '\u{357}',
    '\u{35B}', '\u{363}', '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}',
    '\u{36A}', '\u{36B}', '\u{36C}', '\u{36D}', '\u{36E}', '\u{36F}', '\u{483}', '\u{484}',
];

/// one picture (one animation frame) the terminal can be told to draw with placeholders.
pub struct KittyPic {
    /// the upload, as the terminal takes it (already wrapped for tmux when inside it).
    transmit: String,
    rgb: (u8, u8, u8),
    /// the mark for the id's top byte.
    extra: char,
    cols: u16,
    rows: u16,
    sent: Cell<bool>,
}

impl KittyPic {
    /// take the upload and the id out of what ratatui-image wrote for this frame, once, when it is
    /// built. `None` when the shape is not the one expected (the picture then falls back to the name).
    /// what it holds in memory: its upload.
    pub fn bytes(&self) -> usize {
        self.transmit.len()
    }

    pub fn from_protocol(proto: &Protocol, cols: u16, rows: u16) -> Option<KittyPic> {
        if cols == 0
            || rows == 0
            || usize::from(cols) > MARKS.len()
            || usize::from(rows) > MARKS.len()
        {
            return None;
        }
        let mut scratch = Buffer::empty(Rect::new(0, 0, cols, rows));
        ratatui::widgets::Widget::render(Image::new(proto), scratch.area, &mut scratch);
        let first = scratch.cell((0, 0))?.symbol();
        // upload, then: save cursor, 24-bit colour = the id, placeholder + row/column/id-top marks
        let at = first.find("\x1b[s")?;
        let (transmit, rest) = (&first[..at], &first[at + 3..]);
        let rest = rest.strip_prefix("\x1b[38;2;")?;
        let (rgb, rest) = rest.split_once('m')?;
        let mut n = rgb.split(';').map(|v| v.parse::<u8>());
        let rgb = (n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?);
        let mut ch = rest.chars();
        (ch.next()? == PLACEHOLDER).then_some(())?;
        let (_row, _col, extra) = (ch.next()?, ch.next()?, ch.next()?);
        Some(KittyPic {
            transmit: transmit.to_owned(),
            rgb,
            extra,
            cols,
            rows,
            sent: Cell::new(false),
        })
    }

    /// the upload, the first time it is asked for and never again: the terminal keeps the picture.
    pub fn take_transmit(&self) -> Option<&str> {
        (!self.sent.replace(true)).then_some(self.transmit.as_str())
    }

    /// fill the cells of `rect` with this picture's placeholders. a cell is one column wide, so the
    /// frame's diff writes it only when it changed, and the text next to it is never skipped.
    pub fn paint(&self, buf: &mut Buffer, rect: Rect) {
        let (r, g, b) = self.rgb;
        let mut sym = String::with_capacity(16);
        for y in 0..rect.height.min(self.rows) {
            for x in 0..rect.width.min(self.cols) {
                let Some(cell) = buf.cell_mut((rect.x + x, rect.y + y)) else {
                    continue;
                };
                sym.clear();
                sym.push(PLACEHOLDER);
                sym.push(MARKS[usize::from(y)]);
                sym.push(MARKS[usize::from(x)]);
                sym.push(self.extra);
                cell.set_symbol(&sym);
                cell.set_fg(Color::Rgb(r, g, b));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui_image::picker::{Picker, ProtocolType};
    use ratatui_image::Resize;
    use unicode_width::UnicodeWidthStr;

    fn proto(cols: u16, rows: u16) -> Protocol {
        #[allow(deprecated)] // the one constructor that never asks stdin
        let mut p = Picker::from_fontsize((8, 16));
        p.set_protocol_type(ProtocolType::Kitty);
        p.new_protocol(
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                u32::from(cols) * 8,
                u32::from(rows) * 16,
                image::Rgba([200, 30, 90, 255]),
            )),
            Rect::new(0, 0, cols, rows),
            Resize::Fit(None),
        )
        .expect("encode")
    }

    #[test]
    fn every_cell_is_one_column_wide() {
        let p = KittyPic::from_protocol(&proto(4, 2), 4, 2).expect("shape");
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 3));
        p.paint(&mut buf, Rect::new(2, 1, 4, 2));
        for y in 1..3 {
            for x in 2..6 {
                assert_eq!(buf[(x, y)].symbol().width(), 1, "cell {x},{y}");
                assert_eq!(
                    buf[(x, y)].diff_option,
                    ratatui::buffer::CellDiffOption::None
                );
            }
        }
        // the cells around it are untouched
        assert_eq!(buf[(1, 1)].symbol(), " ");
        assert_eq!(buf[(6, 1)].symbol(), " ");
    }

    #[test]
    fn text_after_the_picture_is_written_by_the_diff() {
        // the bug this module exists for: the row's text after a picture was skipped
        let p = KittyPic::from_protocol(&proto(4, 2), 4, 2).expect("shape");
        let area = Rect::new(0, 0, 40, 2);
        let old = Buffer::empty(area);
        let mut new = Buffer::empty(area);
        new.set_string(0, 0, "ab", ratatui::style::Style::default());
        p.paint(&mut new, Rect::new(2, 0, 4, 2));
        new.set_string(
            6,
            0,
            "text after the emote",
            ratatui::style::Style::default(),
        );
        let written: Vec<u16> = old
            .diff(&new)
            .iter()
            .filter(|(_, y, _)| *y == 0)
            .map(|(x, _, _)| *x)
            .collect();
        // the picture's cells and every letter after it; only the spaces equal what was there
        let text = "text after the emote";
        for (i, c) in text.chars().enumerate() {
            let x = 6 + i as u16;
            assert_eq!(written.contains(&x), c != ' ', "cell {x} ({c:?})");
        }
        assert!((2..6).all(|x| written.contains(&x)));
    }

    #[test]
    fn a_moved_picture_is_rewritten_and_a_still_one_is_not() {
        let p = KittyPic::from_protocol(&proto(2, 2), 2, 2).expect("shape");
        let area = Rect::new(0, 0, 12, 4);
        let (mut a, mut b, mut c) = (
            Buffer::empty(area),
            Buffer::empty(area),
            Buffer::empty(area),
        );
        p.paint(&mut a, Rect::new(1, 1, 2, 2));
        p.paint(&mut b, Rect::new(1, 1, 2, 2));
        p.paint(&mut c, Rect::new(1, 0, 2, 2));
        assert!(a.diff(&b).is_empty());
        // one row up: three rows of two cells change (the new top, the middle, the cleared bottom)
        assert_eq!(a.diff(&c).len(), 6);
    }

    #[test]
    fn the_marks_are_the_ones_ratatui_image_writes() {
        // our row/column marks must name the same cells its own placeholders do
        let proto = proto(3, 3);
        let mut scratch = Buffer::empty(Rect::new(0, 0, 3, 3));
        ratatui::widgets::Widget::render(Image::new(&proto), scratch.area, &mut scratch);
        for y in 0..3u16 {
            let sym = scratch.cell((0, y)).unwrap().symbol().to_owned();
            let at = sym.find(PLACEHOLDER).expect("placeholder");
            let mut ch = sym[at..].chars();
            ch.next();
            assert_eq!(ch.next(), Some(MARKS[usize::from(y)]), "row {y}");
            assert_eq!(ch.next(), Some(MARKS[0]), "column 0 of row {y}");
        }
    }

    #[test]
    fn the_upload_goes_out_once() {
        let p = KittyPic::from_protocol(&proto(2, 2), 2, 2).expect("shape");
        let first = p.take_transmit().expect("first");
        assert!(first.contains("_Gq=2,"));
        assert!(first.contains("a=T,U=1"));
        assert!(p.take_transmit().is_none());
    }

    #[test]
    fn a_picture_too_big_for_the_marks_is_not_one() {
        assert!(KittyPic::from_protocol(&proto(2, 2), 33, 2).is_none());
    }
}
