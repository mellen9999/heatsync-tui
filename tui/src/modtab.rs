//! the mod log tab: a row for each ban, timeout, delete and clear the relay reports in the rooms
//! you have open, newest at the bottom. twitch's CLEARCHAT / CLEARMSG and kick's moderation frames
//! (see `heatsync_core::proto`) are the whole source: a name, what happened, how long. kept for the
//! run, per room (`heatsync_core::modlog`).

use heatsync_core::i18n::{tr, trf};
use heatsync_core::modlog::{Act, Log};
use heatsync_core::proto::{Delete, Target};
use heatsync_core::{Message, Note, NoteKind, Platform, TabKind, Tag, TagKind};

use crate::app::App;
use crate::special::{self, row};

/// the tab's line for one action: `× who banned`, tagged with the platform and `[room]`.
pub(crate) fn msg(a: &Act) -> Message {
    let mut m = row(
        a.platform,
        &a.who,
        &None,
        "",
        vec![
            Tag::platform(),
            Tag::new(&format!("[{}]", a.channel), TagKind::Origin),
        ],
        0.0,
        None,
        None,
    );
    m.note = Some(Note {
        kind: NoteKind::Mod,
        what: a.label.clone(),
    });
    m.extra.ts = a.at.max(0) as u64;
    m
}

/// the room and author a removal belongs to: the tab it was reported in, and for one deleted line
/// the author of the line we hold (a delete frame names the line, not the person).
fn who_and_room(app: &App, d: &Delete) -> Option<(String, String)> {
    let held = |c: &heatsync_core::Channel| match &d.target {
        Target::Msg(id) => c
            .messages
            .iter()
            .find(|m| m.platform == d.platform && m.id.as_deref() == Some(id.as_str()))
            .map(|m| m.user.clone()),
        _ => None,
    };
    let who = |c: &heatsync_core::Channel| match &d.target {
        Target::User(u) => u.clone(),
        Target::Msg(_) => held(c).unwrap_or_default(),
        Target::All => String::new(),
    };
    if !d.channel.is_empty() {
        let c = app
            .channels
            .iter()
            .find(|c| c.matches(d.platform, &d.channel))?;
        return Some((who(c), d.channel.to_lowercase()));
    }
    // a frame keyed by the line alone: the room that holds it
    app.channels.iter().find_map(|c| {
        let u = held(c)?;
        let room = c
            .subs()
            .find(|(p, _)| *p == d.platform)
            .map(|(_, n)| n.to_lowercase())?;
        Some((u, room))
    })
}

/// a removal arrived: filed in the log, and on the tab when it is open. twitch and kick only.
pub(crate) fn record(app: &mut App, d: &Delete) {
    if !matches!(d.platform, Platform::Twitch | Platform::Kick) {
        return;
    }
    let Some((who, channel)) = who_and_room(app, d) else {
        return;
    };
    let label = if matches!(d.target, Target::All) {
        tr("proto.chat_cleared").to_string()
    } else {
        d.label.clone()
    };
    let act = Act {
        at: crate::clock::now_secs() as i64,
        platform: d.platform,
        channel,
        who,
        label,
    };
    if !app.special.modlog.push(act.clone()) {
        return;
    }
    if let Some(i) = special::find(app, TabKind::ModLog) {
        let ch = &mut app.channels[i];
        ch.deliver(msg(&act));
        if app.focus != i {
            ch.flag_event();
        } else {
            ch.mark_seen();
        }
    }
}

/// the tab's rows from the log, oldest first.
pub(crate) fn rows(log: &Log) -> Vec<Message> {
    log.rows().map(msg).collect()
}

/// the room of a row of this tab: where Enter goes.
pub(crate) fn room_of(m: &Message) -> String {
    m.tags
        .iter()
        .find(|t| t.kind == TagKind::Origin)
        .map(|t| t.text.trim_matches(|c| c == '[' || c == ']').to_string())
        .unwrap_or_default()
}

/// focus the open tab of `m`'s room, or say it is not open.
pub(crate) fn jump(app: &mut App, m: &Message) {
    let chan = room_of(m);
    match app
        .channels
        .iter()
        .position(|c| c.kind == TabKind::Channel && c.matches(m.platform, &chan))
    {
        Some(i) => {
            app.focus = i;
            app.mode = crate::app::InputMode::Normal;
        }
        None => app.status = Some(trf("special.not_open", &[("chan", &chan)])),
    }
}

/// `--mock`: the demo log, and its tab open.
pub(crate) fn seed_mock(app: &mut App) {
    for a in heatsync_core::mock::modlog(crate::clock::now_secs() as i64) {
        app.special.modlog.push(a);
    }
    special::add(app, TabKind::ModLog);
}

#[cfg(test)]
#[path = "modtabtests.rs"]
mod tests;
