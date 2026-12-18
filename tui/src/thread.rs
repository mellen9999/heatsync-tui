//! a reply's thread (desktop: app/chain.rs): `t` on the line under the message cursor shows
//! only that reply chain, oldest first, the new replies landing at the bottom as they come;
//! `t` or esc goes back, `r` replies as ever. the chain is core `chain`: the root, and every
//! line that names it or answers a member. a line with nothing around it says so.

use crate::app::App;
use heatsync_core::chain::{self, Found};
use heatsync_core::i18n::tr;
use heatsync_core::{scroll, TabKind};
use std::collections::HashSet;

/// `t` in the message cursor on a line: its thread opens. nothing to open says why.
pub(crate) fn open(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let Some(i) = scroll::index_of(ch.seq, ch.messages.len(), app.cursor) else {
        return;
    };
    let id = ch.messages[i].id.clone().unwrap_or_default();
    let feed = ch.kind == TabKind::Feed;
    match chain::open(&ch.messages, &id) {
        Found::Root(r) => {
            // a feed post's replies opened: one click on the post
            if feed {
                crate::devsync::opened(app, &r);
            }
            app.thread = Some(r);
            app.status = None;
        }
        Found::Alone => app.status = Some(tr("chain.no_thread").into()),
        Found::Cant => app.status = Some(tr("chain.cant_thread").into()),
    }
}

/// the ids of the open thread's lines in the focused tab, found afresh so a reply that just
/// landed is in it.
pub(crate) fn ids(app: &App) -> Option<HashSet<String>> {
    let root = app.thread.as_deref()?;
    Some(chain::members(&app.channels.get(app.focus)?.messages, root))
}

/// move the message cursor `d` lines along the thread (not the tab): `i64::MIN` = its first.
pub(crate) fn step(app: &mut App, d: i64) {
    let Some(set) = ids(app) else {
        return;
    };
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let hits: Vec<usize> = (0..ch.messages.len())
        .filter(|&i| {
            ch.messages[i]
                .id
                .as_deref()
                .is_some_and(|m| set.contains(m))
        })
        .collect();
    let Some(here) = scroll::index_of(ch.seq, ch.messages.len(), app.cursor) else {
        return;
    };
    let at = hits
        .iter()
        .position(|&h| h >= here)
        .unwrap_or(hits.len().saturating_sub(1));
    // an open thread whose lines have all scrolled away has no hits: nothing to step to, and no range
    // for `clamp` to take
    let last = (hits.len() as i64 - 1).max(0);
    let to = (at as i64).saturating_add(d).clamp(0, last);
    if let Some(&i) = hits.get(to as usize) {
        app.cursor = scroll::abs_of(ch.seq, ch.messages.len(), i);
    }
}

#[cfg(test)]
mod tests;
