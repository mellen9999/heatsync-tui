//! the text layer's side of the deal. an emote's cells are NBSP — blank like a
//! space, but different from the space that scrolls in behind a departing
//! emote, so the diff rewrites exactly those cells and the console itself
//! erases the stale pixels. while an emote is painted its cells are also marked
//! `skip`: the diff never emits them, so the console never blanks pixels we
//! just drew. `Cell` equality includes `skip`, so a cell that stops being
//! reserved always differs from its old self and IS emitted.

use ratatui::buffer::{Buffer, CellDiffOption};

pub const NBSP: &str = "\u{a0}";

/// a placement may skip its cells only when it will really be painted this
/// frame: on screen, loaded, and inside the budget. anything else stays plain
/// NBSP — blank until its turn — so the console blanks what the cells held.
pub fn admit(visible: bool, ready: bool, budget: &mut usize) -> bool {
    if !(visible && ready && *budget > 0) {
        return false;
    }
    *budget -= 1;
    true
}

/// look at the FINISHED frame: the placement is ours only if every cell of its
/// rect is still the reserved NBSP (a popup drawn over the chat wins, and the
/// emote is not painted over it). with `skip`, the cells are then marked so the
/// diff leaves them be.
pub fn claim(buf: &mut Buffer, col: u16, row: u16, w: u16, h: u16, skip: bool) -> bool {
    let area = buf.area;
    let inside = w > 0
        && h > 0
        && col >= area.x
        && row >= area.y
        && u32::from(col) + u32::from(w) <= u32::from(area.right())
        && u32::from(row) + u32::from(h) <= u32::from(area.bottom());
    if !inside {
        return false;
    }
    let reserved = (row..row + h)
        .all(|y| (col..col + w).all(|x| buf.cell((x, y)).is_some_and(|c| c.symbol() == NBSP)));
    if reserved && skip {
        for y in row..row + h {
            for x in col..col + w {
                if let Some(c) = buf.cell_mut((x, y)) {
                    c.set_diff_option(CellDiffOption::Skip);
                }
            }
        }
    }
    reserved
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    fn reserved_buf() -> Buffer {
        let mut b = Buffer::empty(Rect::new(0, 0, 10, 4));
        for y in 1..3 {
            for x in 2..5 {
                b.cell_mut((x, y)).unwrap().set_symbol(NBSP);
            }
        }
        b
    }

    #[test]
    fn cells_skip_only_when_visible_ready_and_in_budget() {
        let mut n = 2;
        assert!(!admit(false, true, &mut n));
        assert!(!admit(true, false, &mut n));
        assert_eq!(n, 2);
        assert!(admit(true, true, &mut n));
        assert!(admit(true, true, &mut n));
        assert!(!admit(true, true, &mut n));
        assert_eq!(n, 0);
    }

    #[test]
    fn a_claimed_placement_is_never_emitted_by_the_diff() {
        let before = Buffer::empty(Rect::new(0, 0, 10, 4));
        let mut now = reserved_buf();
        assert!(claim(&mut now, 2, 1, 3, 2, true));
        assert!(before.diff(&now).is_empty());
    }

    #[test]
    fn an_unclaimed_placement_is_emitted_so_the_console_blanks_it() {
        let before = Buffer::empty(Rect::new(0, 0, 10, 4));
        let mut now = reserved_buf();
        assert!(claim(&mut now, 2, 1, 3, 2, false));
        assert_eq!(before.diff(&now).len(), 6);
    }

    #[test]
    fn a_departed_emote_is_emitted_even_as_plain_nbsp_or_a_space() {
        let mut was = reserved_buf();
        assert!(claim(&mut was, 2, 1, 3, 2, true));
        // the emote left and the cells are plain NBSP now (over budget, hidden)
        let plain = reserved_buf();
        assert_eq!(was.diff(&plain).len(), 6);
        // or text scrolled in behind it
        let spaces = Buffer::empty(Rect::new(0, 0, 10, 4));
        assert_eq!(was.diff(&spaces).len(), 6);
    }

    #[test]
    fn a_popup_over_the_chat_wins_and_the_cells_are_left_alone() {
        let mut now = reserved_buf();
        now.set_string(3, 1, "popup", ratatui::style::Style::default());
        assert!(!claim(&mut now, 2, 1, 3, 2, true));
        // no cell of the covered placement was marked, so the popup is emitted
        let before = Buffer::empty(Rect::new(0, 0, 10, 4));
        assert!(before.diff(&now).iter().any(|(x, y, _)| (*x, *y) == (3, 1)));
        assert_eq!(now.cell((2, 1)).unwrap().diff_option, CellDiffOption::None);
    }

    #[test]
    fn a_rect_off_the_buffer_is_not_claimed() {
        let mut now = reserved_buf();
        assert!(!claim(&mut now, 9, 1, 3, 2, true));
        assert!(!claim(&mut now, 2, 3, 3, 2, true));
        assert!(!claim(&mut now, 2, 1, 0, 2, true));
    }
}
