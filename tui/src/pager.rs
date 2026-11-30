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
    }
    .clamp(floor, last);
    ch.view = (to < last).then(|| scroll::abs_of(ch.seq, len, to as usize));
}

#[cfg(test)]
mod tests;
