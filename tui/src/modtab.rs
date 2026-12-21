//! the mod log tab: a row for each ban, timeout, delete and clear the relay reports in the rooms
//! you have open, newest at the bottom. twitch's CLEARCHAT / CLEARMSG and kick's moderation frames
//! (see `heatsync_core::proto`) are the whole source: a name, what happened, how long. kept for the
//! run, per room (`heatsync_core::modlog`).

use heatsync_core::i18n::{tr, trf};
use heatsync_core::modlog::{Act, Heard, Kind, Log, Named};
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
        what: said(a),
    });
    m.extra.ts = a.at.max(0) as u64;
    m.extra.act = Some(a.kind);
    m
}

/// what the row says happened: the label, and who did it when someone said.
fn said(a: &Act) -> String {
    if a.by.is_empty() {
        a.label.clone()
    } else {
        trf("modlog.by", &[("what", &a.label), ("by", &a.by)])
    }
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
        Target::Author(id) => c
            .messages
            .iter()
            .find(|m| m.platform == d.platform && m.uid.as_deref() == Some(id.as_str()))
            .map(|m| m.user.clone()),
        _ => None,
    };
    let who = |c: &heatsync_core::Channel| match &d.target {
        Target::User(u) | Target::Unban(u) => u.clone(),
        Target::Msg(_) | Target::Author(_) => held(c).unwrap_or_default(),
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
    let kind = match &d.target {
        Target::All => Kind::Clear,
        Target::Msg(_) => Kind::Delete,
        Target::Unban(_) => Kind::Unban,
        Target::User(_) if d.secs.is_some() => Kind::Timeout,
        Target::User(_) | Target::Author(_) => Kind::Ban,
    };
    let act = Act {
        at: crate::clock::now_secs() as i64,
        platform: d.platform,
        channel,
        kind,
        who,
        label,
        by: d.by.clone(),
    };
    // the log may name the mod on the way in (a frame came first): the tab shows what was filed
    if app.special.modlog.push(act) {
        if let Some(filed) = app.special.modlog.rows().last().cloned() {
            show(app, &filed);
        }
    }
}

/// one filed action, as a new row of the tab when it is open.
fn show(app: &mut App, act: &Act) {
    if let Some(i) = special::find(app, TabKind::ModLog) {
        let ch = &mut app.channels[i];
        ch.deliver(msg(act));
        if app.focus != i {
            ch.flag_event();
        } else {
            ch.mark_seen();
        }
    }
}

/// twitch says which mod did an action (`modlog:action`): the row the chat wrote names them, a lifted ban is
/// a row of its own, and a frame that came first waits for its row.
pub(crate) fn named(app: &mut App, n: Named) {
    // a room not open here has no rows to name and none to add, as a removal there is not filed
    if !app
        .channels
        .iter()
        .any(|c| c.matches(Platform::Twitch, &n.channel))
    {
        return;
    }
    match app.special.modlog.heard(n, crate::clock::now_secs() as i64) {
        Heard::Row(act) => show(app, &act),
        Heard::Named(act) => {
            if let Some(i) = special::find(app, TabKind::ModLog) {
                let at = act.at.max(0) as u64;
                let row = app.channels[i].messages.iter_mut().rev().find(|m| {
                    m.extra.ts == at
                        && m.user.eq_ignore_ascii_case(&act.who)
                        && room_of(m).eq_ignore_ascii_case(&act.channel)
                });
                if let Some(note) = row.and_then(|m| m.note.as_mut()) {
                    note.what = said(&act);
                }
            }
        }
        Heard::Held | Heard::Twin => {}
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

/// focus the open tab of `m`'s room, or say it is not open. the index of that tab when it is.
pub(crate) fn jump(app: &mut App, m: &Message) -> Option<usize> {
    let chan = room_of(m);
    match app
        .channels
        .iter()
        .position(|c| c.kind == TabKind::Channel && c.matches(m.platform, &chan))
    {
        Some(i) => {
            app.focus = i;
            app.mode = crate::app::InputMode::Normal;
            Some(i)
        }
        None => {
            app.status = Some(trf("special.not_open", &[("chan", &chan)]));
            None
        }
    }
}

/// where a mention's line is in its room's tab, newest first: by the platform's id when the mention kept
/// one, else by who said it and what, as the mention shows them. a line the filters hide is not one the
/// cursor can stand on.
fn find_line(ch: &heatsync_core::Channel, m: &Message) -> Option<usize> {
    let same = |x: &Message| {
        x.platform == m.platform
            && if m.extra.source_id.is_empty() {
                x.user.eq_ignore_ascii_case(&m.user) && x.text == m.text
            } else {
                x.id.as_deref() == Some(m.extra.source_id.as_str())
            }
    };
    ch.messages
        .iter()
        .rposition(same)
        .filter(|&i| !heatsync_core::filter::hidden(&ch.messages[i]))
}

/// enter on a mention: the room's tab, with the message cursor on the line that pinged you when the tab
/// still holds it. when it does not (it is older than what the tab keeps, or a filter hides it) the room
/// opens at its newest line and the status says so.
pub(crate) fn jump_to_line(app: &mut App, m: &Message) {
    let Some(i) = jump(app, m) else {
        return;
    };
    let ch = &app.channels[i];
    match find_line(ch, m) {
        Some(at) => {
            app.cursor = heatsync_core::scroll::abs_of(ch.seq, ch.messages.len(), at);
            app.mode = crate::app::InputMode::Cursor;
            app.status = None;
        }
        None => app.status = Some(trf("special.line_gone", &[("chan", &room_of(m))])),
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
