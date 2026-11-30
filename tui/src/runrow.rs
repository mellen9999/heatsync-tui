//! a folded run of timeouts and bans (core `runs`): `▸ 5 people timed out`, and when opened
//! (enter in the message cursor) `▾` over one line per person. red once anyone was banned,
//! green while they were all timeouts.

use crate::layout::Rows;
use heatsync_core::runs::Run;
use ratatui::style::{Color, Style};
use ratatui::text::Span;

use crate::app::App;
use heatsync_core::scroll;

pub(crate) fn lay(b: &mut Rows, run: &Run) {
    let hue = Style::new().fg(if run.red() { Color::Red } else { Color::Green });
    b.prefix(Span::styled(if run.open { "▾" } else { "▸" }, hue), 1);
    b.prefix(Span::raw(" "), 1);
    for w in run.header().split(' ') {
        b.word(w, hue);
    }
    if !run.open {
        return;
    }
    for line in run.lines() {
        b.newline();
        b.prefix(Span::raw("  "), 2);
        for w in line.split(' ').filter(|w| !w.is_empty()) {
            b.word(w, hue);
        }
    }
    if run.unlisted() > 0 {
        b.newline();
        b.prefix(Span::raw("  "), 2);
        let more = heatsync_core::i18n::trf("runs.and_more", &[("n", &run.unlisted().to_string())]);
        for w in more.split(' ') {
            b.word(w, hue);
        }
    }
}

/// the run under the message cursor, if that line is one.
fn under_cursor(app: &mut App) -> Option<&mut Run> {
    let ch = app.channels.get_mut(app.focus)?;
    let i = scroll::index_of(ch.seq, ch.messages.len(), app.cursor)?;
    ch.messages[i].extra.run.as_deref_mut().filter(|r| r.many())
}

/// is the cursor on a run? (the footer then names its key.)
pub(crate) fn on_run(app: &App) -> bool {
    let Some(ch) = app.channels.get(app.focus) else {
        return false;
    };
    scroll::index_of(ch.seq, ch.messages.len(), app.cursor)
        .and_then(|i| ch.messages[i].extra.run.as_deref())
        .is_some_and(Run::many)
}

/// enter in the message cursor: open the run under it, or close it again. false = no run there.
pub(crate) fn toggle(app: &mut App) -> bool {
    match under_cursor(app) {
        Some(r) => {
            r.open = !r.open;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests;
