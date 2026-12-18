//! the moderator panel from the box: `/slow`, `/followers`, `/modes` and the rest of the commands the
//! account's mod routes run for the focused twitch room. the parse is `heatsync_core::modpanel`; this
//! is the wiring: which room, who is logged in, what is said when it lands. every call runs off the
//! screen's thread and its words come back as a note, as a ban's do.

mod net;
mod words;

#[cfg(test)]
mod tests;

use crate::app::{App, Feed};
use crate::hsauth;
use heatsync_core::i18n::tr;
use heatsync_core::modpanel::Cmd;
use heatsync_core::Platform;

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
    let Some(client) = app.hs.clone() else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    app.line.accept();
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
