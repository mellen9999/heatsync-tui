//! chat lines off a frame: text, emotes, colours, badges, ids and times.

use super::moderation::id_of;
use super::ChatLine;
use crate::emote::{self, Emote};
use crate::i18n::{tr, trf};
use crate::{sanitize, Badge, Extra, Note, NoteKind, Platform};
use serde_json::Value;

/// pull a ChatLine out of a message object. drops lines with empty user+text.
pub(super) fn line_from(
    m: &Value,
    platform: Platform,
    channel: Option<&Value>,
) -> Option<ChatLine> {
    let user_raw = m
        .get("displayName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| m.get("username").and_then(Value::as_str))
        .unwrap_or("");
    let content_raw = m.get("content").and_then(Value::as_str).unwrap_or("");
    // native emote positions / tokens read the RAW text (positions are in the
    // sender's code points), before sanitizing shifts anything.
    let (content_raw, emotes) = msg_emotes(m, platform, content_raw);
    let user = sanitize::clean(user_raw);
    let content = sanitize::clean(&content_raw);
    let (content, ticket) = crate::dupe::strip_marks(&content);
    let content = content.to_string();
    if user.is_empty() && content.is_empty() {
        return None;
    }
    let color = color_of(m);
    let channel = channel.and_then(Value::as_str).unwrap_or("").to_string();
    // a chat line can still be an event: cheered bits, a reward redemption
    // with text, a highlighted message. the note marks it, the text stays chat.
    let note = if let Some(bits) = m.get("bits").and_then(Value::as_u64).filter(|b| *b > 0) {
        Some(Note {
            kind: NoteKind::Cheer,
            what: trf("proto.cheered", &[("bits", &bits.to_string())]),
        })
    } else if m
        .get("isRedemption")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some(Note {
            kind: NoteKind::Redeem,
            what: tr("proto.redeemed").into(),
        })
    } else {
        None
    };
    let base = extra_of(m);
    Some(ChatLine {
        platform,
        channel,
        id: id_of(m),
        user,
        color,
        badges: with_verified(badges_from(m.get("badges")), platform, m),
        reply_to: m
            .get("replyTo")
            .and_then(|r| r.get("username"))
            .and_then(Value::as_str)
            .map(sanitize::clean)
            .filter(|s| !s.is_empty()),
        note,
        extra: Extra {
            // kick quotes a line's emotes as tokens too: they read as names there
            reply_text: match platform {
                Platform::Kick => emote::kick_native(&base.reply_text).0,
                _ => base.reply_text,
            },
            ticket,
            ..base
        },
        stream: None,
        content,
        uid: uid_of(m, platform),
        emotes,
    })
}

