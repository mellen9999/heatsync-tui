//! tabs that follow the heatsync account. the account keeps one tab list (the site, the extension and the
//! desktop app write it); the relay tells a terminal login's socket that list as `multichat:config` right after
//! it signs in and whenever another app saves. with `account_tabs=on` those tabs open here, and `/mytabs` reads
//! the list now. what arrives only ever adds: a tab you have open stays, and a tab closed on another device
//! does not close here. what you do goes back, the way the site and the desktop app do it: a tab you open or
//! close here is written to the account's list (`PUT /api/cli/multichat`) the moment it changes, as one new entry
//! or one entry less, with every other entry sent back as it came. nothing is written before the account has
//! said what it holds, and a write made on a list that changed since is refused by the server and tried again on
//! the list it holds now.
//!
//! a chat taken out of a tab on purpose is the entry's `legsOff` (`tabwrite`): it goes up with the edit that took
//! it out, comes back down on every device, and `linkedlegs` never fills it in again. an entry written always
//! carries the key; one that arrives without it keeps what we held.

use crate::app::App;
use crate::net::Outbound;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::tabwrite::{self as tw, Put, Raw, Tab};
use heatsync_core::Platform;
use std::time::{Duration, Instant};

/// how many writes in a row may be refused or fail before this run stops trying (the next list that arrives starts over).
const GIVE_UP: u8 = 3;
/// how long a failed write waits before it is tried again.
const HOLD: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct State {
    /// `account_tabs`: a list that arrives opens its tabs here.
    pub(crate) on: bool,
    /// the newest revision opened, so a socket that comes back with the same list does not open again a tab
    /// that was closed here since.
    rev: Option<f64>,
    /// `/mytabs` is waiting for its answer: the next list opens whatever the setting says.
    asked: bool,
    /// the list the account holds, as it came: every entry, ours to send back as they are.
    list: Vec<Raw>,
    /// the account has said what it holds (a list, or that it holds none) since the setting was on.
    answered: bool,
    /// the tabs open here that the account's list already accounts for: a tab open now that is not here was
    /// opened by you and goes up, one here that is not open now was closed by you and comes off.
    snap: Vec<Tab>,
    /// a write is out.
    saving: bool,
    /// writes refused or failed in a row.
    fails: u8,
    /// no write before this (a failed one waits).
    hold: Option<Instant>,
    /// the list was asked for, for the writing side's sake (once a run).
    pulled: bool,
}

/// the tabs open here, in order.
fn local(app: &App) -> Vec<Tab> {
    app.channels
        .iter()
        .filter(|c| c.kind == heatsync_core::TabKind::Channel)
        .map(|c| c.subs().map(|(p, n)| (p, n.to_string())).collect())
        .collect()
}

fn has(tabs: &[Tab], t: &Tab) -> bool {
    tabs.iter().any(|x| tw::same(x, t))
}

/// `/mytabs`: ask the account for its tab list now.
pub(crate) fn pull(app: &mut App) {
    let Some(out) = app.out.as_ref().filter(|_| app.special.ws_cli) else {
        app.status = Some(tr("tabsync.login").into());
        return;
    };
    if out.send(Outbound::TabPull).is_ok() {
        app.special.tabs.asked = true;
    }
}

/// open the tabs of `tabs` that are not open here, behind the one being read. how many opened.
fn open_missing(app: &mut App, tabs: &[Tab]) -> usize {
    let (before, focus) = (app.channels.len(), app.focus);
    for tab in tabs {
        crate::input::open_channel(app, &spec(tab));
    }
    app.focus = focus.min(app.channels.len().saturating_sub(1));
    crate::save_state(app);
    app.channels.len() - before
}

/// the account's saved list reached the socket.
pub(crate) fn arrived(app: &mut App, tabs: Vec<Tab>, raw: Vec<Raw>, rev: Option<f64>) {
    let st = &mut app.special.tabs;
    let asked = std::mem::take(&mut st.asked);
    if !asked {
        let seen = matches!((rev, st.rev), (Some(r), Some(s)) if r <= s);
        // a list already read still tells a run that has not been answered yet what the account holds
        if !st.on || (seen && st.answered) {
            return;
        }
    }
    if rev.is_some() {
        st.rev = rev;
    }
    let had = local(app);
    let opened = open_missing(app, &tabs);
    if app.special.tabs.on {
        let now = local(app);
        let st = &mut app.special.tabs;
        st.list = tw::carry_off(raw, &st.list);
        let held = st.list.clone();
        crate::linkedlegs::learn(app, &held);
        let st = &mut app.special.tabs;
        if st.answered {
            // what this list opened is the account's already: it is not a tab of yours to write back
            let fresh: Vec<Tab> = now
                .iter()
                .filter(|t| !has(&had, t) && !has(&st.snap, t))
                .cloned()
                .collect();
            st.snap.extend(fresh);
        } else {
            // the first answer: the tabs you had are yours alone until you change them
            st.snap = now;
            st.answered = true;
        }
        st.hold = None;
        if !st.saving {
            st.fails = 0;
        }
    }
    if opened > 0 {
        app.status = Some(trf("tabsync.opened", &[("n", &opened.to_string())]));
    } else if asked {
        app.status = Some(tr("tabsync.same").into());
    }
}

