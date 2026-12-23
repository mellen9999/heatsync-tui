//! the row at the top of the feed tab: `1 follows  2 hot  3 new`, the view on screen in reverse. the keys are the
//! numbers (`feedview::key`), a click on a name picks it (`mouse::click`, from the cells drawn here), and a
//! follows view with nobody to show says so (`empty`).

use heatsync_core::i18n::tr;
use heatsync_core::TabKind;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::feedview::{name, View, ROW};
use crate::palette;

/// the two blanks between names.
const GAP: &str = "  ";

/// the row's line, and the cell each name covers as columns from the left edge (`x0..x1`).
fn line(current: &View) -> (Line<'static>, Vec<(u16, u16, View)>) {
    let mut spans = Vec::new();
    let mut cells = Vec::new();
    let mut x = 0u16;
    for (n, v) in ROW.iter().enumerate() {
        if n > 0 {
            spans.push(Span::styled(GAP, palette::TEXT));
            x += GAP.len() as u16;
        }
        let text = format!("{} {}", n + 1, name(v));
        let w = UnicodeWidthStr::width(text.as_str()) as u16;
        let style = if v == current {
            palette::SEL
        } else {
            palette::TEXT
        };
        spans.push(Span::styled(text, style));
        cells.push((x, x + w, v.clone()));
        x += w;
    }
    (Line::from(spans), cells)
}

/// draw the row on the first line of `area` (the chat area, whichever side the tab bar sits on) and keep
/// where its names are for the clicks.
pub(crate) fn draw(f: &mut Frame, area: Rect, app: &App) {
    let (line, cells) = line(&app.special.feed_view);
    f.render_widget(Paragraph::new(line), area);
    let mut hits = app.special.feed_row.borrow_mut();
    hits.clear();
    for (x0, x1, v) in cells {
        // a name the width cuts off is not a place to click
        if x1 <= area.width {
            hits.push((Rect::new(area.x + x0, area.y, x1 - x0, 1), v));
        }
    }
}

/// the one plain line a follows view with nobody in it says, when its read is back and no live post of a
/// followed author has joined: the way out (hot) is named in it.
pub(crate) fn empty(app: &App) -> Option<&'static str> {
    let ch = app.channels.get(app.focus)?;
    (ch.kind == TabKind::Feed
        && app.special.feed_view == View::Following
        && app.special.feed_settled
        && ch.messages.iter().all(heatsync_core::filter::hidden))
    .then(|| tr("feedview.follows_none"))
}
