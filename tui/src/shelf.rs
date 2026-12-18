//! the emote list's own memory: the emotes you pinned and the last ones you sent. the account's pins are
//! read when a login is here (a terminal login can read them, never write them); this machine keeps its
//! own in `favorites` next to the config, and the last 24 sent in `recent`. both stay on this machine.
//! only a live run writes (the demo and the tests never touch the real files).

use std::path::{Path, PathBuf};

use heatsync_core::emote::Emote;
use heatsync_core::favorites::{self, Favorites, Recents, Toggled};
use heatsync_core::law::key_of;

use crate::app::{App, Feed};

fn path(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join(name))
}

fn read(p: &Path) -> String {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() as usize <= favorites::MAX_FILE) {
        return String::new();
    }
    std::fs::read(p).map_or_else(
        |_| String::new(),
        |b| String::from_utf8_lossy(&b).into_owned(),
    )
}

#[derive(Default)]
pub(crate) struct State {
    /// what the account pinned, read at start and when its settings change.
    pub(crate) account: Vec<Emote>,
    /// what this machine pinned.
    pub(crate) device: Favorites,
    pub(crate) recents: Recents,
}

/// what a press of the favorite key did, for the status line.
pub(crate) enum Pinned {
    Added,
    Removed,
    Full,
    /// the account holds this one, and a terminal login cannot change the account's list.
    Account,
}

impl State {
    pub(crate) fn load() -> State {
        State {
            account: Vec::new(),
            device: path("favorites")
                .map_or_else(Favorites::default, |p| Favorites::parse(&read(&p))),
            recents: path("recent").map_or_else(Recents::default, |p| Recents::parse(&read(&p))),
        }
    }

    /// the account's pins, then this machine's.
    pub(crate) fn favorites(&self) -> Vec<Emote> {
        favorites::merged(&self.account, &self.device)
    }
}

fn keep(app: &App, name: &str, text: &str) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let Some(p) = path(name) else { return };
    if text.is_empty() {
        let _ = std::fs::remove_file(&p);
    } else if let Err(e) = crate::usagestore::write_atomic(&p, text) {
        crate::config::save_failed(name, &e);
    }
}

/// pin `e` on this machine, or take it off. one the account holds is the account's to change.
pub(crate) fn toggle(app: &mut App, e: &Emote) -> Pinned {
    let k = key_of(e);
    if app.shelf.account.iter().any(|a| key_of(a) == k) {
        return Pinned::Account;
    }
    match app.shelf.device.toggle(e) {
        Toggled::Full => Pinned::Full,
        t => {
            let text = if app.shelf.device.is_empty() {
                String::new()
            } else {
                app.shelf.device.render()
            };
            keep(app, "favorites", &text);
            if t == Toggled::Added {
                Pinned::Added
            } else {
                Pinned::Removed
            }
        }
    }
}

/// a send went out with these pictures: they lead the recents.
pub(crate) fn sent(app: &mut App, keys: &[String]) {
    app.shelf.recents.note(keys);
    let text = app.shelf.recents.render();
    keep(app, "recent", &text);
}