/// the account has saved no tabs.
pub(crate) fn none(app: &mut App) {
    let on = app.special.tabs.on;
    if on {
        let now = local(app);
        let st = &mut app.special.tabs;
        st.list.clear();
        if !st.answered {
            st.snap = now;
            st.answered = true;
        }
    }
    if std::mem::take(&mut app.special.tabs.asked) {
        app.status = Some(tr("tabsync.none").into());
    }
}

/// every tick: a tab opened or closed here since the account's list was read (or last written) goes to the account.
/// nothing before the account has said what it holds, none while a write is out, none for a tab the list already
/// has (or never had).
pub(crate) fn sync(app: &mut App) {
    let st = &app.special.tabs;
    if !st.on || st.saving {
        return;
    }
    if !st.answered {
        // the account answers by itself when it holds a list; one that holds none has to be asked
        ask_once(app);
        return;
    }
    if st.hold.is_some_and(|t| Instant::now() < t) {
        return;
    }
    let cur = local(app);
    let st = &app.special.tabs;
    let closed: Vec<&Tab> = st.snap.iter().filter(|t| !has(&cur, t)).collect();
    let opened: Vec<&Tab> = cur.iter().filter(|t| !has(&st.snap, t)).collect();
    if closed.is_empty() && opened.is_empty() {
        return;
    }
    // a tab opened that shares a channel with one closed is an edit of it: it takes what the old entry held
    let offs: Vec<Vec<String>> = opened
        .iter()
        .map(|t| {
            let from = closed
                .iter()
                .find(|c| tw::shares(c, t))
                .map(|c| c.as_slice());
            tw::off_after(&st.list, from, t)
        })
        .collect();
    let mut next = st.list.clone();
    for t in closed {
        next = tw::without(&next, t);
    }
    let now = crate::clock::now_ms();
    for (t, off) in opened.into_iter().zip(offs) {
        next = tw::with(&next, t, now, off);
    }
    if next == st.list {
        app.special.tabs.snap = cur;
        return;
    }
    // every entry goes up with the key, `[]` when none: a save without it reads as "did not look"
    next.iter_mut().for_each(tw::normalize);
    let Some(c) = crate::talk::client(app) else {
        return;
    };
    let rev = st.rev;
    app.special.tabs.saving = true;
    crate::talk::spawn(app, c, move |c| {
        crate::social::Msg::TabsPut(c.put_tabs(&next, rev), cur)
    });
}

/// ask the relay for the account's list once a run, so an account that holds none still says so.
fn ask_once(app: &mut App) {
    if app.special.tabs.pulled || !app.special.ws_cli {
        return;
    }
    if let Some(out) = app.out.as_ref() {
        if out.send(Outbound::TabPull).is_ok() {
            app.special.tabs.pulled = true;
        }
    }
}

/// a write was answered.
pub(crate) fn put_done(app: &mut App, put: Result<Put, String>, cur: Vec<Tab>) {
    let st = &mut app.special.tabs;
    st.saving = false;
    match put {
        Ok(Put::Saved(list, rev)) => {
            // the revision of our own write: the server's echo of it to every device is then not news
            if rev.is_some() {
                st.rev = rev;
            }
            st.list = tw::carry_off(list, &st.list);
            st.snap = cur;
            st.fails = 0;
            st.hold = None;
            let held = st.list.clone();
            crate::linkedlegs::learn(app, &held);
        }
        Ok(Put::Conflict(list, rev)) => {
            // another app saved first: its list is the account's now, its tabs open here too, and the
            // change is made on it again; a second refusal in a row is not tried again
            if rev.is_some() {
                st.rev = rev;
            }
            let theirs = tw::tabs(&list);
            st.list = tw::carry_off(list, &st.list);
            let held = st.list.clone();
            crate::linkedlegs::learn(app, &held);
            let st = &mut app.special.tabs;
            st.fails += 1;
            let gave_up = st.fails >= 2;
            let had = local(app);
            open_missing(app, &theirs);
            let now = local(app);
            let st = &mut app.special.tabs;
            let fresh: Vec<Tab> = now
                .iter()
                .filter(|t| !has(&had, t) && !has(&st.snap, t))
                .cloned()
                .collect();
            st.snap.extend(fresh);
            if gave_up {
                st.fails = 0;
                let mine: Vec<Tab> = cur.iter().filter(|t| !has(&st.snap, t)).cloned().collect();
                st.snap.extend(mine);
                app.status = Some(tr("tabsync.conflict").into());
            }
        }
        Err(e) => {
            st.fails += 1;
            if st.fails >= GIVE_UP {
                st.fails = 0;
                st.snap = cur;
            } else {
                st.hold = Some(Instant::now() + HOLD);
            }
            app.status = Some(e);
        }
    }
}

/// one saved tab as the box's `/open` writes it: its channels joined with `+`.
fn spec(tab: &[(Platform, String)]) -> String {
    tab.iter()
        .map(|(p, n)| match p {
            Platform::Twitch => n.clone(),
            Platform::Kick => format!("kick:{n}"),
            // the account holds a handle bare: it goes in as a handle, never as a video id
            Platform::Youtube => format!("yt:{}", heatsync_core::ytname::account_name(n)),
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests;
