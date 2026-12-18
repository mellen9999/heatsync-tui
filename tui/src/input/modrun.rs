//! mod commands: a typed command becomes a mod action in the room it names.

use super::send::legs_here;
use crate::app::{App, Feed};
use crate::{hsauth, modcmd};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Message, Platform};

/// the timeout lengths kick takes, in seconds: a minute to seven days.
const KICK_TIMEOUT: (u32, u32) = (60, 7 * 24 * 3600);

/// a mod command typed in the composer → a real mod action through heatsync.
pub(super) fn run_mod(app: &mut App, parsed: modcmd::Parsed) {
    run_mod_from(app, parsed, true)
}

/// `from_composer`: the action was typed in the composer, so a start clears it. it acts in the channel the line
/// would be sent to; one run from a row (`run_mod_in`) acts in the channel the row was said in.
pub(super) fn run_mod_from(app: &mut App, parsed: modcmd::Parsed, from_composer: bool) {
    run_mod_in(app, parsed, from_composer, None)
}

/// where a mod action acts. `row` = the room a row was said in (a mod action on that line acts there, never in
/// the tab's lead channel). none = typed in the box: the one channel the line would go to, and with several on
/// there is no one to pick, so it asks for one.
pub(crate) fn mod_room(
    app: &App,
    row: Option<&(Platform, String)>,
) -> Result<(Platform, String), String> {
    if let Some(r) = row {
        return Ok(r.clone());
    }
    let Some(ch) = app.channels.get(app.focus) else {
        return Err(String::new());
    };
    if !ch.merged() {
        return Ok((ch.platform, ch.name.clone()));
    }
    match legs_here(app, ch, None)[..] {
        [(p, n)] => Ok((p, n.to_string())),
        _ => Err(tr("input.status_mod_many").to_string()),
    }
}

/// the room a row was said in: its own, or (a line that names none, history) its platform's first channel here.
pub(crate) fn row_room(ch: &heatsync_core::Channel, m: &Message) -> Option<(Platform, String)> {
    let room = match m.extra.channel.as_str() {
        "" => crate::slots::slot_of(ch, m.platform)?,
        r => r.to_string(),
    };
    Some((m.platform, room))
}

pub(super) fn run_mod_in(
    app: &mut App,
    parsed: modcmd::Parsed,
    from_composer: bool,
    row: Option<(Platform, String)>,
) {
    let (action, target) = match parsed {
        modcmd::Parsed::Usage(u) => {
            app.status = Some(u.into()); // keep the draft so it can be fixed
            return;
        }
        modcmd::Parsed::Run(a, t) => (a, t),
    };
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("input.status_demo_mod").into());
        return;
    }
    let (platform, name) = match mod_room(app, row.as_ref()) {
        Ok(r) => r,
        Err(why) => {
            app.status = Some(why);
            return;
        }
    };
    match platform {
        Platform::Twitch => {}
        // kick takes ban, unban, timeout and delete: its timeouts run 1 minute to 7 days
        Platform::Kick => {
            if matches!(action, hsauth::ModAction::Timeout(s, _) if !(KICK_TIMEOUT.0..=KICK_TIMEOUT.1).contains(&s))
            {
                app.status = Some(tr("input.status_mod_kick_secs").into());
                return;
            }
        }
        Platform::Youtube => {
            app.status = Some(tr("input.status_mod_twitch_only").into());
            return;
        }
    }
    let Some(client) = app.hs.clone() else {
        // a kick login made in the terminal holds no mod permission: kick's mod tools run on the heatsync login
        let key = match platform {
            Platform::Kick => "input.status_mod_kick_login",
            _ => "input.status_mod_login",
        };
        app.status = Some(tr(key).into());
        return;
    };
    if from_composer {
        app.line.accept();
    }
    app.status = Some(trf(
        "input.status_working_in",
        &[("chan", &name), ("platform", platform.id())],
    ));
    let chan = name.clone();
    hsauth::spawn_note(
        &client.clone(),
        app.hs_tx.clone(),
        platform,
        name,
        move || client.mod_action(platform, &chan, &target, &action),
    );
}

/// the newest message id this user has in the focused tab (for `/delete <user>`), in the room the action acts
/// in when the tab names one.
pub(super) fn last_id_of(
    app: &App,
    user: &str,
    room: Option<&(Platform, String)>,
) -> Option<String> {
    app.channels
        .get(app.focus)?
        .messages
        .iter()
        .rev()
        .filter(|m| {
            room.is_none_or(|(p, r)| {
                m.platform == *p
                    && (m.extra.channel.is_empty() || m.extra.channel.eq_ignore_ascii_case(r))
            })
        })
        .find(|m| m.user.eq_ignore_ascii_case(user) && m.id.is_some())
        .and_then(|m| m.id.clone())
}
