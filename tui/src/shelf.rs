//! the emote list's own memory: the emotes you pinned and the last ones you sent. one list of pins lives on this
//! machine (`favorites`, up to 300, each with the time it was added or last used, never sent anywhere); with a
//! heatsync login the account carries its 32 most recently used, like the other apps' pins. a pin never says
//! "full": past the limit the one used longest ago quietly goes. a change is filed on the account behind the
//! screen: its list is read, taken in, the change is made on it, and its copy is written back, one change at a
//! time. one the account would not take stays pinned on this machine, and the app says so once. the last 24 sent
//! are in `recent`. both files stay on this machine. only a live run writes (the demo and the tests never touch
//! the real files).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;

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

fn read(p: &Path, cap: usize) -> String {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() as usize <= cap) {
        return String::new();
    }
    std::fs::read(p).map_or_else(
        |_| String::new(),
        |b| String::from_utf8_lossy(&b).into_owned(),
    )
}

/// now, in milliseconds: the time a pin is added or used (this machine's own, never sent).
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Default)]
pub(crate) struct State {
    /// every pin this machine knows, the account's and its own.
    pub(crate) favs: Favorites,
    pub(crate) recents: Recents,
    /// changes filed on the account that it has not answered for yet: its older list must not undo them.
    pub(crate) pending: u32,
    /// a change the account would not take has been said this run.
    said_failed: bool,
    /// this run already offered a list that never met the account's (once: a refusal must not be asked again forever).
    offered: bool,
}

/// what a press of the favorite key did, for the status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pinned {
    Added,
    Removed,
}

impl State {
    pub(crate) fn load() -> State {
        State {
            favs: path("favorites").map_or_else(Favorites::default, |p| {
                Favorites::parse(&read(&p, favorites::MAX_LIST_FILE))
            }),
            recents: path("recent").map_or_else(Recents::default, |p| {
                Recents::parse(&read(&p, favorites::MAX_FILE))
            }),
            ..State::default()
        }
    }
}

/// is a heatsync login here: the account's pins are shown, and changes go to it.
fn signed(app: &App) -> bool {
    app.hs.is_some()
}

/// is `e` pinned now (the account's or this machine's, as `favorites` shows them).
pub(crate) fn pinned(app: &App, e: &Emote) -> bool {
    app.shelf.favs.has(&key_of(e), signed(app))
}

/// the pins to show: the account's and this machine's with a login here, only this machine's without one.
pub(crate) fn favorites(app: &App) -> Vec<Emote> {
    app.shelf.favs.emotes(signed(app))
}

/// what the account carries of them (a list code holds no more than that): the 32 most recently used.
pub(crate) fn account_favorites(app: &App) -> Vec<Emote> {
    app.shelf.favs.account_emotes(signed(app))
}

/// this machine's pins as the file holds them (the command line has no app to ask).
pub(crate) fn device_favorites() -> Favorites {
    path("favorites").map_or_else(Favorites::default, |p| {
        Favorites::parse(&read(&p, favorites::MAX_LIST_FILE))
    })
}

/// the list, written (the command line's `emotes import`).
pub(crate) fn keep_device_favorites(f: &Favorites) {
    let Some(p) = path("favorites") else { return };
    let text = f.render();
    let wrote = if text.is_empty() {
        std::fs::remove_file(&p).or_else(|e| if p.exists() { Err(e) } else { Ok(()) })
    } else {
        crate::usagestore::write_atomic(&p, &text)
    };
    if let Err(e) = wrote {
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

/// one change to the account's pins (or a use that moved its copy), filed by the one worker in the order it was made.
/// the list as it stood with the change already made on it, and the change to make again once the account's own
/// list has been taken in.
type Job = (
    crate::hsauth::Client,
    Favorites,
    Option<(Emote, bool)>,
    Sender<crate::mutesync::Msg>,
    u64,
);

fn queue() -> &'static Sender<Job> {
    static Q: OnceLock<Sender<Job>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            while let Ok((client, favs, op, out, now)) = rx.recv() {
                // one change that blows up must not stop the ones behind it
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    file(&client, favs, op, &out, now)
                }));
            }
        });
        tx
    })
}

/// file one change on the account and tell the app what this machine's list is now, or why it did not go.
fn file(
    client: &crate::hsauth::Client,
    favs: Favorites,
    op: Option<(Emote, bool)>,
    out: &Sender<crate::mutesync::Msg>,
    now: u64,
) {
    use crate::mutesync::Msg;
    match client.settle_favorites(favs, op.as_ref().map(|(e, a)| (e, *a)), now) {
        Ok(settled) => {
            let _ = out.send(Msg::Favs(settled.favs));
        }
        Err(why) => {
            if crate::hsauth::is_logged_out(&why) {
                client.forget();
                let _ = out.send(Msg::LoggedOut);
            }
            let _ = out.send(Msg::PinFailed(op, why));
        }
    }
}

