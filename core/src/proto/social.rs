//! social frames: mentions, whispers, feed rows, send origins and announcements.

use super::line::{color_of, field, hex_color, platform_or_twitch, refs_from, send_id, str_or_num};
use super::{ChatLine, DmPlace, Event, SpecialLine};
use crate::emote::{self, Emote};
use crate::{Extra, Platform, TabKind, Tag, TagKind};
use serde_json::{json, Value};

/// the chats a send went to, as the server says it (`legs`): 0 when the field is missing or not a count.
/// bounded, so a hostile number is no more than a plausible one.
fn legs_told(v: &Value) -> u32 {
    v.get("legs")
        .and_then(Value::as_u64)
        .map_or(0, |n| n.min(64) as u32)
}

/// the platforms the server names for a send (`chats`: `["twitch","kick"]`, each once), as [`chat_bit`]s. a
/// name that is not a platform we know is left out, so nothing a hostile frame says draws a logo.
///
/// [`chat_bit`]: crate::sendfold::chat_bit
fn chats_named(v: &Value) -> u8 {
    v.get("chats").and_then(Value::as_array).map_or(0, |a| {
        a.iter()
            .filter_map(Value::as_str)
            .filter_map(|p| match p {
                "twitch" => Some(Platform::Twitch),
                "kick" => Some(Platform::Kick),
                "youtube" => Some(Platform::Youtube),
                _ => None,
            })
            .fold(0, |bits, p| bits | crate::sendfold::chat_bit(p))
    })
}

