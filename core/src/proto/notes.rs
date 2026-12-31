//! notice lines and feed edits: usernotice, notice, kick subs and kicks, headline splits.

use super::line::{color_of, field, refs_from, shared_of, str_or_num, wire_ms, wire_secs};
use super::moderation::id_of;
use super::stream::held_by;
use super::{ChatLine, Event};
use crate::emote;
use crate::events::Switch;
use crate::i18n::{tr, trf};
use crate::{Extra, Note, NoteKind, Platform, Tint};
use serde_json::Value;

/// longest edited feed text we take (the site caps posts well below this).
pub(super) const MAX_EDIT_TEXT: usize = 8_000;
/// longest message id we take.
const MAX_ID: usize = 128;

/// `message-edited` {message_id, content, emote_refs} or `message-updated` (the
/// whole row, `base36_id`), bare or wrapped in `data`. no id or no text → nothing.
pub(super) fn feed_edit(v: &Value) -> Event {
    let m = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    let Some(id) = str_or_num(m, &["base36_id", "message_id", "id"]).filter(|s| s.len() <= MAX_ID)
    else {
        return Event::Ignore;
    };
    let text = field(m, "content");
    if text.is_empty() {
        return Event::Ignore;
    }
    let text = text.chars().take(MAX_EDIT_TEXT).collect();
    let emotes = refs_from(
        m.get("emote_refs").or_else(|| m.get("emoteRefs")),
        emote::RefKind::Pick,
    );
    Event::FeedEdit { id, text, emotes }
}

/// `message-updated`: the row as it stands now. its text is an edit (as above), and its `heat` is the number the
/// row shows (the reply count has no place on a terminal row). either alone, or both in order; neither = nothing.
pub(super) fn feed_updated(v: &Value) -> Event {
    let m = v.get("data").filter(|d| d.is_object()).unwrap_or(v);
    let heat = str_or_num(m, &["base36_id", "message_id", "id"])
        .filter(|s| s.len() <= MAX_ID)
        .zip(
            m.get("heat")
                .and_then(Value::as_f64)
                .filter(|h| h.is_finite() && *h >= 0.0),
        )
        .map(|(id, heat)| Event::FeedHeat { id, heat });
    match (feed_edit(v), heat) {
        (Event::Ignore, None) => Event::Ignore,
        (e, None) => e,
        (Event::Ignore, Some(h)) => h,
        (e, Some(h)) => Event::Batch(vec![e, h]),
    }
}

