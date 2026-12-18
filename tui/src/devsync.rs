//! what this terminal tells the account about what it did, so the person's other devices follow:
//! a dm thread read here is read there (the badge clears), a dm being typed shows as typing to the other
//! side, `U` marks every whisper read, and opening a feed post's replies counts one click on it. all of
//! it goes over the heatsync login on its own thread and never makes the screen wait.
//!
//! these are quiet calls, never asked for by name: an older server's 404, a busy server and a dead
//! network say nothing. only a login that has to be made again speaks, once a run, in the words every
//! other refusal uses, and it never signs the person out for it (a dead login still does, as anywhere).

use heatsync_core::devsync as d;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;

use crate::app::App;
use crate::social::{fail, Msg};
use crate::talk;

/// `U` on the whispers tab: every whisper is read, here and on the person's other devices.
pub(crate) fn whispers_read(app: &mut App) {
    if app
        .channels
        .get(app.focus)
        .is_none_or(|c| c.kind != TabKind::Whispers)
    {
        app.status = Some(tr("devsync.only_whispers").into());
        return;
    }
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, |c| {
        Msg::Say(match c.call("POST", d::WHISPERS_READ_PATH, None) {
            Ok((200, v)) => match d::marked(&v) {
                0 => tr("devsync.none").into(),
                n => trf("devsync.marked", &[("n", &n.to_string())]),
            },
            // an older server has no such route: nothing to say about it
            Ok((404, _)) => String::new(),
            Ok((st, v)) => fail(c.base(), st, &v, false),
            Err(e) => e,
        })
    });
}

#[cfg(test)]
mod tests;