/// a `{name: {url, provider, zeroWidth}}` ref map (or the short `{url, p, z}` a ticket answers with) → refs of one kind: relay
/// `hsEmotes` are the sender's inventory ([`emote::RefKind::Sender`]), feed and
/// edit `emote_refs` are the sender's own picks ([`emote::RefKind::Pick`]).
/// a stub ({name, cw} or `gone`, no url) carries nothing to draw: as a pick it
/// stays a `Gone` ref, so the word is plain text rather than leak the hidden
/// image or borrow a look-alike; as a sender ref it is dropped.
pub(super) fn refs_from(v: Option<&Value>, kind: emote::RefKind) -> Vec<Emote> {
    let Some(map) = v.and_then(Value::as_object) else {
        return Vec::new();
    };
    map.iter()
        .take(MAX_REFS)
        .filter_map(|(name, r)| {
            // a flagged ref is a stub whatever else it carries: never a picture (core::cw)
            let url = match r.get("url").and_then(Value::as_str) {
                Some(u)
                    if r.get("gone").and_then(Value::as_bool) != Some(true)
                        && !crate::cw::flagged(r) =>
                {
                    u
                }
                _ if kind == emote::RefKind::Pick => return Emote::gone(name),
                _ => return None,
            };
            let provider = r
                .get("provider")
                .or_else(|| r.get("p"))
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
                .unwrap_or("heatsync");
            let zw = r
                .get("zeroWidth")
                .or_else(|| r.get("z"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut e = emote::msg_ref(name, url, provider, zw)?;
            e.kind = kind;
            Some(e)
        })
        .collect()
}

/// an emote ticket's answer (`GET /api/emote-tickets/<id>`: `{refs: {name: {p, id, url, z?, a?}}}`): the
/// sender's picks, which outrank the room's copy of a word as any pick does. a withdrawn one stays a gone
/// pick, so its word is plain text. `None` for a body that is not a ticket's (no `refs` object).
pub fn ticket_refs(body: &Value) -> Option<Vec<Emote>> {
    let refs = body.get("refs").filter(|r| r.is_object())?;
    Some(refs_from(Some(refs), emote::RefKind::Pick))
}

/// an archive row's record of the twitch emotes its line carried (`emote_refs`: `{"twitch": {name:
/// url}}`), read as the live line's tag is: each picture is made again from its id, never fetched
/// from the url as given, so a row can name nothing but a twitch emote.
pub fn archive_refs(v: Option<&Value>) -> Vec<Emote> {
    const CDN: &str = "https://static-cdn.jtvnw.net/emoticons/v2/";
    let Some(map) = v.and_then(|v| v.get("twitch")).and_then(Value::as_object) else {
        return Vec::new();
    };
    map.iter()
        .take(MAX_REFS)
        .filter_map(|(name, url)| {
            let id = url.as_str()?.strip_prefix(CDN)?.split('/').next()?;
            emote::twitch_ref(name, id)
        })
        .collect()
}

/// most refs one message may carry — a hostile relay can't make us hold more.
pub(super) const MAX_REFS: usize = 64;

/// a message's emote refs, plus its text (kick tokens are rewritten to names).
/// order is priority, first wins: the platform's native ids (exact by position,
/// what the line literally carries), the picks the sender's app shipped
/// (`emote_refs`), then the relay's `hsEmotes` (the sender's inventory emotes,
/// matched to words server-side — a guess, so the room outranks them).
pub(super) fn msg_emotes(m: &Value, platform: Platform, content: &str) -> (String, Vec<Emote>) {
    let mut refs: Vec<Emote> = Vec::new();
    let mut add = |e: Emote| {
        if refs.len() < MAX_REFS && !refs.iter().any(|r| r.name == e.name) {
            refs.push(e);
        }
    };
    let mut text = content.to_string();
    match platform {
        Platform::Twitch => {
            if let Some(tag) = m.get("emotes").and_then(Value::as_str) {
                for e in emote::twitch_native(tag, content) {
                    add(e);
                }
            }
            // relays that pre-resolve the tag send name → url instead
            if let Some(map) = m.get("twitchEmotes").and_then(Value::as_object) {
                for (name, url) in map.iter().take(MAX_REFS) {
                    if let Some(e) = url
                        .as_str()
                        .and_then(|u| emote::msg_ref(name, u, "twitch", false))
                        .map(Emote::into_pick)
                    {
                        add(e);
                    }
                }
            }
            // the gif keyboard: the caption is the text, the picture rides beside it
            let (dressed, pics) = crate::gif::dress(&text, &crate::gif::list(m.get("gifs")));
            text = dressed;
            for e in pics {
                add(e);
            }
        }
        Platform::Kick => {
            let (rewritten, native) = emote::kick_native(content);
            text = rewritten;
            for e in native {
                add(e);
            }
        }
        // youtube's image-only emoji: `{type, url, alt}` beside the text, which holds each as its alt
        Platform::Youtube => {
            let list: Vec<(String, String)> = m
                .get("emotes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(MAX_REFS)
                .map(|e| (field(e, "alt"), field(e, "url")))
                .collect();
            let (rewritten, native) = emote::yt_emoji(content, &list);
            text = rewritten;
            for e in native {
                add(e);
            }
        }
    }
    // what the sender's own app shipped with the line: picks, outranking the room
    for e in refs_from(
        m.get("emote_refs").or_else(|| m.get("emoteRefs")),
        emote::RefKind::Pick,
    ) {
        add(e);
    }
    for e in refs_from(m.get("hsEmotes"), emote::RefKind::Sender) {
        add(e);
    }
    (text, refs)
}

/// a `#rrggbb`/`#rgb` user color, if the object carries a valid one.
pub(super) fn color_of(m: &Value) -> Option<String> {
    m.get("color")
        .and_then(Value::as_str)
        .and_then(hex_color)
        .map(str::to_string)
}

/// `s` when it is `#rgb` or `#rrggbb` with real hex digits — three or six, never `#zzzzzz`.
pub fn hex_color(s: &str) -> Option<&str> {
    let digits = s.strip_prefix('#')?;
    (matches!(digits.len(), 3 | 6) && digits.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
}

/// a `#rrggbb` string.
pub(super) fn color_str(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// a paint-space id: `prefix` + a safe token (the server's id charset), or
/// `None` for anything that isn't one.
pub(super) fn paint_id(prefix: &str, raw: &str) -> Option<String> {
    let ok = !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then(|| format!("{prefix}{raw}"))
}

/// a stream frame's streamer id in paint space: the platform's own id as a
/// string (twitch id, kick id, youtube channel id), prefixed like chat's.
/// anything that isn't a short safe token is dropped.
pub(crate) fn stream_uid(v: &Value, platform: Platform) -> Option<String> {
    let id = v.get("userId").and_then(Value::as_str)?;
    match platform {
        Platform::Twitch => paint_id("", id),
        Platform::Kick => paint_id("kick_", id),
        Platform::Youtube => paint_id("yt_", id),
    }
}

/// the sender's paint-space id: twitch's bare user id, kick's `kick_<id>`
/// (kick ids overlap twitch's range, so they must never go bare). the relay
/// sends `userId`; kick frames may name it `senderId`.
fn uid_of(m: &Value, platform: Platform) -> Option<String> {
    let id = ["userId", "senderId"]
        .iter()
        .find_map(|k| match m.get(*k)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })?;
    match platform {
        Platform::Twitch => paint_id("", &id),
        Platform::Kick => paint_id("kick_", &id),
        Platform::Youtube => None,
    }
}

/// when the server says a line was said (`timestamp`, ms; seconds are read too), in seconds. 0 = no time.
pub(super) fn wire_secs(m: &Value) -> u64 {
    let t = m.get("timestamp").and_then(Value::as_u64).unwrap_or(0);
    if t > 100_000_000_000 {
        t / 1000
    } else {
        t
    }
}

/// the same time in ms, only when the wire gave ms (0 = no time, or seconds only).
pub(super) fn wire_ms(m: &Value) -> u64 {
    let t = m.get("timestamp").and_then(Value::as_u64).unwrap_or(0);
    if t > 100_000_000_000 {
        t
    } else {
        0
    }
}

/// a send id off the wire: what the server mints are short plain tokens.
pub(super) fn send_id(v: &Value, key: &str) -> String {
    let s = v.get(key).and_then(Value::as_str).unwrap_or("");
    if s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        s.to_string()
    } else {
        String::new()
    }
}

/// reply snippet + action / first / highlight flags off a message object.
fn extra_of(m: &Value) -> Extra {
    let flag = |k: &str| m.get(k).and_then(Value::as_bool).unwrap_or(false);
    Extra {
        reply_text: m
            .get("replyTo")
            .map(|r| crate::dupe::strip(&field(r, "content")).to_string())
            .unwrap_or_default(),
        action: flag("isAction"),
        first: flag("isFirstMsg"),
        bits: m
            .get("bits")
            .and_then(Value::as_u64)
            .map_or(0, |b| b.min(u64::from(u32::MAX)) as u32),
        highlight: flag("isHighlighted"),
        ts: wire_secs(m),
        said_ms: wire_ms(m),
        ring: 0,
        sid: send_id(m, "_sendId"),
        channel: String::new(),
        local: false,
        send: None,
        stripe: false,
        send_legs: Vec::new(),
        send_note: String::new(),
        run: None,
        parent: m
            .get("replyTo")
            .and_then(|r| r.get("messageId"))
            .and_then(Value::as_str)
            .and_then(crate::chain::clean_id)
            .unwrap_or_default(),
        root: m
            .get("replyTo")
            .and_then(|r| r.get("threadId"))
            .and_then(Value::as_str)
            .and_then(crate::chain::clean_id)
            .unwrap_or_default(),
        look: 0,
        shared: shared_of(m),
        ..Extra::default()
    }
}

/// the room a shared-chat copy came from (`sharedFrom.roomId`), empty on the room's own line.
pub(super) fn shared_of(m: &Value) -> String {
    m.get("sharedFrom")
        .and_then(|r| r.get("roomId"))
        .and_then(Value::as_str)
        .map(crate::sharedroom::clean_id)
        .unwrap_or_default()
}

/// sanitized string field, empty when absent.
pub(crate) fn field(v: &Value, k: &str) -> String {
    sanitize::clean(v.get(k).and_then(Value::as_str).unwrap_or(""))
}

/// terse duration for timeouts: 45s, 10m, 2h, 1d.
pub(crate) fn fmt_secs(s: u64) -> String {
    if s >= 86_400 && s.is_multiple_of(86_400) {
        format!("{}d", s / 86_400)
    } else if s >= 3_600 && s.is_multiple_of(3_600) {
        format!("{}h", s / 3_600)
    } else if s >= 60 && s.is_multiple_of(60) {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    }
}

pub(super) fn platform_of(s: &str) -> Option<Platform> {
    match s {
        "twitch" => Some(Platform::Twitch),
        "kick" => Some(Platform::Kick),
        "youtube" => Some(Platform::Youtube),
        _ => None,
    }
}

/// first present key as a string (numbers allowed — ids arrive either way).
pub(crate) fn str_or_num(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match v.get(*k)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

pub(crate) fn platform_or_twitch(s: &str) -> Platform {
    match s {
        "kick" => Platform::Kick,
        "youtube" | "yt" => Platform::Youtube,
        _ => Platform::Twitch,
    }
}

/// kick's verified tick rides a kick line as `isVerified`, not as a badge entry: it is the same ✓ twitch's
/// partner badge is, once, when the badges did not already carry one.
fn with_verified(mut badges: Vec<Badge>, platform: Platform, m: &Value) -> Vec<Badge> {
    let verified = platform == Platform::Kick
        && m.get("isVerified").and_then(Value::as_bool) == Some(true)
        && !badges.iter().any(|b| b.kind == crate::BadgeKind::Verified);
    if verified {
        badges.extend(Badge::from_name("verified", 0));
    }
    badges
}

/// badges in either platform shape → normalized [`Badge`]s, deduped, order kept.
/// twitch: `"broadcaster/1,subscriber/12"` (a comma string, name before `/`);
/// kick and the archive API: `[{ "name": "moderator", "version": "1" }, …]`.
/// anything else → empty. public because the archive backfill reuses it.
pub fn badges_from(v: Option<&Value>) -> Vec<Badge> {
    let mut out: Vec<Badge> = Vec::new();
    let mut push = |name: &str, ver: u16, wire: &str, count: u16| {
        if let Some(b) = Badge::from_name(name, ver) {
            let b = Badge {
                count,
                wire_ver: crate::intern::intern(wire),
                ..b
            };
            // unknown sets share a letter, so they are told apart by set id
            let same = |e: &Badge| {
                e.kind == b.kind
                    && (e.set == b.set || !matches!(b.kind, crate::BadgeKind::Other(_)))
            };
            if !out.iter().any(same) {
                out.push(b);
            }
        }
    };
    match v {
        Some(Value::String(s)) => {
            for part in s.split(',') {
                let (name, ver) = part.split_once('/').unwrap_or((part, ""));
                push(name.trim(), ver.trim().parse().unwrap_or(0), ver.trim(), 0);
            }
        }
        Some(Value::Array(arr)) => {
            for b in arr {
                if let Some(name) = b.get("name").and_then(Value::as_str) {
                    let (ver, wire) = match b.get("version") {
                        Some(Value::Number(n)) => (n.as_u64().unwrap_or(0), n.to_string()),
                        Some(Value::String(s)) => (s.parse().unwrap_or(0), s.clone()),
                        _ => (0, String::new()),
                    };
                    let count = b.get("count").and_then(Value::as_u64).unwrap_or(0);
                    push(
                        name,
                        ver.min(u16::MAX as u64) as u16,
                        &wire,
                        count.min(u16::MAX as u64) as u16,
                    );
                }
            }
        }
        _ => {}
    }
    out
}
