//! vim power in the message cursor: a count before a move (`5j`), and a visual range (`v` from the cursor,
//! then j / k to grow it) that `y` copies as lines and `L` copies as links.

use crate::app::App;
use crossterm::event::KeyCode;
use heatsync_core::chain::{self, Found};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{filter, scroll, Message};

/// the most a count can say: a held digit never runs the cursor through the whole ring by accident.
const MAX_COUNT: u32 = 999;

/// a digit typed in the cursor builds the count the next move takes (a leading 0 is not one). true = taken.
pub(super) fn digit(app: &mut App, code: KeyCode) -> bool {
    let KeyCode::Char(c @ '0'..='9') = code else {
        return false;
    };
    if c == '0' && app.count == 0 {
        return false;
    }
    app.count = (app.count * 10 + c.to_digit(10).unwrap_or(0)).min(MAX_COUNT);
    app.ask(app.count.to_string(), |a| a.count > 0);
    true
}

/// the count typed before this key (1 when none), and it is spent: any key takes it.
pub(super) fn take_count(app: &mut App) -> i64 {
    let n = std::mem::take(&mut app.count);
    if n > 0 && app.status.as_deref() == Some(n.to_string().as_str()) {
        app.status = None;
    }
    i64::from(n.max(1))
}

/// `v` in the cursor: start a range at the line under it, or end the one that is up.
pub(super) fn toggle(app: &mut App) {
    app.range = match app.range {
        Some(_) => None,
        None => Some(app.cursor),
    };
    app.status = app.range.map(|_| tr("input.status_visual").into());
}

/// the range's ends as places in the tab (oldest first): the anchor's line (or the oldest held, when it has
/// left the ring) to the cursor's.
pub(crate) fn bounds(app: &App) -> Option<(usize, usize)> {
    let anchor = app.range?;
    let ch = app.channels.get(app.focus)?;
    let (seq, len) = (ch.seq, ch.messages.len());
    let at = scroll::index_of(seq, len, app.cursor)?;
    let from = scroll::index_of(seq, len, anchor).unwrap_or(0);
    Some((from.min(at), from.max(at)))
}

/// the shown lines of the range, oldest first.
fn lines(app: &App) -> Vec<&Message> {
    let (Some((lo, hi)), Some(ch)) = (bounds(app), app.channels.get(app.focus)) else {
        return Vec::new();
    };
    ch.messages
        .range(lo..=hi)
        .filter(|m| !filter::hidden(m))
        .collect()
}

/// a line as it reads in the copy: `name: words` (an event row, its headline).
fn as_text(m: &Message) -> String {
    let words = if m.text.is_empty() {
        m.note.as_ref().map(|n| n.what.as_str()).unwrap_or_default()
    } else {
        m.text.as_str()
    };
    match (m.user.is_empty(), words.is_empty()) {
        (true, _) => words.to_string(),
        (false, true) => m.user.clone(),
        (false, false) => format!("{}: {words}", m.user),
    }
}

/// what `y` copies from the range: one `name: words` row per shown line, oldest first.
pub(super) fn copied(app: &App) -> Vec<String> {
    lines(app).into_iter().map(as_text).collect()
}

/// `y` with a range up: every line of it, one per row, then the range ends. false = no range.
pub(super) fn yank(app: &mut App) -> bool {
    if app.range.is_none() {
        return false;
    }
    let text = copied(app);
    app.range = None;
    let n = text.len().to_string();
    crate::copyto::put(
        app,
        &text.join("\n"),
        &trf("input.status_visual_lines", &[("n", &n)]),
    );
    true
}

/// the rows `C` copies: the whole reply thread around the line under the cursor (the open thread, in the
/// thread view), oldest first, one `name: words` row each. `Err` = the locale key of why there is none.
pub(super) fn thread_text(app: &App) -> Result<Vec<String>, &'static str> {
    let ch = app.channels.get(app.focus).ok_or("chain.cant_thread")?;
    let root = match app.thread.clone() {
        Some(r) => r,
        None => {
            let id = scroll::index_of(ch.seq, ch.messages.len(), app.cursor)
                .and_then(|i| ch.messages[i].id.clone())
                .unwrap_or_default();
            match chain::open(&ch.messages, &id) {
                Found::Root(r) => r,
                Found::Alone => return Err("chain.no_thread"),
                Found::Cant => return Err("chain.cant_thread"),
            }
        }
    };
    let ids = chain::members(&ch.messages, &root);
    Ok(ch
        .messages
        .iter()
        .filter(|m| m.id.as_deref().is_some_and(|i| ids.contains(i)) && !filter::hidden(m))
        .map(as_text)
        .collect())
}

/// `C`: the site's copy thread, to the clipboard.
pub(super) fn copy_thread(app: &mut App) {
    match thread_text(app) {
        Ok(text) => {
            let n = text.len().to_string();
            crate::copyto::put(
                app,
                &text.join("\n"),
                &trf("input.status_visual_lines", &[("n", &n)]),
            );
        }
        Err(why) => app.status = Some(tr(why).into()),
    }
}

/// `L` with a range up: the link of every line of it that has one, one per row, then the range ends.
/// false = no range.
pub(super) fn links(app: &mut App) -> bool {
    if app.range.is_none() {
        return false;
    }
    let found: Vec<String> = match app.channels.get(app.focus) {
        Some(ch) => lines(app)
            .into_iter()
            .filter_map(|m| crate::copyto::link_of(ch, m))
            .collect(),
        None => Vec::new(),
    };
    app.range = None;
    if found.is_empty() {
        app.status = Some(tr("copy.no_link").into());
        return true;
    }
    let n = found.len().to_string();
    crate::copyto::put(
        app,
        &found.join("\n"),
        &trf("input.status_visual_links", &[("n", &n)]),
    );
    true
}
