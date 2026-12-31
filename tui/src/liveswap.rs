//! takes a login made in another terminal into the running app (`livelogin.rs` found it). it changes the logins
//! in hand and starts over only what used the old one: twitch's connection (it signs in once, when it dials),
//! the heatsync socket, and what was asked of the account with the old login. open tabs, scrollback, the box and
//! the settings are not touched. it never ends a login: a change that is not a whole new login never gets here.

use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

use heatsync_core::i18n::trf;
use heatsync_core::Platform;

use crate::app::App;
use crate::grant::{self, Held, Source};
use crate::hsauth::{self, Client, Session};
use crate::livelogin::Change;
use crate::net::Outbound;
use crate::{kick, twitch};

/// once per wake, before the frame: what was found since the last wake. nothing found costs one channel read.
pub(crate) fn drain(app: &mut App) {
    let found: Vec<Change> = match &app.logins {
        Some(rx) => rx.try_iter().collect(),
        None => return,
    };
    for c in found {
        match c {
            Change::Twitch(h) => platform(app, Platform::Twitch, h),
            Change::Kick(h) => platform(app, Platform::Kick, h),
            Change::Heatsync(s) => heatsync(app, s),
            Change::Unreadable(file) => crate::config::keep_note(file),
        }
    }
}

/// the same person's token, renewed in another terminal: it is only the newer token to use, nothing to say.
fn renewed_there(old: &Held, new: &Held) -> bool {
    old.user.eq_ignore_ascii_case(&new.user)
        && old.refresh.is_some()
        && new.refresh.is_some()
        && grant::due(&old.expires, crate::clock::now_secs() as i64)
}

/// a twitch or kick login arrived.
fn platform(app: &mut App, p: Platform, h: Held) {
    let have = match p {
        Platform::Kick => app.kick_src.clone(),
        _ => app.twitch_src.clone(),
    };
    let old = match have {
        Some(src) => {
            let old = src.current();
            // this copy's own renewal (it wrote the file), or a login it already has
            if old.access == h.access {
                return;
            }
            let renewed = renewed_there(&old, &h);
            src.take(h.clone(), renewed);
            if renewed {
                return;
            }
            // the hourly look at the login belongs to the login: the old one's look ends, this one starts
            if let (Platform::Twitch, Some(say)) = (p, src.voice()) {
                grant::watch_twitch(src, say);
            }
            Some(old.user)
        }
        None => {
            start(app, p, &h);
            None
        }
    };
    names(app, p, old.as_deref(), &h.user);
    app.found.subs.relogin(app.twitch_src.clone());
    app.status = Some(said(p.id(), &h.user));
}

/// the first login of its platform since the app began: a sender of its own, and the notes it has to say.
fn start(app: &mut App, p: Platform, h: &Held) {
    let (say, notes) = channel();
    let src = Source::standard(p, h.clone());
    src.speak_to(say.clone());
    if p == Platform::Kick {
        app.kick_tx = Some(kick_sender(src.clone(), say));
        app.kick_notes = Some(notes);
        app.kick_src = Some(src);
    } else {
        grant::watch_twitch(src.clone(), say.clone());
        app.twitch_tx = Some(twitch_sender(src.clone(), say));
        app.twitch_notes = Some(notes);
        app.twitch_src = Some(src);
    }
}

// a test never dials: the sender is a channel nobody reads
#[cfg(not(test))]
fn twitch_sender(src: Arc<Source>, say: Sender<twitch::Note>) -> Sender<twitch::Ask> {
    twitch::spawn(src, say)
}

#[cfg(test)]
fn twitch_sender(_: Arc<Source>, _: Sender<twitch::Note>) -> Sender<twitch::Ask> {
    channel().0
}

#[cfg(not(test))]
fn kick_sender(src: Arc<Source>, say: Sender<twitch::Note>) -> Sender<kick::Send> {
    kick::spawn(src, say)
}

#[cfg(test)]
fn kick_sender(_: Arc<Source>, _: Sender<twitch::Note>) -> Sender<kick::Send> {
    channel().0
}

/// my names: the old login's goes, the new one's comes (so your lines and the pings that name you read as yours).
fn names(app: &mut App, p: Platform, old: Option<&str>, new: &str) {
    let own = if p == Platform::Kick {
        &mut app.me_kick
    } else {
        &mut app.me_twitch
    };
    let ours = |n: &String, w: &str| !w.is_empty() && n.eq_ignore_ascii_case(w);
    if let Some(o) = old {
        own.retain(|n| !ours(n, o));
        app.me.retain(|n| !ours(n, o));
    }
    if !new.is_empty() {
        if !own.iter().any(|n| ours(n, new)) {
            own.push(new.to_string());
        }
        if !app.me.iter().any(|n| ours(n, new)) {
            app.me.push(new.to_string());
        }
    }
}

fn said(platform: &str, name: &str) -> String {
    if name.is_empty() {
        trf("newlogin.signed_in_bare", &[("platform", platform)])
    } else {
        trf(
            "newlogin.signed_in",
            &[("platform", platform), ("name", name)],
        )
    }
}

/// the heatsync login: the account's calls and the relay socket sign in with it from here on.
fn heatsync(app: &mut App, s: Session) {
    if app.hs.as_ref().is_some_and(|c| c.holds(&s)) {
        return;
    }
    let client = Client::new(&s, Arc::new(hsauth::UreqTransport));
    // HEATSYNC_TOKEN, when set, is the socket's own and wins, as it does at the start
    if std::env::var_os("HEATSYNC_TOKEN").is_none_or(|t| t.is_empty()) {
        let token = client.socket_token();
        app.special.ws_cli = token.is_some();
        if let Some(out) = &app.out {
            let _ = out.send(Outbound::Token(token));
        }
    }
    app.hs = Some(client);
    app.special.hinted = false;
    app.special.account_at = None;
    app.found.subs.relogin(app.twitch_src.clone());
    // a different account may be signed in now: who it is and what it holds are asked again
    crate::special::account_changed(app);
    app.status = Some(said("heatsync", ""));
}

#[cfg(test)]
#[path = "liveswap_tests.rs"]
mod tests;
