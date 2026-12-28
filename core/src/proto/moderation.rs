//! moderation frames: deleted lines, clears, bans and timeouts on every platform.

use super::line::{field, fmt_secs, paint_id, wire_secs};
use super::notes::note_line;
use super::youtube::yt_key;
use super::{ChatLine, Delete, Event, Target};
use crate::i18n::{tr, trf};
use crate::modlog::{Kind, Named};
use crate::{NoteKind, Platform};
use serde_json::Value;

/// an event stamped this far back is a replay, not news (the site's `STALE_MS`, 2 minutes): the lines
/// stay struck through, and no row says it again.
pub const STALE_SECS: u64 = 120;

/// is this removal's row a replay? its own time (the frame's `timestamp`) is more than [`STALE_SECS`]
/// behind `now_secs`; a row with no time is never stale.
pub fn stale_removal(line: &ChatLine, now_secs: u64) -> bool {
    line.extra.ts > 0 && now_secs.saturating_sub(line.extra.ts) > STALE_SECS
}

pub(super) fn is_irc(v: &Value, kind: &str) -> bool {
    v.get("message")
        .and_then(|m| m.get("type"))
        .and_then(Value::as_str)
        == Some(kind)
}

/// a message's platform id, if the frame carries one.
pub(super) fn id_of(m: &Value) -> Option<String> {
    m.get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(str::to_string)
}

/// twitch CLEARMSG → one message struck through.
pub(super) fn clearmsg_event(v: &Value) -> Event {
    line_gone(
        Platform::Twitch,
        field(v, "channel"),
        field(&v["message"], "targetMsgId"),
        String::new(),
    )
}

/// one line a mod removed, by the id it arrived with.
fn line_gone(platform: Platform, channel: String, id: String, by: String) -> Event {
    if id.is_empty() {
        return Event::Ignore;
    }
    Event::Delete {
        line: None,
        del: Delete {
            platform,
            channel,
            target: Target::Msg(id),
            label: tr("proto.deleted").into(),
            secs: None,
            at: 0,
            by,
        },
    }
}

/// twitch CLEARCHAT → ban / timeout / full clear: a mod-log note, and the
/// target's lines struck through.
pub(super) fn clearchat_event(v: &Value) -> Event {
    let m = &v["message"];
    removal(
        Platform::Twitch,
        field(v, "channel"),
        field(m, "targetUsername"),
        m.get("banDuration").and_then(Value::as_u64),
        String::new(),
        wire_secs(m),
    )
}

/// kick's ban, timeout or one deleted line, in the shapes twitch's
/// CLEARCHAT and CLEARMSG take. a kick removal always names someone or a
/// line: it never clears the whole chat.
pub(super) fn kick_moderation_event(v: &Value) -> Event {
    let channel = field(v, "channel");
    match v.get("action").and_then(Value::as_str) {
        Some("delete") => line_gone(
            Platform::Kick,
            channel,
            field(v, "messageId"),
            field(v, "moderator"),
        ),
        Some(a @ ("ban" | "timeout")) => {
            let who = field(v, "username");
            if who.is_empty() {
                return Event::Ignore;
            }
            let secs = (a == "timeout")
                .then(|| v.get("durationSec").and_then(Value::as_u64))
                .flatten()
                .filter(|&s| s > 0);
            // kick says who did it; twitch's clearchat does not
            removal(
                Platform::Kick,
                channel,
                who,
                secs,
                field(v, "moderator"),
                wire_secs(v),
            )
        }
        // a lifted ban or timeout: the person's struck lines come back, and one note says so
        Some("unban") => {
            let who = field(v, "username");
            if who.is_empty() {
                return Event::Ignore;
            }
            unban(
                Platform::Kick,
                channel,
                who,
                field(v, "moderator"),
                wire_secs(v),
            )
        }
        _ => Event::Ignore,
    }
}

/// a ban or timeout lifted from `who`: a mod-log note ("unbanned", "by name" when the platform says who), and
/// their struck lines un-struck.
fn unban(platform: Platform, channel: String, who: String, by: String, at: u64) -> Event {
    let label = tr("proto.unbanned").to_string();
    let said = if by.is_empty() {
        label.clone()
    } else {
        trf("modlog.by", &[("what", &label), ("by", &by)])
    };
    let mut line = note_line(
        platform,
        channel.clone(),
        who.clone(),
        None,
        NoteKind::Mod,
        said,
        String::new(),
    );
    if let Some(l) = line.as_mut() {
        l.extra.ts = at;
    }
    Event::Delete {
        line,
        del: Delete {
            platform,
            channel,
            target: Target::Unban(who),
            label,
            secs: None,
            at,
            by,
        },
    }
}

