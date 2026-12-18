//! ctrl+k: search the whole public archive without leaving the app (the site's ctrl+k, its log search).
//! the view and its keys are the log view's (userlog.rs): type the words and enter, tab narrows it to the
//! room of the tab it was opened from and back, enter on a line opens that room's log at the line, esc
//! closes. nothing leaves the machine but the words and the room, to heatsync's own archive.

use crossterm::event::KeyEvent;
use heatsync_core::{Platform, TabKind};

use crate::app::{App, Feed, InputMode};
use crate::userlog::{self, Log};

/// the room tab narrows the search to: the tab in front's, when it is one room the archive keys by name.
fn here(app: &App) -> Option<String> {
    let ch = app.channels.get(app.focus)?;
    if ch.kind != TabKind::Channel || ch.merged() {
        return None;
    }
    // a youtube video room is no archive room; a handle's is
    if ch.platform == Platform::Youtube && !ch.name.starts_with('@') {
        return None;
    }
    let room = ch.name.trim_start_matches(['#', '@']).to_ascii_lowercase();
    (!room.is_empty()).then_some(room)
}

/// ctrl+k in the chat.
pub(crate) fn open(app: &mut App) {
    let start: userlog::Start = if matches!(app.feed, Feed::Mock(_)) {
        userlog::mock_ask
    } else {
        userlog::ask
    };
    app.archive = Some(Log::archive(here(app), start));
    app.mode = InputMode::Archive;
    app.status = None;
}

pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let Some(l) = app.archive.as_mut() else {
        app.mode = InputMode::Normal;
        return;
    };
    if l.key(k) {
        app.archive = None;
        app.mode = InputMode::Normal;
    }
}

/// take finished pages, ask for the next near the end (once per tick).
pub(crate) fn pump(app: &mut App) {
    if let Some(l) = app.archive.as_mut() {
        l.pump();
    }
}

#[cfg(test)]
mod tests;
