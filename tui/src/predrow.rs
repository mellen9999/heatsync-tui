//! the prediction row at the top of the chat: `prediction title · a 45% vs b 55%`, the clock (or
//! `locked`, `ended`, `refunded`) held at the right edge, and a `×` at the very end that closes it.

use heatsync_core::pred::Row;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::layout::fit;
use crate::palette;

/// the close mark at the right end of the row.
pub(crate) const CLOSE: &str = "×";
/// the cells that close it: the mark and the space before it (a bigger target for a finger or a hand).
pub(crate) const CLOSE_W: u16 = 2;

pub(crate) fn line(r: &Row, width: u16) -> Line<'static> {
    let tail = format!(" {}", r.tail);
    let tw = UnicodeWidthStr::width(tail.as_str()) as u16 + CLOSE_W;
    // the clock keeps its place: the words give way, never the time
    let room = width.saturating_sub(tw);
    let head = fit(format!("{} {}", r.label, r.body), room);
    let hw = UnicodeWidthStr::width(head.as_str()) as u16;
    let label_len = (r.label.len() + 1).min(head.len());
    // the nearest character edge at or before it (`floor_char_boundary` is only stable from rust 1.91)
    let mut cut = label_len;
    while !head.is_char_boundary(cut) {
        cut -= 1;
    }
    let (label, body) = head.split_at(cut);
    let gap = width.saturating_sub(hw + tw);
    let hue = if r.clock {
        palette::HEAD
    } else {
        palette::WARN_BOLD
    };
    Line::from(vec![
        Span::styled(label.to_string(), palette::DIM_TAG),
        Span::styled(body.to_string(), palette::TEXT),
        Span::raw(" ".repeat(gap as usize)),
        Span::styled(tail, hue),
        Span::styled(format!(" {CLOSE}"), palette::DIM_TAG),
    ])
}
