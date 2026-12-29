//! what a key does to the person behind a line: mute, block, whisper, dm, mention, and for a mod timeout
//! and ban. the `v` cursor and the user card share it, so the same letter does the same thing in both,
//! and each key runs the code the slash command runs (`/mute`, `/block`, `/w`, `/dm`, `/timeout`, `/ban`).

use super::modrun::{mod_room, row_room, run_mod_in};
use super::{cursor_line, Flow};
use crate::app::{App, InputMode};
use crate::{hsauth, modcmd};
use crossterm::event::KeyCode;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::{Len, People};
use heatsync_core::Platform;

/// a ten minute timeout, the length `/timeout <user>` takes with none typed.
const TIMEOUT_SECS: u32 = 600;

/// the person a key acts on: who, on which platform, and the room their line was said in (none = the
/// tab's own, as a typed command takes it).
pub(crate) struct Who {
    pub(crate) platform: Platform,
    pub(crate) user: String,
    pub(crate) room: Option<(Platform, String)>,
}

/// whoever said the line under the cursor.
pub(crate) fn of_cursor(app: &App) -> Option<Who> {
    let ch = app.channels.get(app.focus)?;
    let m = cursor_line(app).filter(|m| !m.user.is_empty() && m.user != "you")?;
    Some(Who {
        platform: m.platform,
        user: m.user.clone(),
        room: row_room(ch, m),
    })
}

/// a key that is one of these. true = it was ours and has been taken. any other key first drops a ban
/// that was waiting for its second press.
pub(crate) fn key(app: &mut App, code: KeyCode, who: &Who) -> bool {
    if code != KeyCode::Char('X') {
        withdraw(app);
    }
    match code {
        KeyCode::Char('m') => mute(app, who),
        KeyCode::Char('B') => block(app, who),
        KeyCode::Char('w') => whisper(app, who),
        KeyCode::Char('W') => dm(app, who),
        KeyCode::Char('@') => mention(app, who),
        KeyCode::Char('T') => timeout(app, who),
        KeyCode::Char('X') => ban(app, who),
        _ => return false,
    }
    true
}

/// a digit while a ban waits on its answer: the ban goes out with that reason. true = the key was taken.
pub(crate) fn reason_key(app: &mut App, code: KeyCode) -> bool {
    let KeyCode::Char(c @ '1'..='9') = code else {
        return false;
    };
    let i = c as usize - '1' as usize;
    let Some(reason) = app.ban_reasons.get(i).cloned() else {
        return false;
    };
    let Some((room, login)) = app.ban_ask.take() else {
        return false;
    };
    run_mod_in(
        app,
        modcmd::Parsed::Run(hsauth::ModAction::Ban(Some(reason)), login),
        false,
        Some(room),
    );
    true
}

/// a ban was asked for and the next key is not its answer: it is off, and the line says so.
pub(crate) fn withdraw(app: &mut App) {
    if app.ban_ask.take().is_some() {
        app.status = Some(tr("input.ban_not").into());
    }
}

fn mute(app: &mut App, who: &Who) {
    crate::people::run_on(
        app,
        People::Mute(who.user.clone(), Len::Default),
        Some(who.platform),
    );
}

/// like `/block`: a second press takes it back.
fn block(app: &mut App, who: &Who) {
    crate::people::run_on(
        app,
        People::Block(who.user.clone(), who.user.clone()),
        Some(who.platform),
    );
}

/// the box opens with `/w <them> ` in it, ready for the words. whispers are twitch's.
fn whisper(app: &mut App, who: &Who) {
    if who.platform != Platform::Twitch {
        app.status = Some(tr("input.status_whisper_twitch").into());
        return;
    }
    prefill(app, &format!("/w {} ", who.user));
}

/// the box opens with `/dm <them> ` in it: a heatsync dm, to a twitch or kick chatter who has an
/// account (the send looks them up by the name on the line's own platform). no login, nothing to send
/// with; a youtube name has no lookup yet.
fn dm(app: &mut App, who: &Who) {
    if crate::talk::client(app).is_none() {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    match who.platform {
        Platform::Youtube => {
            app.status = Some(tr("input.status_dm_youtube").into());
            return;
        }
        Platform::Kick => app.special.dm_kick = Some(who.user.to_lowercase()),
        Platform::Twitch => {}
    }
    prefill(app, &format!("/dm {} ", who.user));
}

/// `@them ` goes on the end of whatever is in the box, and the box opens to go on typing: a reply
/// or a draft in progress stays.
fn mention(app: &mut App, who: &Who) {
    let cur = app.line.text();
    let gap = if cur.is_empty() || cur.ends_with(' ') {
        ""
    } else {
        " "
    };
    let n = cur.chars().count();
    app.line
        .replace_range(n, n, &format!("{gap}@{} ", who.user));
    app.card = None;
    app.mode = InputMode::Insert;
    app.line.focus();
    app.status = None;
}

/// the box, in insert mode, holding `text`: what a reply to a whisper does too.
pub(crate) fn prefill(app: &mut App, text: &str) {
    app.card = None;
    app.reply = None;
    app.mode = InputMode::Insert;
    app.line.reset();
    app.line.replace_range(0, 0, text);
    app.line.focus();
    app.status = None;
}

/// where a mod key acts and on whom: the line's own room, the login twitch knows them by.
fn target(app: &mut App, who: &Who) -> Option<((Platform, String), String)> {
    let room = match mod_room(app, who.room.as_ref()) {
        Ok(r) => r,
        Err(why) => {
            app.status = Some(why);
            return None;
        }
    };
    // youtube knows nobody by login: its actions find the person's line by the name it shows
    if who.platform == Platform::Youtube {
        return Some((room, who.user.clone()));
    }
    match modcmd::login(&who.user) {
        Some(login) => Some((room, login)),
        None => {
            app.status = Some(tr("input.status_cant_person").into());
            None
        }
    }
}

fn timeout(app: &mut App, who: &Who) {
    if let Some((room, login)) = target(app, who) {
        let run = modcmd::Parsed::Run(hsauth::ModAction::Timeout(TIMEOUT_SECS, None), login);
        run_mod_in(app, run, false, Some(room));
    }
}

/// the first press asks (unless `confirm_ban=off` and no ban reasons are set), the second, on the same
/// person in the same room, bans; with reasons set the question lists them and a digit picks one.
fn ban(app: &mut App, who: &Who) {
    let Some((room, login)) = target(app, who) else {
        return;
    };
    let ask = (room.clone(), login.clone());
    let reasons = !app.ban_reasons.is_empty();
    if (app.confirm_ban || reasons) && app.ban_ask.as_ref() != Some(&ask) {
        let words = if reasons {
            let list = crate::banreason::list(app);
            trf(
                "input.ban_ask_reasons",
                &[("name", &login), ("reasons", &list)],
            )
        } else {
            trf("input.ban_ask", &[("name", &login)])
        };
        app.ask(words, |a| a.ban_ask.is_some());
        app.ban_ask = Some(ask);
        return;
    }
    app.ban_ask = None;
    run_mod_in(
        app,
        modcmd::Parsed::Run(hsauth::ModAction::Ban(None), login),
        false,
        Some(room),
    );
}

/// the cursor's own keys for this: `Continue` whether or not one was ours.
pub(super) fn cursor(app: &mut App, code: KeyCode) -> Flow {
    if let Some(who) = of_cursor(app) {
        key(app, code, &who);
    }
    Flow::Continue
}
