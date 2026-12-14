//! social frames: mentions, whispers, feed rows, send origins and announcements.

use super::line::{color_of, field, hex_color, platform_or_twitch, refs_from, send_id, str_or_num};
use super::{ChatLine, Event, SpecialLine};
use crate::emote::{self, Emote};
use crate::{Extra, Platform, TabKind, Tag, TagKind};
use serde_json::{json, Value};

/// the server's answer to `GET /api/chat/origins`: which platform messages went out through
/// heatsync, each with the send it belongs to. a row naming no send says nothing a fold can
/// use and is left out; the list is bounded so a hostile answer cannot flood the book.
pub fn origins_from(v: &Value) -> Vec<(String, String)> {
    v.get("origins")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|o| o.get("origin").and_then(Value::as_str) == Some("heatsync"))
                .filter_map(|o| {
                    let id = field(o, "message_id");
                    let sid = send_id(o, "send_id");
                    (!id.is_empty() && !sid.is_empty()).then_some((id, sid))
                })
                .take(500)
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn origin_event(v: &Value) -> Event {
    let platform = v
        .get("platform")
        .and_then(Value::as_str)
        .and_then(|p| match p {
            "twitch" => Some(Platform::Twitch),
            "kick" => Some(Platform::Kick),
            "youtube" => Some(Platform::Youtube),
            _ => None,
        });
    let id = field(v, "messageId");
    let sid = send_id(v, "sendId");
    match platform {
        Some(platform) if !id.is_empty() && !sid.is_empty() => Event::Origin { platform, id, sid },
        _ => Event::Ignore,
    }
}

pub(super) fn announce_event(v: &Value) -> Event {
    let sid = send_id(v, "sendId");
    let text = field(v, "text");
    match v.get("ts").and_then(Value::as_u64) {
        Some(at_ms) if !sid.is_empty() && !text.is_empty() => Event::Announce { sid, text, at_ms },
        _ => Event::Ignore,
    }
}

/// a bare chat line for a virtual tab.
pub(crate) fn special_chat(
    platform: Platform,
    channel: String,
    id: Option<String>,
    user: String,
    color: Option<String>,
    content: String,
    emotes: Vec<Emote>,
) -> ChatLine {
    ChatLine {
        platform,
        channel,
        id,
        user,
        color,
        badges: Vec::new(),
        reply_to: None,
        note: None,
        content,
        emotes,
        stream: None,
        extra: Extra::default(),
        uid: None,
    }
}

/// `mention:rule-match` {ruleId, pattern, channel, platform, username, snippet,
/// url} → a mentions-tab line. the url is the server's deep link; we have no
/// use for it in a terminal.
pub(super) fn mention_event(v: &Value) -> Event {
    let platform = platform_or_twitch(v.get("platform").and_then(Value::as_str).unwrap_or(""));
    let channel = field(v, "channel");
    let user = field(v, "username");
    let snippet = field(v, "snippet");
    if user.is_empty() && snippet.is_empty() {
        return Event::Ignore;
    }
    let tags = vec![
        Tag::platform(),
        Tag::new(&format!("[{channel}]"), TagKind::Origin),
    ];
    Event::Special(SpecialLine {
        tab: TabKind::Mentions,
        line: special_chat(platform, channel, None, user, None, snippet, Vec::new()),
        tags,
        heat: 0.0,
        peer: None,
    })
}

/// `whisper:new` {from_twitch_login, from_display_name, from_color,
/// to_twitch_login, content, created_at} and `dm:new` {from_display_name,
/// from_color, content, created_at, from_user_id}. the frame type picks the
/// label; both land in the whispers tab.
pub(super) fn whisper_event(v: &Value, tab: TabKind) -> Event {
    let is_dm = v.get("type").and_then(Value::as_str) == Some("dm:new");
    let name = {
        let d = field(v, "from_display_name");
        if d.is_empty() {
            field(v, "from_twitch_login")
        } else {
            d
        }
    };
    let content = field(v, "content");
    if name.is_empty() && content.is_empty() {
        return Event::Ignore;
    }
    let color = v
        .get("from_color")
        .and_then(Value::as_str)
        .and_then(hex_color)
        .map(str::to_string);
    let peer = if is_dm {
        str_or_num(v, &["from_user_id"])
    } else {
        str_or_num(v, &["from_twitch_id"])
    }
    .and_then(|id| {
        let login = match field(v, "from_twitch_login") {
            l if l.is_empty() => name.clone(),
            l => l,
        };
        crate::social::contact(name.clone(), &login, id, is_dm)
    });
    let tag = if is_dm {
        Tag::new("[DM]", TagKind::Dm)
    } else {
        Tag::new("[whisper]", TagKind::Whisper)
    };
    // a dm carries the sender's picks (`emote_refs`, kept encrypted beside the body and sent back
    // on every dm); a twitch whisper has none, twitch's api carries only text
    let emotes = if is_dm { dm_refs(v) } else { Vec::new() };
    Event::Special(SpecialLine {
        tab,
        line: special_chat(
            Platform::Twitch,
            String::new(),
            None,
            name,
            color,
            content,
            emotes,
        ),
        tags: vec![tag],
        heat: 0.0,
        peer,
    })
}

/// the picks a dm row (a `dm:new` frame, or a row of `GET /api/cli/dm/<id>`) carries: the sender's own
/// refs, which own their words as any pick does.
pub fn dm_refs(m: &Value) -> Vec<Emote> {
    refs_from(
        m.get("emote_refs").or_else(|| m.get("emoteRefs")),
        emote::RefKind::Pick,
    )
}

/// the heatsync feed's `new-message` row (flat payload; `GET /api/messages`
/// rows share the shape): base36_id, content, username / display_name,
/// user_color, platform, heat, is_op, is_thread_op, emote_refs.
pub fn feed_row(v: &Value) -> Option<SpecialLine> {
    let id = str_or_num(v, &["base36_id", "id"])?;
    let user = {
        let d = field(v, "display_name");
        if d.is_empty() {
            field(v, "username")
        } else {
            d
        }
    };
    let content = field(v, "content");
    if user.is_empty() && content.is_empty() {
        return None;
    }
    let flag = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    let role = if flag("is_thread_op") {
        Tag::new("[OP]", TagKind::ThreadOp)
    } else if flag("is_op") {
        Tag::new("[OP]", TagKind::Op)
    } else {
        Tag::new("[RE]", TagKind::Reply)
    };
    let emotes = refs_from(
        v.get("emote_refs").or_else(|| v.get("emoteRefs")),
        emote::RefKind::Pick,
    );
    let mut tags = vec![role, Tag::new("", TagKind::Heat)];
    if v.get("edited_at").is_some_and(|e| !e.is_null()) {
        tags.push(Tag::new("*", TagKind::Edited));
    }
    Some(SpecialLine {
        tab: TabKind::Feed,
        line: special_chat(
            platform_or_twitch(v.get("platform").and_then(Value::as_str).unwrap_or("")),
            String::new(),
            Some(id),
            user,
            color_of(&json!({"color": v.get("user_color").cloned().unwrap_or(Value::Null)})),
            content,
            emotes,
        ),
        tags,
        heat: v.get("heat").and_then(Value::as_f64).unwrap_or(0.0),
        peer: None,
    })
}
