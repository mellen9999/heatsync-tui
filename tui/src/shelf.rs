//! the emote list's own memory: the emotes you pinned and the last ones you sent. with a heatsync login a
//! pin goes to the account like the other apps' pins (its list is read, changed by that one emote and written
//! back, one change at a time); one the account would not take stays pinned on this machine, and the app says
//! so once. without a login this machine keeps the pins in `favorites` next to the config, and the last 24
//! sent are in `recent`. both files stay on this machine. only a live run writes (the demo and the tests
//! never touch the real files).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;

use heatsync_core::emote::Emote;
use heatsync_core::favorites::{self, Favorites, Recents, Toggled};
use heatsync_core::i18n::tr;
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
    /// a change the account would not take has been said this run.
    said_failed: bool,
}

/// what a press of the favorite key did, for the status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pinned {
    Added,
    Removed,
    Full,
    /// the account holds this one and there is no login here to change it.
    Account,
}

impl State {
    pub(crate) fn load() -> State {
        State {
            account: Vec::new(),
            device: path("favorites")
                .map_or_else(Favorites::default, |p| Favorites::parse(&read(&p))),
            recents: path("recent").map_or_else(Recents::default, |p| Recents::parse(&read(&p))),
            said_failed: false,
        }
    }

    /// the account's pins, then this machine's.
    pub(crate) fn favorites(&self) -> Vec<Emote> {
        favorites::merged(&self.account, &self.device)
    }
}

/// this machine's pins as the file holds them (the command line has no app to ask).
pub(crate) fn device_favorites() -> Favorites {
    path("favorites").map_or_else(Favorites::default, |p| Favorites::parse(&read(&p)))
}

/// this machine's pins, written (the command line's `emotes import`).
pub(crate) fn keep_device_favorites(f: &Favorites) {
    let Some(p) = path("favorites") else { return };
    let text = f.render();
    if let Err(e) = crate::usagestore::write_atomic(&p, &text) {
        crate::config::save_failed("favorites", &e);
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

/// one change to the account's pins, filed by the one worker in the order it was made.
type Job = (
    crate::hsauth::Client,
    Emote,
    bool,
    Sender<crate::mutesync::Msg>,
);

fn queue() -> &'static Sender<Job> {
    static Q: OnceLock<Sender<Job>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            while let Ok((client, e, add, out)) = rx.recv() {
                // one change that blows up must not stop the ones behind it
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    file(&client, &e, add, &out)
                }));
            }
        });
        tx
    })
}

/// file one pin on the account and tell the app what its list is now, or why it did not go.
fn file(client: &crate::hsauth::Client, e: &Emote, add: bool, out: &Sender<crate::mutesync::Msg>) {
    use crate::hsauth::Pinning;
    use crate::mutesync::Msg;
    match client.pin(e, add) {
        Ok(Pinning::Done(list)) => {
            let _ = out.send(Msg::PulledFavorites(list));
        }
        Ok(Pinning::Full) => {
            let _ = out.send(Msg::PinFailed(
                e.clone(),
                add,
                tr("emotes.pin_account_full").into(),
            ));
        }
        Ok(Pinning::Cannot) => {
            let _ = out.send(Msg::PinFailed(
                e.clone(),
                add,
                tr("emotes.pin_account_cannot").into(),
            ));
        }
        Err(why) => {
            if crate::hsauth::is_logged_out(&why) {
                client.forget();
                let _ = out.send(Msg::LoggedOut);
            }
            let _ = out.send(Msg::PinFailed(e.clone(), add, why));
        }
    }
}

/// the login that files pins: a live run with a heatsync login.
fn account_of(app: &App) -> Option<crate::hsauth::Client> {
    matches!(app.feed, Feed::Live { .. })
        .then(|| app.hs.clone())
        .flatten()
}

/// pin `e`, or take it off. with a heatsync login the account's list is the home of a pin (it shows at once
/// and is filed behind): this machine keeps the ones it already had, and the ones the account would not take.
pub(crate) fn toggle(app: &mut App, e: &Emote) -> Pinned {
    let k = key_of(e);
    let client = account_of(app);
    if let Some(at) = app.shelf.account.iter().position(|a| key_of(a) == k) {
        let Some(c) = client else {
            return Pinned::Account;
        };
        app.shelf.account.remove(at);
        let _ = queue().send((c, e.clone(), false, app.sync.0.clone()));
        return Pinned::Removed;
    }
    if let (Some(c), false) = (client, app.shelf.device.has(&k)) {
        if app.shelf.account.len() >= favorites::MAX {
            return Pinned::Full;
        }
        app.shelf.account.push(e.clone());
        let _ = queue().send((c, e.clone(), true, app.sync.0.clone()));
        return Pinned::Added;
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

/// the account would not take a change to its pins: what the list shows goes back to what it was, and a
/// pin that did not go stays pinned on this machine. said once a run.
pub(crate) fn failed(app: &mut App, e: &Emote, added: bool, why: &str) {
    let k = key_of(e);
    let kept = if added {
        app.shelf.account.retain(|a| key_of(a) != k);
        let kept = app.shelf.device.has(&k) || app.shelf.device.toggle(e) == Toggled::Added;
        let text = app.shelf.device.render();
        keep(app, "favorites", &text);
        kept
    } else {
        if !app.shelf.account.iter().any(|a| key_of(a) == k) {
            app.shelf.account.push(e.clone());
        }
        false
    };
    if std::mem::replace(&mut app.shelf.said_failed, true) {
        return;
    }
    let key = match (added, kept) {
        (true, true) => "emotes.pin_kept",
        (true, false) => "emotes.pin_lost",
        (false, _) => "emotes.unpin_failed",
    };
    app.status = Some(heatsync_core::i18n::trf(
        key,
        &[("name", &e.name), ("why", why)],
    ));
}

/// a send went out with these pictures: they lead the recents.
pub(crate) fn sent(app: &mut App, keys: &[String]) {
    app.shelf.recents.note(keys);
    let text = app.shelf.recents.render();
    keep(app, "recent", &text);
}
