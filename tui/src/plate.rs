//! the message under the cursor is one white plate with black text, the way hover and the
//! active tab are: every cell of every row it takes (mark, name, text, the reply-context line,
//! the gutter of a wrapped row, an opened run's members), edge to edge. no colour survives on
//! it, so a coloured row never reads as a patchwork. emote pictures are drawn over it.

use ratatui::style::{Color, Modifier, Style};

use crate::layout::RowPlan;

pub(crate) const PLATE: Style = Style::new().fg(Color::Black).bg(Color::White);

/// put the cursor's plate under every cell of `rows`. a span keeps its own attributes
/// (bold, underline, strike) and loses its colours.
pub(crate) fn lay(rows: &mut [RowPlan]) {
    for r in rows {
        r.line.style = PLATE;
        for sp in &mut r.line.spans {
            sp.style = PLATE.add_modifier(sp.style.add_modifier & !Modifier::REVERSED);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::{App, InputMode};
    use crate::special::tests::app;
    use heatsync_core::Platform;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::style::Color;
    use ratatui::Terminal;

    const W: u16 = 40;
    const H: u16 = 8;

    fn line(user: &str, text: &str) -> heatsync_core::Message {
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
        m.extra.send = None;
        m
    }

    fn shown(a: &App) -> Buffer {
        let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
        t.draw(|f| {
            let mode = crate::draw::emote_mode(a);
            crate::draw::draw_active(f, f.area(), a, mode)
        })
        .unwrap();
        t.backend().buffer().clone()
    }

    /// two plain lines, then a coloured, highlighted reply that wraps; the cursor on the reply
    fn with_cursor() -> App {
        let mut a = app();
        a.channels[0].record(line("old", "an older line"), 1);
        let mut m = line("answerer", &"words ".repeat(12));
        m.color = Some("#ff0000".into());
        m.reply_to = Some("old".into());
        m.extra.reply_text = "an older line".into();
        m.extra.highlight = true;
        a.channels[0].record(m, 1);
        a.mode = InputMode::Cursor;
        a.cursor = a.channels[0].seq - 1;
        a
    }

    #[test]
    fn every_cell_of_the_cursored_message_is_black_on_white_edge_to_edge() {
        let b = shown(&with_cursor());
        // bottom-anchored: the reply line, then its wrapped rows; find where the plate starts
        let white = |y: u16| (0..W).all(|x| b[(x, y)].bg == Color::White);
        let rows: Vec<u16> = (1..H).filter(|&y| white(y)).collect();
        assert!(
            rows.len() >= 3,
            "the reply line and its wrapped rows: {rows:?}"
        );
        for &y in &rows {
            for x in 0..W {
                let c = &b[(x, y)];
                assert_eq!(
                    (c.fg, c.bg),
                    (Color::Black, Color::White),
                    "({x},{y}) {c:?}"
                );
            }
        }
        // …and it is the message, not the pane: the older line above is not on the plate
        let old = (1..H).find(|&y| {
            (0..W)
                .map(|x| b[(x, y)].symbol())
                .collect::<String>()
                .contains("an older line")
                && !rows.contains(&y)
        });
        assert!(old.is_some_and(|y| !white(y)), "{rows:?}");
    }

    #[test]
    fn a_span_keeps_bold_and_strike_but_no_colour() {
        use ratatui::style::{Modifier, Style};
        use ratatui::text::{Line, Span};
        let mut rows = vec![crate::layout::RowPlan {
            line: Line::from(vec![
                Span::styled(
                    "a",
                    Style::new()
                        .fg(Color::Red)
                        .add_modifier(Modifier::BOLD | Modifier::REVERSED),
                ),
                Span::styled("b", Style::new().fg(Color::Rgb(1, 2, 3)).bg(Color::Blue)),
            ]),
            places: Vec::new(),
            h: 1,
        }];
        super::lay(&mut rows);
        let s = &rows[0].line.spans;
        assert_eq!(s[0].style, super::PLATE.add_modifier(Modifier::BOLD));
        assert_eq!(s[1].style, super::PLATE);
        assert_eq!(rows[0].line.style, super::PLATE);
    }
}