/// the login that files pins: a live run with a heatsync login.
fn account_of(app: &App) -> Option<crate::hsauth::Client> {
    matches!(app.feed, Feed::Live { .. })
        .then(|| app.hs.clone())
        .flatten()
}

/// write this machine's list down.
fn persist(app: &App) {
    keep(app, "favorites", &app.shelf.favs.render());
}

/// file the list's change on the account, when the account's copy of it is not what the account holds.
fn file_on_account(app: &mut App, op: Option<(Emote, bool)>) {
    let Some(c) = account_of(app) else { return };
    if !app.shelf.favs.owes() {
        return;
    }
    app.shelf.pending += 1;
    let job = (c, app.shelf.favs.clone(), op, app.sync.0.clone(), now_ms());
    let _ = queue().send(job);
}

/// pin `e`, or take it off. it shows at once and is written on this machine; with a heatsync login the account is
/// told behind the screen (its 32 most recently used are its copy), and a pin it would not take stays pinned here.
pub(crate) fn toggle(app: &mut App, e: &Emote) -> Pinned {
    let t = app.shelf.favs.toggle(e, now_ms(), signed(app));
    persist(app);
    let added = t == Toggled::Added;
    file_on_account(app, Some((e.clone(), added)));
    if added {
        Pinned::Added
    } else {
        Pinned::Removed
    }
}

/// a picture of yours got a new word (renamed here, or on the account by any app): its favorite follows, and the
/// account is told when its copy changed.
pub(crate) fn renamed(app: &mut App, key: &str, old: &str, new: &str) {
    if app.shelf.favs.rename(key, old, new) {
        persist(app);
        file_on_account(app, None);
    }
}

/// the account's list was read (at start, after a reconnect, and when its settings change): taken in, unless a change of ours is on its
/// way to it (the answer to an older ask must not undo it).
pub(crate) fn pulled(app: &mut App, list: Vec<favorites::Fav>) {
    if app.shelf.pending > 0 {
        return;
    }
    let first = app.shelf.favs.never_met();
    if app.shelf.favs.pulled(list, now_ms()) {
        persist(app);
    }
    // a list this machine held before it met the account's is a union, never an overwrite: the account's records
    // first, then what only this machine holds, and the copy goes up
    if first && !std::mem::replace(&mut app.shelf.offered, true) {
        file_on_account(app, None);
    }
}

/// the account answered and has never set a list (a missing key is not an empty list): nothing here is removed by it, and
/// a list held here goes up, once a run.
pub(crate) fn unset(app: &mut App) {
    if app.shelf.pending > 0 || app.shelf.favs.is_empty() {
        return;
    }
    if !std::mem::replace(&mut app.shelf.offered, true) {
        file_on_account(app, None);
    }
}

/// the account took a change: this machine's list as it settled, once nothing newer is on its way.
pub(crate) fn settled(app: &mut App, favs: Favorites) {
    app.shelf.pending = app.shelf.pending.saturating_sub(1);
    if app.shelf.pending == 0 {
        app.shelf.favs = favs;
        persist(app);
    }
}

/// the account would not take a change to its pins: the pin stays pinned on this machine (and an unpin that did not
/// go comes back with the account's list at the next read). said once a run.
pub(crate) fn failed(app: &mut App, op: Option<(Emote, bool)>, why: &str) {
    app.shelf.pending = app.shelf.pending.saturating_sub(1);
    // a refused save takes nothing back: the list stays here and is offered again at the next read of the account
    app.shelf.offered = false;
    let Some((e, added)) = op else { return };
    if std::mem::replace(&mut app.shelf.said_failed, true) {
        return;
    }
    let key = if added {
        "emotes.pin_kept"
    } else {
        "emotes.unpin_failed"
    };
    app.status = Some(heatsync_core::i18n::trf(
        key,
        &[("name", &e.name), ("why", why)],
    ));
}

/// a send went out with these pictures: they lead the recents, and a favorite among them is used now, so it is the
/// last to go. after the send, never on a keystroke.
pub(crate) fn sent(app: &mut App, keys: &[String]) {
    app.shelf.recents.note(keys);
    let text = app.shelf.recents.render();
    keep(app, "recent", &text);
    if app.shelf.favs.note_used(keys, now_ms()) {
        persist(app);
        file_on_account(app, None);
    }
}
