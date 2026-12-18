//! scrollback without the cursor: pgup/pgdn a page, ctrl-u/ctrl-d half a page, `g` the
//! oldest line held, `G` (or end) back to live. matches the desktop (pgup/pgdn page the chat,
//! new lines never move a view scrolled back, a bar says how many are below).
//!
//! the view is one number on the tab (`Channel::view`): the absolute line parked at the
//! bottom of the pane. a step is counted in whole messages, sized by how many the pane held
//! at the last draw, so a page never skips a line however much text wraps.

use crate::app::App;
use heatsync_core::scroll;

/// how far a key moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    /// one page, overlapping by a line.
    Page(i64),
    /// half a page.
    Half(i64),
    /// the oldest line held.
    Top,
    /// back to live.
    Live,
    /// the read line, a quarter of the way down the pane.
    ReadLine,
}

/// which tab is on screen, by what names it (indexes shift when a tab closes).
pub(crate) type TabId = Option<(heatsync_core::TabKind, String, heatsync_core::Platform)>;

pub(crate) fn tab_id(app: &App) -> TabId {
    let c = app.channels.get(app.focus)?;
    Some((c.kind, c.name.clone(), c.platform))
}

/// the key may have left a tab: its last-read line goes under what was read.
pub(crate) fn left(app: &mut App, from: TabId) {
    if from.is_none() || from == tab_id(app) {
        return;
    }
    app.thread = None;
    crate::drafts::swap(app, from.clone());
    // a search belongs to the tab it was opened in
    if app.search.on.is_some() || app.mode == crate::app::InputMode::Search {
        if app.mode == crate::app::InputMode::Search {
            app.mode = crate::app::InputMode::Normal;
        }
        crate::searchkeys::restore(app, from.clone());
    }
    if let Some(c) = app
        .channels
        .iter_mut()
        .find(|c| Some((c.kind, c.name.clone(), c.platform)) == from)
    {
        c.mark_read();
    }
}

/// the read line: a thin red rule across the pane.
pub(crate) fn read_rule(width: u16) -> crate::layout::RowPlan {
    crate::layout::RowPlan {
        line: ratatui::text::Line::from(ratatui::text::Span::styled(
            "─".repeat(usize::from(width)),
            ratatui::style::Style::new().fg(ratatui::style::Color::Red),
        )),
        places: Vec::new(),
        h: 1,
    }
}

/// the view is at the oldest line held (or everything held fits the pane): going further back has nothing
/// more to show unless the tab can load older lines.
pub(crate) fn at_top(app: &App) -> bool {
    let fit = app.page_fit.get().max(2) as i64;
    let Some(ch) = app.channels.get(app.focus) else {
        return false;
    };
    let len = ch.messages.len() as i64;
    let floor = (fit - 1).min(len - 1);
    ch.view
        .and_then(|a| scroll::index_of(ch.seq, ch.messages.len(), a))
        .map_or(len <= fit, |i| i as i64 <= floor)
}

/// move the focused tab's view. a view that reaches the newest line is live again.
pub(crate) fn go(app: &mut App, step: Step) {
    let fit = app.page_fit.get().max(2) as i64;
    let Some(ch) = app.channels.get_mut(app.focus) else {
        return;
    };
    let len = ch.messages.len();
    if len == 0 {
        return;
    }
    let last = len as i64 - 1;
    let here = ch
        .view
        .and_then(|a| scroll::index_of(ch.seq, len, a))
        .map_or(last, |i| i as i64);
    // the oldest anchor that still fills a pane (the same lines as the pane holds now)
    let floor = (fit - 1).min(last);
    let to = match step {
        Step::Live => last,
        Step::Top => floor,
        Step::Page(d) => here + d * (fit - 1),
        Step::Half(d) => here + d * (fit / 2).max(1),
        Step::ReadLine => match ch.read.and_then(|a| scroll::index_of(ch.seq, len, a)) {
            // nothing newer than it, or no line: nowhere to go
            Some(i) if (i as i64) < last => i as i64 + fit * 3 / 4,
            _ => return,
        },
    }
    .clamp(floor, last);
    ch.view = (to < last).then(|| scroll::abs_of(ch.seq, len, to as usize));
}

#[cfg(test)]
mod tests;