/// the server's answer to `GET /api/chat/origins`: which platform messages went out through
/// heatsync, each with the send it belongs to and the chats that send went to (0 = not said). a row
/// naming no send says nothing a fold can use and is left out; the list is bounded so a hostile
/// answer cannot flood the book.
pub fn origins_from(v: &Value) -> Vec<(String, String, u32, u8)> {
    v.get("origins")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|o| o.get("origin").and_then(Value::as_str) == Some("heatsync"))
                .filter_map(|o| {
                    let id = field(o, "message_id");
                    let sid = send_id(o, "send_id");
                    (!id.is_empty() && !sid.is_empty())
                        .then(|| (id, sid, legs_told(o), chats_named(o)))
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
        Some(platform) if !id.is_empty() && !sid.is_empty() => Event::Origin {
            platform,
            id,
            sid,
            legs: legs_told(v),
            chats: chats_named(v),
        },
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
    let from = if is_dm {
        str_or_num(v, &["from_user_id"])
    } else {
        str_or_num(v, &["from_twitch_id"])
    };
    let login = match field(v, "from_twitch_login") {
        l if l.is_empty() => name.clone(),
        l => l,
    };
    // a dm's row id is the stored message's: `dm:message` tells the same row under the same id
    let id = is_dm
        .then(|| str_or_num(v, &["id"]).map(|i| dm_row_id(&i)))
        .flatten();
    // a dm carries the sender's picks (`emote_refs`, kept encrypted beside the body and sent back
    // on every dm); a twitch whisper has none, twitch's api carries only text
    let emotes = if is_dm { dm_refs(v) } else { Vec::new() };
    Event::Special(incoming(
        tab, is_dm, id, name, &login, color, content, from, emotes,
    ))
}

/// the id a dm row has in the whispers tab: the stored message's id under a `d`, so one stored message
/// is one line however many frames tell it, and a deletion finds it.
pub fn dm_row_id(message_id: &str) -> String {
    format!("d{message_id}")
}

/// a whisper or dm someone sent you, as a row for the whispers tab.
#[allow(clippy::too_many_arguments)]
pub(super) fn incoming(
    tab: TabKind,
    is_dm: bool,
    id: Option<String>,
    name: String,
    login: &str,
    color: Option<String>,
    content: String,
    from: Option<String>,
    emotes: Vec<Emote>,
) -> SpecialLine {
    let peer = from.and_then(|id| crate::social::contact(name.clone(), login, id, is_dm));
    let tag = if is_dm {
        Tag::new("[DM]", TagKind::Dm)
    } else {
        Tag::new("[whisper]", TagKind::Whisper)
    };
    SpecialLine {
        tab,
        line: special_chat(
            Platform::Twitch,
            String::new(),
            id,
            name,
            color,
            content,
            emotes,
        ),
        tags: vec![tag],
        heat: 0.0,
        peer,
    }
}

/// `dm:message` {threadId, message: {id, sender_id, sender_username, sender_display_name, sender_color,
/// content, emote_refs}}: a message in one of your dm threads. the site's dm page sends through the thread
/// route, which tells this frame and never `dm:new`; the older route tells both for one message. `from` is
/// the sender's id, so the app can tell your own from theirs.
pub(super) fn dm_message_event(v: &Value) -> Event {
    let Some(m) = v.get("message") else {
        return Event::Ignore;
    };
    let (Some(id), Some(from)) = (str_or_num(m, &["id"]), str_or_num(m, &["sender_id"])) else {
        return Event::Ignore;
    };
    let content = field(m, "content");
    if content.trim().is_empty() {
        return Event::Ignore;
    }
    let login = field(m, "sender_username");
    let name = match field(m, "sender_display_name") {
        d if d.is_empty() => login.clone(),
        d => d,
    };
    if name.is_empty() {
        return Event::Ignore;
    }
    let color = m
        .get("sender_color")
        .and_then(Value::as_str)
        .and_then(hex_color)
        .map(str::to_string);
    let mut line = incoming(
        TabKind::Whispers,
        true,
        Some(dm_row_id(&id)),
        name,
        &login,
        color,
        content,
        Some(from.clone()),
        dm_refs(m),
    );
    let thread = str_or_num(v, &["threadId"]).filter(|t| crate::devsync::plain_id(t));
    let place = match m.get("is_group").and_then(Value::as_bool) {
        None => DmPlace::Unknown,
        Some(false) => DmPlace::Direct {
            to: str_or_num(m, &["to_user_id"]),
            thread,
        },
        Some(true) => {
            let name = field(m, "thread_name");
            let name = Some(
                crate::sanitize::clean(&name)
                    .chars()
                    .take(40)
                    .collect::<String>(),
            )
            .filter(|n| !n.trim().is_empty());
            // a group's line is the group's: no person to answer, none to learn as a dm contact
            let label = match &name {
                Some(n) => crate::i18n::trf("social.group_in", &[("name", n)]),
                None => crate::i18n::tr("social.group_unnamed").to_string(),
            };
            line.tags = vec![Tag::new(&label, TagKind::Group)];
            line.peer = None;
            DmPlace::Group { name, thread }
        }
    };
    Event::DmMessage { from, place, line }
}

/// `dm:message-deleted` {threadId, messageId}: one dm is gone, for both people.
pub(super) fn dm_deleted_event(v: &Value) -> Event {
    match str_or_num(v, &["messageId"]) {
        Some(id) => Event::DmGone(dm_row_id(&id)),
        None => Event::Ignore,
    }
}

/// `dm:typing` {threadId, userId}: that person is typing in one of your threads.
pub(super) fn dm_typing_event(v: &Value) -> Event {
    match str_or_num(v, &["userId"]) {
        Some(id) if crate::devsync::plain_id(&id) => Event::DmTyping(id),
        _ => Event::Ignore,
    }
}

/// the picks a dm row (a `dm:new` frame, or a row of `GET /api/cli/dm/<id>`) carries: the sender's own
/// refs, which own their words as any pick does.
pub fn dm_refs(m: &Value) -> Vec<Emote> {
    refs_from(
        m.get("emote_refs").or_else(|| m.get("emoteRefs")),
        emote::RefKind::Pick,
    )
}

/// the most characters of a quoted post's first line a row keeps.
const QUOTE_MAX: usize = 120;

/// the quoted post a feed row carries (`quoted_message`): who wrote it and its first line, as the site's quote
/// card has them. the server leaves the object off when the quoted post is gone, hidden or blocked, and an
/// anonymous post has no name: the line then reads without one. nothing to read = no quote.
fn quote_of(q: &Value) -> Option<(String, String)> {
    let who = match field(q, "username") {
        u if u.is_empty() => field(q, "display_name"),
        u => u,
    };
    let first = q
        .get("content")
        .and_then(Value::as_str)
        .and_then(|c| c.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("");
    let text: String = crate::sanitize::clean(first)
        .chars()
        .take(QUOTE_MAX)
        .collect();
    (!who.is_empty() || !text.is_empty()).then_some((who, text))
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
    let quote = v.get("quoted_message").and_then(quote_of);
    let mut tags = vec![role, Tag::new("", TagKind::Heat)];
    if v.get("edited_at").is_some_and(|e| !e.is_null()) {
        tags.push(Tag::new("*", TagKind::Edited));
    }
    let mut line = special_chat(
        platform_or_twitch(v.get("platform").and_then(Value::as_str).unwrap_or("")),
        String::new(),
        Some(id),
        user,
        color_of(&json!({"color": v.get("user_color").cloned().unwrap_or(Value::Null)})),
        content,
        emotes,
    );
    line.extra.quote = quote;
    line.extra.author = str_or_num(v, &["user_id"])
        .filter(|a| a.len() <= 64)
        .unwrap_or_default();
    // the site's own test (message-element.js): no account id, or the name it gives a post with none
    line.extra.anon = line.extra.author.is_empty() || field(v, "display_name") == "Anonymous";
    Some(SpecialLine {
        tab: TabKind::Feed,
        line,
        tags,
        heat: v.get("heat").and_then(Value::as_f64).unwrap_or(0.0),
        peer: None,
    })
}
