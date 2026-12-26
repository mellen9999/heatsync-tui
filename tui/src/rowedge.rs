//! the left edge of a row: a chatter's first line since you opened the app wears a yellow cell at the start of
//! each of its rows, the way the desktop app draws a yellow bar down the row's left side. the cell is the
//! row's own first cell, coloured, so nothing moves and no column is spent on it: the first row's is black
//! on yellow over its first letter, a wrapped row's is its blank hang indent. the console never draws it
//! (every name ends in a plain `:` there).

use crate::layout::RowPlan;
use ratatui::style::{Color, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthChar;

/// the edge cell: black on yellow, so a letter in it still reads.
pub(crate) const EDGE: Style = Style::new().fg(Color::Black).bg(Color::Yellow);

/// put the edge on every row of a message from row `skip` on (a reply's dim context row stays plain). a row
/// whose first cell holds a picture is left alone: the picture is drawn over it.
pub(crate) fn mark(rows: &mut [RowPlan], skip: usize) {
    for r in rows.iter_mut().skip(skip) {
        if r.places.iter().any(|p| p.col == 0) {
            continue;
        }
        let Some(at) = r.line.spans.iter().position(|s| !s.content.is_empty()) else {
            continue;
        };
        let sp = &mut r.line.spans[at];
        let mut chars = sp.content.char_indices();
        let Some((_, first)) = chars.next() else {
            continue;
        };
        // a base letter keeps its combining marks in the same cell
        let mut end = first.len_utf8();
        for (i, c) in chars {
            if c.width() != Some(0) {
                break;
            }
            end = i + c.len_utf8();
        }
        let style = sp.style;
        let rest = sp.content[end..].to_string();
        let head = Span::styled(sp.content[..end].to_string(), EDGE);
        sp.content = rest.into();
        let tail_empty = sp.content.is_empty();
        r.line.spans.insert(at, head);
        if tail_empty {
            r.line.spans.remove(at + 1);
        } else {
            r.line.spans[at + 1].style = style;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Place;
    use ratatui::text::Line;

    fn row(spans: Vec<Span<'static>>) -> RowPlan {
        RowPlan {
            line: Line::from(spans),
            places: Vec::new(),
            h: 1,
        }
    }

    fn flat(r: &RowPlan) -> String {
        r.line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn the_first_cell_turns_yellow_and_the_text_is_unchanged() {
        let mut rows = [row(vec![Span::raw("bob: hi")])];
        mark(&mut rows, 0);
        assert_eq!(flat(&rows[0]), "bob: hi");
        assert_eq!(rows[0].line.spans[0].content, "b");
        assert_eq!(rows[0].line.spans[0].style, EDGE);
        assert_eq!(rows[0].line.spans[1].content, "ob: hi");
    }

    #[test]
    fn a_hang_indent_becomes_a_clean_yellow_cell() {
        let mut rows = [row(vec![Span::raw("  more words")])];
        mark(&mut rows, 0);
        assert_eq!(flat(&rows[0]), "  more words");
        assert_eq!(rows[0].line.spans[0].content, " ");
        assert_eq!(rows[0].line.spans[0].style, EDGE);
    }

    #[test]
    fn a_one_cell_span_is_replaced_not_left_empty() {
        let mut rows = [row(vec![Span::raw("x"), Span::raw("y")])];
        mark(&mut rows, 0);
        assert_eq!(flat(&rows[0]), "xy");
        assert!(rows[0].line.spans.iter().all(|s| !s.content.is_empty()));
    }

    #[test]
    fn a_wide_letter_and_a_combining_mark_stay_whole() {
        let mut rows = [
            row(vec![Span::raw("e\u{301}x")]),
            row(vec![Span::raw("名x")]),
        ];
        mark(&mut rows, 0);
        assert_eq!(rows[0].line.spans[0].content, "e\u{301}");
        assert_eq!(rows[1].line.spans[0].content, "名");
    }

    #[test]
    fn a_replys_context_row_and_a_row_starting_with_a_picture_stay_plain() {
        let mut pic = row(vec![Span::raw("  x")]);
        pic.places.push(Place {
            col: 0,
            w: 2,
            key: "k".into(),
        });
        let mut rows = [row(vec![Span::raw("ctx")]), pic];
        mark(&mut rows, 1);
        assert_eq!(rows[0].line.spans.len(), 1);
        assert_eq!(rows[1].line.spans.len(), 1);
    }
}