/// a person removed (timed out for `secs`, or banned), or the whole chat
/// cleared when no one is named: a mod-log note, and the lines struck through.
fn removal(
    platform: Platform,
    channel: String,
    target: String,
    secs: Option<u64>,
    by: String,
    at: u64,
) -> Event {
    let (label, t) = if target.is_empty() {
        (tr("proto.cleared").to_string(), Target::All)
    } else {
        let label = match secs {
            Some(s) => trf("proto.timed_out", &[("dur", &fmt_secs(s))]),
            None => tr("proto.banned").to_string(),
        };
        (label, Target::User(target.clone()))
    };
    // the mod-log row says who did it when the platform did ("timed out 10m by name"); the struck tag
    // on the person's own lines stays the short word
    // the notice reads as the site's does ("timed out for 10m"); the struck tag keeps the short label
    let said = match (by.is_empty(), secs) {
        (true, Some(s)) if !target.is_empty() => {
            trf("proto.mod_timed_out", &[("dur", &fmt_secs(s))])
        }
        (true, _) => label.clone(),
        (false, Some(s)) => trf(
            "proto.mod_timed_out_by",
            &[("dur", &fmt_secs(s)), ("by", &by)],
        ),
        (false, None) => trf("proto.banned_by", &[("by", &by)]),
    };
    let mut line = note_line(
        platform,
        channel.clone(),
        target,
        None,
        NoteKind::Mod,
        if matches!(t, Target::All) {
            tr("proto.chat_cleared").into()
        } else {
            said.clone()
        },
        String::new(),
    );
    if let Some(l) = line.as_mut() {
        l.extra.ts = at;
    }
    // a person (not the whole chat): the row can fold into the run above it
    if let (Some(l), Target::User(who)) = (line.as_mut(), &t) {
        l.extra.run = Some(Box::new(crate::runs::Run::new(
            who,
            &format!("{who} {said}"),
            secs.is_none(),
        )));
    }
    Event::Delete {
        line,
        del: Delete {
            platform,
            channel,
            target: t,
            label,
            secs,
            at,
            by,
        },
    }
}

/// a twitch login as heatsync spells one: lowercase letters, digits, underscore, 1 to 25.
fn login(s: &str) -> Option<String> {
    let ok =
        (1..=25).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    ok.then(|| s.to_ascii_lowercase())
}

/// `modlog:action`: which mod did a twitch ban, timeout, unban, lifted timeout or delete in a room the
/// viewer moderates (pushed to their own sockets while a client of theirs keeps the mod log watch alive).
/// never the line's words and never the reason. hostile json: every name is a plain login or the frame
/// is nothing.
pub(super) fn mod_by(v: &Value) -> Option<Named> {
    let name = |k: &str| v.get(k).and_then(Value::as_str).and_then(login);
    let channel = name("broadcasterLogin")?;
    let by = name("actor")?;
    let target = name("target");
    let (kind, label) = match v.get("action").and_then(Value::as_str)? {
        "ban" => (Kind::Ban, String::new()),
        "timeout" => (Kind::Timeout, String::new()),
        "delete" => (Kind::Delete, String::new()),
        "unban" => (Kind::Unban, tr("proto.unbanned").to_string()),
        "untimeout" => (Kind::Unban, tr("proto.untimedout").to_string()),
        _ => return None,
    };
    // everything but a deleted line is done to someone; a delete's author only helps the match
    if target.is_none() && kind != Kind::Delete {
        return None;
    }
    // the frame stamps milliseconds
    let at = v
        .get("at")
        .and_then(Value::as_i64)
        .filter(|t| *t > 0)
        .map_or(i64::MAX, |t| t / 1000);
    Some(Named {
        channel,
        kind,
        target: target.unwrap_or_default(),
        by,
        at,
        label,
    })
}

/// youtube delete frame: lines by message id, and every line of a banned author (`authorChannelIds`, the
/// channel ids youtube names; a line holds the same id as its `yt_` paint id). a bounded list: a hostile
/// frame cannot fan out into thousands of passes over the buffer.
pub(super) fn youtube_delete_event(v: &Value) -> Event {
    const MAX_AUTHORS: usize = 50;
    let strs = |k: &str| -> Vec<&str> {
        v.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    };
    let channel = yt_key(v);
    let del = |target: Target, label: &str| Event::Delete {
        line: None,
        del: Delete {
            platform: Platform::Youtube,
            channel: channel.clone(),
            target,
            label: label.into(),
            secs: None,
            at: 0,
            by: String::new(),
        },
    };
    let mut dels: Vec<Event> = strs("messageIds")
        .into_iter()
        .map(|id| del(Target::Msg(id.to_string()), tr("proto.deleted")))
        .collect();
    dels.extend(
        strs("authorChannelIds")
            .into_iter()
            .take(MAX_AUTHORS)
            .filter_map(|c| paint_id("yt_", c))
            .map(|who| del(Target::Author(who), tr("proto.banned"))),
    );
    Event::Batch(dels)
}
