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
        // many lines at once: only the composer types it, and `nuke::run` asks before it acts
        modcmd::Parsed::Nuke(..) => return,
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
        Platform::Youtube => return run_yt(app, action, target, name, from_composer),
    }
    let Some(client) = app.hs.clone() else {
        // no heatsync login: the platform login made here (`login twitch|kick`) does it, straight to the platform
        let Some(src) = crate::devmod::source_for(app, platform) else {
            app.status = Some(trf("devmod.login_first", &[("platform", platform.id())]));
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
        crate::devmod::spawn_note(app.hs_tx.clone(), platform, name, move |say| {
            crate::devmod::act_asking(
                &crate::devmod::Live,
                &src,
                platform,
                &chan,
                &target,
                &action,
                say,
            )
            .0
        });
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

/// a youtube mod action: youtube knows a person by their channel id and a message by who said it, when and
/// what, so the action is taken on a line of theirs in this room — the line itself for a delete (`target` is
/// its id), their newest line for the rest (`target` is their name).
fn run_yt(
    app: &mut App,
    action: hsauth::ModAction,
    target: String,
    room: String,
    from_composer: bool,
) {
    let delete = matches!(action, hsauth::ModAction::Delete);
    // a youtube tab's lines name the live video they came from, the tab its channel: in a tab of one room
    // any youtube line is that room's
    let line = app.channels.get(app.focus).and_then(|ch| {
        let any_room = !ch.merged();
        ch.messages.iter().rev().find(|m| {
            m.platform == Platform::Youtube
                && m.note.is_none()
                && (any_room || m.extra.channel.is_empty() || m.extra.channel == room)
                && if delete {
                    m.id.as_deref() == Some(target.as_str())
                } else {
                    m.user.eq_ignore_ascii_case(&target)
                }
        })
    });
    let found = line.and_then(|m| {
        let author = m.uid.as_deref()?.strip_prefix("yt_")?.to_string();
        // the line's own video is the chat it was said in; a line that names none, the tab's room
        let chat = Some(m.extra.channel.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| room.clone());
        Some((
            author,
            chat,
            m.user.clone(),
            m.extra.said_ms,
            m.text.clone(),
        ))
    });
    let Some((author, room, who, said_ms, text)) = found else {
        app.status = Some(tr("input.status_mod_yt_no_line").into());
        return;
    };
    let Some(client) = app.hs.clone() else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    if from_composer {
        app.line.accept();
    }
    app.status = Some(trf(
        "input.status_working_in",
        &[("chan", &room), ("platform", Platform::Youtube.id())],
    ));
    let chan = room.clone();
    hsauth::spawn_note(
        &client.clone(),
        app.hs_tx.clone(),
        Platform::Youtube,
        room,
        move || client.yt_mod(&chan, &author, &action, (said_ms, &text), &who),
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
