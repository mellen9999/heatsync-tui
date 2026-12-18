//! the keys of the chat search (see find.rs): `/` opens it in normal mode, typing narrows the
//! tab to the matching lines, enter keeps it, `n` / `N` walk the matches (newer / older,
//! wrapping), esc clears it and puts the view back where it was.

use crate::app::{App, InputMode};
use crate::pager::TabId;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::{scroll, TabKind};

/// the focused tab is the mod log: its search has an action as well as a word.
pub(crate) fn on_modlog(app: &App) -> bool {
    app.channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::ModLog)
}

/// `/` in normal mode.
pub(crate) fn open(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    app.search.clear();
    app.search.from = ch.view;
    app.mode = InputMode::Search;
    app.status = None;
}

/// a key while the query is being typed.
pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let mut q = app.search.query.clone();
    match k.code {
        // on the mod log the word goes first and the filter second
        KeyCode::Esc if on_modlog(app) && !q.is_empty() => q.clear(),
        KeyCode::Esc => return close(app),
        KeyCode::Tab if on_modlog(app) => app.search.cycle_action(),
        KeyCode::Enter => {
            app.mode = InputMode::Normal;
            // nothing typed: nothing to keep
            if app.search.on.is_none() {
                close(app);
            }
            return;
        }
        KeyCode::Backspace => {
            q.pop();
        }
        KeyCode::Char('u') if ctrl => q.clear(),
        KeyCode::Char(c) if !ctrl => q.push(c),
        _ => return,
    }
    app.search.set(&q);
    // a new query starts from the newest match
    if let Some(ch) = app.channels.get_mut(app.focus) {
        ch.view = None;
    }
}

/// esc: no search, and the view goes back.
pub(crate) fn close(app: &mut App) {
    let id = crate::pager::tab_id(app);
    app.mode = InputMode::Normal;
    restore(app, id);
}

/// end the search of the tab named `id`: its view goes back to where `/` found it.
pub(crate) fn restore(app: &mut App, id: TabId) {
    let from = app.search.from;
    app.search.clear();
    let Some(id) = id else {
        return;
    };
    if let Some(ch) = app
        .channels
        .iter_mut()
        .find(|c| (c.kind, c.name.as_str(), c.platform) == (id.0, id.1.as_str(), id.2))
    {
        let first = ch.seq - ch.messages.len() as u64;
        ch.view = from.filter(|a| *a >= first && *a < ch.seq);
    }
}

/// `n` / `N`: the next (`dir` > 0, newer) or previous (older) match, wrapping. starts at the
/// oldest for `n`, the newest for `N`.
pub(crate) fn step(app: &mut App, dir: i64) {
    let Some(f) = app.search.on.clone() else {
        return;
    };
    let Some(ch) = app.channels.get_mut(app.focus) else {
        return;
    };
    let len = ch.messages.len();
    let modlog = ch.kind == TabKind::ModLog;
    let hits: Vec<usize> = (0..len).filter(|&i| f.test(&ch.messages[i])).collect();
    let n = hits.len() as i64;
    if n == 0 {
        let none = if modlog {
            "modlog.no_match"
        } else {
            "find.none"
        };
        app.search.note = heatsync_core::i18n::tr(none).into();
        return;
    }
    let here = ch
        .view
        .and_then(|a| scroll::index_of(ch.seq, len, a))
        .unwrap_or(len - 1);
    let cur = hits.iter().position(|&h| h == here);
    let k = match cur {
        Some(c) => (c as i64 + dir).rem_euclid(n),
        None if dir > 0 => 0,
        None => n - 1,
    } as usize;
    let to = hits[k];
    ch.view = (to + 1 < len).then(|| scroll::abs_of(ch.seq, len, to));
    app.search.note = format!("{}/{}", k + 1, n);
}

/// how many lines of the focused tab match, for the footer.
pub(crate) fn found(app: &App) -> usize {
    match (&app.search.on, app.channels.get(app.focus)) {
        (Some(f), Some(ch)) => ch.messages.iter().filter(|m| f.test(m)).count(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
