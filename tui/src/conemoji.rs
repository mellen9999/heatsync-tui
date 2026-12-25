//! an emoji the linux console cannot draw. its font has 256 or 512 glyphs and
//! no emoji, so the kernel draws each as the font's stand-in block (a white
//! square, said nothing). where no picture is drawn instead (pictures off, no
//! colour emoji font, a sequence the font lacks, and every text row: the
//! composer, the footer, a reply's context) it is a dim `::` filling its two
//! cells: plain ascii every console font has, the width of the emoji, so a line
//! never moves whether its picture exists or not (a mark's own stand-in rule), and
//! not `?`, which is the key that lists the keys. it says "an emoji was here",
//! not which: there is no table of emoji names, on purpose.
//!
//! the text underneath is never touched: copy, search and sending read the
//! message, not the screen.

use heatsync_core::emoji::{cluster, indicator};
use ratatui::buffer::Buffer;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

/// what an emoji with no picture shows: one character per cell of its two.
pub(crate) const STAND_IN: &str = "::";

/// the stand-in's look on top of the text's own (a fill or stripe stays under it).
pub(crate) fn style(base: Style) -> Style {
    base.patch(crate::palette::DIM_TAG)
}

/// a cell holding an emoji (or half a flag, which the console cannot draw either).
fn is_emoji(symbol: &str) -> bool {
    cluster(symbol).is_some() || symbol.chars().next().is_some_and(indicator)
}

/// on the finished console frame, before its colours are settled: every emoji
/// left as text becomes the stand-in, one character in each cell it covers (a
/// lone regional indicator covers one).
pub(crate) fn stand_in(buf: &mut Buffer) {
    let w = usize::from(buf.area.width).max(1);
    let marks: Vec<char> = STAND_IN.chars().collect();
    for i in 0..buf.content.len() {
        let symbol = buf.content[i].symbol();
        if !is_emoji(symbol) {
            continue;
        }
        let cells = UnicodeWidthStr::width(symbol).clamp(1, marks.len());
        let st = style(buf.content[i].style());
        // never past the end of its row
        let cells = cells.min(w - i % w);
        for (k, m) in marks.iter().take(cells).enumerate() {
            let mut b = [0; 4];
            buf.content[i + k]
                .set_symbol(m.encode_utf8(&mut b))
                .set_style(st);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    fn row(buf: &Buffer, w: u16) -> String {
        (0..w).map(|x| buf[(x, 0)].symbol()).collect()
    }

    #[test]
    fn every_emoji_left_as_text_becomes_the_stand_in_in_its_own_cells() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 24, 1));
        buf.set_string(0, 0, "a🌇b 🇯🇵 👨‍👩‍👧 1️⃣ ♥ ©", Style::new());
        let before = row(&buf, 24);
        stand_in(&mut buf);
        let after = row(&buf, 24);
        assert_eq!(after.trim_end(), "a::b :: :: :: ♥ ©", "{before:?}");
        // the words after an emoji stay where they were
        assert_eq!(buf[(3, 0)].symbol(), "b");
        assert_eq!(buf[(1, 0)].fg, crate::palette::READ);
        assert_eq!(
            buf[(2, 0)].fg,
            crate::palette::READ,
            "both cells of the mark are dim"
        );
    }

    #[test]
    fn half_a_flag_and_lone_joiners_never_draw_a_block() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 12, 1));
        buf.set_string(0, 0, "🇯🇵🇺 x\u{200D}\u{FE0F}y", Style::new());
        stand_in(&mut buf);
        assert!(!row(&buf, 12).contains('\u{1F1FA}'));
        // a lone joiner and selector ride the letter before them, never a cell of their own
        let r = row(&buf, 12);
        assert!(r.starts_with("::: x") && r.contains('y'), "{r:?}");
    }

    #[test]
    fn a_wall_of_emoji_is_one_pass() {
        let wall: String = (0..500)
            .map(|i| char::from_u32(0x1F300 + i).unwrap())
            .collect();
        let mut buf = Buffer::empty(Rect::new(0, 0, 200, 8));
        for y in 0..8 {
            buf.set_string(0, y, &wall, Style::new());
        }
        stand_in(&mut buf);
        assert!(buf.content.iter().all(|c| !is_emoji(c.symbol())));
    }
}
