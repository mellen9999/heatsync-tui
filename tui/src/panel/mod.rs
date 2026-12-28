//! the moderator panel from the box: `/slow`, `/followers`, `/modes` and the rest of the commands the
//! account's mod routes run for the focused twitch room. the parse is `heatsync_core::modpanel`; this
//! is the wiring: which room, who is logged in, what is said when it lands. every call runs off the
//! screen's thread and its words come back as a note, as a ban's do.

mod account;
pub(crate) use account::card_clip;
mod listnet;
mod net;
pub(crate) mod screen;
pub(crate) mod state;
mod words;

#[cfg(test)]
mod tests;

use crate::app::{App, Feed, InputMode};
use crate::hsauth;
use heatsync_core::i18n::tr;
use heatsync_core::modpanel::Cmd;
use heatsync_core::Platform;
use std::time::{Duration, Instant};

/// how long a payout's question stays open.
const RESOLVE_WINDOW: Duration = Duration::from_secs(60);

/// run one typed panel command (or say how it is typed). acts in the room a ban would act in.
pub(crate) fn run(app: &mut App, parsed: Result<Cmd, String>) {
    let cmd = match parsed {
        Ok(c) => c,
        Err(usage) => {
            app.status = Some(usage); // the draft stays so it can be fixed
            return;
        }
    };
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("input.status_demo_mod").into());
        return;
    }
    // your own colour and a clip are the account's, not a mod room's: no mod tick needed, any tab
    if matches!(cmd, Cmd::Color(_) | Cmd::Clip) {
        account::run(app, cmd);
        return;
    }
    let (platform, name) = match crate::input::mod_room(app, None) {
        Ok(r) => r,
        Err(why) => {
            app.status = Some(why);
            return;
        }
    };
    if platform != Platform::Twitch {
        app.status = Some(tr("panel.twitch_only").into());
        return;
    }
    // no heatsync account: this machine's own twitch login does it; a missing permission is said, never asked for
    let device = || {
        let src = app.twitch_src.clone()?;
        Some(crate::devtools::client(src))
    };
    let Some(client) = app.hs.clone().or_else(device) else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    // heatsync has no raid route yet: only a login made on this machine can
    if matches!(cmd, Cmd::Raid(_)) && app.hs.is_some() {
        app.status = Some(tr("panel.raid_device").into());
        return;
    }
    // a payout cannot be taken back: the first send names the outcome and the room and waits, the
    // same line sent again within the minute pays out
    if let Cmd::Resolve(n) = cmd {
        let said = app.panel.resolve_ask.take();
        let asked = said.is_some_and(|(room, was, at)| {
            room == name && was == n && at.elapsed() < RESOLVE_WINDOW
        });
        if !asked {
            app.panel.resolve_ask = Some((name.clone(), n, Instant::now()));
            app.status = Some(tr("input.status_working").into());
            let chan = name.clone();
            hsauth::spawn_note(
                &client.clone(),
                app.hs_tx.clone(),
                platform,
                name,
                move || client.panel_resolve_ask(&chan, n),
            );
            return; // the line stays in the box: enter again says yes
        }
    } else {
        app.panel.resolve_ask = None;
    }
    app.line.accept();
    if let Cmd::Screen(kind) = cmd {
        app.status = None;
        app.panel.start(kind, name, client);
        app.mode = InputMode::Panel;
        return;
    }
    app.status = Some(tr("input.status_working").into());
    let chan = name.clone();
    hsauth::spawn_note(
        &client.clone(),
        app.hs_tx.clone(),
        platform,
        name,
        move || client.panel_cmd(&chan, &cmd),
    );
}

/// a key on the open list.
pub(crate) fn key(app: &mut App, k: crossterm::event::KeyEvent) {
    use screen::Act;
    let half = (app.view_h.get() as usize / 2).max(1);
    let Some(s) = &mut app.panel.open else {
        app.mode = InputMode::Normal;
        return;
    };
    match s.key(k, half) {
        Act::None => {}
        Act::Close => {
            app.panel.close();
            app.mode = InputMode::Normal;
        }
        Act::Refresh => app.panel.refresh(),
        Act::Fill(cmd) => fill(app, &cmd),
        Act::Open(kind) => {
            if let Some((chan, client)) = app.panel.open.as_ref().zip(app.panel.who()) {
                let chan = chan.chan.clone();
                app.panel.close();
                app.panel.start(kind, chan, client);
            }
        }
        Act::Run(op) => app.panel.run(op),
    }
}

/// leave the list with `cmd` in the box. nothing runs from here: the person sends it, in the tab
/// they are looking at, as any typed line.
fn fill(app: &mut App, cmd: &str) {
    app.panel.close();
    app.mode = InputMode::Insert;
    app.line.reset();
    app.line.replace_range(0, 0, &format!("{cmd} "));
    app.line.focus();
    app.status = None;
}

/// land what the threads found: the open list's answers, and a clip that was made. true when
/// something on screen changed.
pub(crate) fn drain(app: &mut App) -> bool {
    let list = app.panel.drain();
    list | account::drain(app)
}
