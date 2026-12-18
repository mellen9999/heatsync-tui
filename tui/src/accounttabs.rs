//! tabs that follow the heatsync account. the account keeps one tab list (the site, the extension and the
//! desktop app write it); the relay tells a terminal login's socket that list as `multichat:config` right after
//! it signs in and whenever another app saves. with `account_tabs=on` those tabs open here, and `/mytabs` reads
//! the list now. opening is only ever additive: a tab you have open stays, a tab you closed here is not
//! closed on the account. the terminal never writes the list back: the relay refuses `multichat:sync` to a
//! terminal login.

use crate::app::App;
use crate::net::Outbound;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

#[derive(Default)]
pub(crate) struct State {
    /// `account_tabs`: a list that arrives opens its tabs here.
    pub(crate) on: bool,
    /// the newest revision opened, so a socket that comes back with the same list does not open again a tab
    /// that was closed here since.
    rev: Option<f64>,
    /// `/mytabs` is waiting for its answer: the next list opens whatever the setting says.
    asked: bool,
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

/// the account's saved list reached the socket.
pub(crate) fn arrived(app: &mut App, tabs: Vec<Vec<(Platform, String)>>, rev: Option<f64>) {
    let st = &mut app.special.tabs;
    let asked = std::mem::take(&mut st.asked);
    if !asked {
        let seen = matches!((rev, st.rev), (Some(r), Some(s)) if r <= s);
        if !st.on || seen {
            return;
        }
    }
    if rev.is_some() {
        st.rev = rev;
    }
    let (before, focus) = (app.channels.len(), app.focus);
    for tab in &tabs {
        crate::input::open_channel(app, &spec(tab));
    }
    // the tabs open behind the one being read
    app.focus = focus.min(app.channels.len().saturating_sub(1));
    crate::save_state(app);
    let opened = app.channels.len() - before;
    if opened > 0 {
        app.status = Some(trf("tabsync.opened", &[("n", &opened.to_string())]));
    } else if asked {
        app.status = Some(tr("tabsync.same").into());
    }
}

/// the account has saved no tabs.
pub(crate) fn none(app: &mut App) {
    if std::mem::take(&mut app.special.tabs.asked) {
        app.status = Some(tr("tabsync.none").into());
    }
}

/// one saved tab as the box's `/open` writes it: its channels joined with `+`.
fn spec(tab: &[(Platform, String)]) -> String {
    tab.iter()
        .map(|(p, n)| match p {
            Platform::Twitch => n.clone(),
            Platform::Kick => format!("kick:{n}"),
            Platform::Youtube => format!("yt:{n}"),
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests;
