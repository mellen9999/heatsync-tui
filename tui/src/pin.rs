//! pin a line for the whole room as a moderator (`P` on the line under the `v` cursor) and take the
//! pin down again (`/unpin`). the server holds the rules: it resolves the line from its own archive by
//! the platform's id, lets only the room's broadcaster or a twitch moderator through, shows the pin to
//! every heatsync viewer, and on twitch mirrors it to twitch's own pin. a terminal only names the room
//! and the line, and says what the server answered.

use crate::app::App;
use crate::input::row_room;
use crate::social::Msg;
use crate::talk;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

/// the room a pin is for: twitch and kick have pins, youtube does not.
fn pinnable(p: Platform) -> bool {
    p != Platform::Youtube
}

/// `P` in the message cursor: pin the line under it in the room it was said in.
pub(crate) fn line(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let Some(m) = crate::input::cursor_line(app).filter(|m| m.note.is_none() && !m.user.is_empty())
    else {
        app.status = Some(tr("pin.how").into());
        return;
    };
    let Some((platform, room)) = row_room(ch, m).filter(|(p, _)| pinnable(*p)) else {
        app.status = Some(tr("pin.platform").into());
        return;
    };
    let Some(id) = m.id.clone().filter(|i| !i.is_empty()) else {
        app.status = Some(tr("pin.no_id").into());
        return;
    };
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    app.status = Some(tr("input.status_working").into());
    talk::spawn(app, c, move |c| match c.set_pin(platform, &room, &id) {
        Ok(()) => Msg::Say(trf("pin.done", &[("room", &room)])),
        Err(e) => Msg::Say(e),
    });
}

/// `/pin`: how to pin (a line is pinned by pointing at it, never by guessing which one).
pub(crate) fn how(app: &mut App) {
    app.status = Some(tr("pin.how").into());
}

/// `/unpin`: take the pin down in the room this tab sends to.
pub(crate) fn clear(app: &mut App) {
    let (platform, room) = match crate::input::mod_room(app, None) {
        Ok(r) => r,
        Err(why) => {
            app.status = Some(why);
            return;
        }
    };
    if !pinnable(platform) {
        app.status = Some(tr("pin.platform").into());
        return;
    }
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    app.status = Some(tr("input.status_working").into());
    talk::spawn(app, c, move |c| match c.clear_pin(platform, &room) {
        Ok(()) => Msg::Say(trf("pin.cleared", &[("room", &room)])),
        Err(e) => Msg::Say(e),
    });
}