/// platform system messages open with the actor's name ("RealCK3 subscribed
/// at Tier 1…"). strip it so the colored username isn't printed twice; a
/// headline that doesn't open with the actor is self-contained (raid counts,
/// mystery-gift totals), so the separate actor is dropped instead.
pub(super) fn split_headline(user: &mut String, what: &str) -> String {
    if user.is_empty() || what.is_empty() {
        return what.to_string();
    }
    if let Some(rest) = what.strip_prefix(user.as_str()) {
        // only a word boundary counts — user "a" must not eat "announcement".
        if rest.chars().next().is_some_and(|c| !c.is_alphanumeric()) {
            let rest = rest.trim_start_matches(':').trim_start();
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    user.clear();
    what.to_string()
}

/// a bare note line — no chat text, just the event.
pub(crate) fn note_line(
    platform: Platform,
    channel: String,
    user: String,
    color: Option<String>,
    kind: NoteKind,
    what: String,
    content: String,
) -> Option<ChatLine> {
    if what.is_empty() && content.is_empty() {
        return None;
    }
    Some(ChatLine {
        platform,
        channel,
        id: None,
        user,
        color,
        badges: Vec::new(),
        reply_to: None,
        note: Some(Note { kind, what }),
        extra: Extra::default(),
        stream: None,
        content,
        uid: None,
        emotes: Vec::new(),
    })
}

/// twitch USERNOTICE → inline event. the system message is the headline;
/// `content` (a resub message) stays chat text under it.
pub(super) fn usernotice_line(m: &Value, channel: Option<&Value>) -> Option<ChatLine> {
    let sub = m.get("subType").and_then(Value::as_str).unwrap_or("");
    let kind = match sub {
        // the site's own map (client/chat/notice-kind.js): a prime upgrade and an extended sub are subs
        "sub" | "resub" | "primepaidupgrade" | "extendsub" => NoteKind::Sub,
        "subgift"
        | "anonsubgift"
        | "submysterygift"
        | "giftpaidupgrade"
        | "anongiftpaidupgrade"
        | "rewardgift"
        | "standardpayforward"
        | "communitypayforward" => NoteKind::Gift,
        // a bits badge tier rings like bits
        "bitsbadgetier" => NoteKind::Cheer,
        "raid" | "unraid" => NoteKind::Raid,
        "announcement" => NoteKind::Announce(Tint::from_name(&field(m, "announceColor"))),
        "watchstreak" => NoteKind::Streak,
        "viewermilestone" => NoteKind::Milestone,
        "charitydonation" | "charity_donation" => NoteKind::Charity,
        "modiversary" | "mod-anniversary" | "mod_anniversary" => NoteKind::ModAnniv,
        "ritual" | "new_chatter" => NoteKind::Ritual,
        _ => NoteKind::Notice, // future subtypes
    };
    let mut user = {
        let d = field(m, "displayName");
        if d.is_empty() {
            field(m, "username")
        } else {
            d
        }
    };
    let text = field(m, "content");
    let sys = field(m, "systemMessage");
    let mut what = split_headline(&mut user, &sys);
    if what.is_empty() && sub == "announcement" {
        what = tr("proto.announced").into();
    }
    let channel = channel.and_then(Value::as_str).unwrap_or("").to_string();
    let color = color_of(m);
    // the notice's own id: the relay sends a usernotice once from irc and once
    // from eventsub, and this is how a tab knows the two are one.
    note_line(Platform::Twitch, channel, user, color, kind, what, text).map(|l| ChatLine {
        id: id_of(m),
        extra: Extra {
            shared: shared_of(m),
            ..l.extra
        },
        ..l
    })
}

/// twitch NOTICE → server line ("this room is now in slow mode").
pub(super) fn notice_line(m: &Value, channel: Option<&Value>) -> Option<ChatLine> {
    let text = field(m, "content");
    if text.is_empty() {
        return None;
    }
    let channel = channel.and_then(Value::as_str).unwrap_or("").to_string();
    note_line(
        Platform::Twitch,
        channel,
        String::new(),
        None,
        NoteKind::Notice,
        text,
        String::new(),
    )
}

/// kick subscription webhook → sub / resub / gift bomb. the `message` field
/// is kick's system text ("slowlux resubscribed for 39 months!").
pub(super) fn kick_sub_line(v: &Value) -> Option<ChatLine> {
    let channel = field(v, "channel");
    if channel.is_empty() {
        return None;
    }
    let mut user = field(v, "username");
    let et = v.get("eventType").and_then(Value::as_str).unwrap_or("");
    let kind = if et == "gift" {
        NoteKind::Gift
    } else {
        NoteKind::Sub
    };
    let msg = field(v, "message");
    let mut what = split_headline(&mut user, &msg);
    if what.is_empty() {
        what = match et {
            "renewal" => match v.get("months").and_then(Value::as_u64) {
                Some(mo) if mo > 0 => trf("proto.resub_months", &[("months", &mo.to_string())]),
                _ => tr("proto.resub").into(),
            },
            "gift" => {
                let n = v
                    .get("giftees")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                if n > 1 {
                    trf("proto.gifted_subs", &[("n", &n.to_string())])
                } else {
                    tr("proto.gifted_sub").into()
                }
            }
            _ => tr("proto.subscribed").into(),
        };
    }
    note_line(
        Platform::Kick,
        channel,
        user,
        None,
        kind,
        what,
        String::new(),
    )
    .map(|l| held_by(stamped(l, v), Switch::Sub))
}

/// kick "kicks" gifted (kick's bits) → cheer with the user's message.
pub(super) fn kick_kicks_line(v: &Value) -> Option<ChatLine> {
    let channel = field(v, "channel");
    if channel.is_empty() {
        return None;
    }
    let amount = v.get("amount").and_then(Value::as_u64).unwrap_or(0);
    let gift = field(v, "giftName");
    let what = if amount > 0 && !gift.is_empty() {
        trf(
            "proto.gifted_kicks_named",
            &[("n", &amount.to_string()), ("gift", &gift)],
        )
    } else if amount > 0 {
        trf("proto.gifted_kicks_n", &[("n", &amount.to_string())])
    } else {
        tr("proto.gifted_kicks").to_string()
    };
    note_line(
        Platform::Kick,
        channel,
        field(v, "username"),
        None,
        NoteKind::Cheer,
        what,
        field(v, "message"),
    )
    .map(|l| held_by(stamped(l, v), Switch::Sub))
}

/// the id and time a kick notice is known by: the live frame and the room's day of them (the join's
/// `kick-notices-backfill`) carry the same ones, so a line seen live is not drawn again, and a replayed
/// one goes in by the time it happened.
fn stamped(mut l: ChatLine, v: &Value) -> ChatLine {
    l.id = id_of(v);
    l.extra.ts = wire_secs(v);
    l.extra.said_ms = wire_ms(v);
    l
}

/// a kick room's last day of sub, gift and kicks lines, sent once on joining it: each line as its live frame
/// reads, in the room the frame names (a notice that names another is read as this room's), at most
/// [`NOTICES_MAX`] of them. a notice of a type this reads not, or one that is not an object, is skipped.
pub(super) fn kick_notices(v: &Value) -> Event {
    let room = v.get("channel").and_then(Value::as_str).unwrap_or("");
    let lines = v
        .get("notices")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .take(NOTICES_MAX)
                .filter_map(|n| {
                    let mut n = n.as_object()?.clone();
                    if !room.is_empty() {
                        n.insert("channel".into(), Value::String(room.to_string()));
                    }
                    let n = Value::Object(n);
                    match n.get("type").and_then(Value::as_str) {
                        Some("kick-sub-event") => kick_sub_line(&n),
                        Some("kick-kicks-event") => kick_kicks_line(&n),
                        _ => None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Event::Backfill(lines)
}

/// the most notices one join's frame is read for (the relay keeps 100 a room).
const NOTICES_MAX: usize = 100;
