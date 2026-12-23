//! a sender's picks, told to the room while their line is on its way: `chat:refs` (the picks a heatsync
//! send was filed with, keyed by the line's message id) and `emote:broadcast` (one word → picture of a
//! signed-in sender, keyed by who said it). every picture is checked before it can be fetched: a
//! third-party emote's address is made here from its provider and id (what the frame says of the address
//! is never fetched), heatsync's own pictures must be on heatsync's host, and a flagged or taken-down
//! pick is a plain word (the same rule every pick has, see `refs_from`).

use super::line::{field, platform_or_twitch, MAX_REFS};
use super::Event;
use crate::catalog::{address, clean_name};
use crate::emote::{self, Emote};
use serde_json::Value;

/// `chat:refs` {platform, channel, messageId, refs: {word: {p, id, url?, z?, a?, gone?, cw_cats?}}}.
pub(super) fn refs_event(v: &Value) -> Event {
    let platform = match v.get("platform").and_then(Value::as_str) {
        Some(p @ ("twitch" | "kick" | "youtube")) => platform_or_twitch(p),
        _ => return Event::Ignore,
    };
    let channel = field(v, "channel");
    let id = v
        .get("messageId")
        .and_then(Value::as_str)
        .filter(|i| !i.is_empty() && i.len() <= 128 && !i.chars().any(char::is_control))
        .map(str::to_string);
    if channel.is_empty() {
        return Event::Ignore;
    }
    let emotes = picks_of(v);
    if emotes.is_empty() {
        return Event::Ignore;
    }
    let Some(id) = id else {
        // told ahead of its line: no message id yet, the sender's login and the hash of the exact text name it
        let user = field(v, "user").to_ascii_lowercase();
        let th = field(v, "th");
        return if !user.is_empty() && user.len() <= 64 && pending_key_ok(&th) {
            Event::PendingRefs {
                platform,
                channel: channel.trim_start_matches('#').to_ascii_lowercase(),
                user,
                th,
                emotes,
            }
        } else {
            Event::Ignore
        };
    };
    Event::Refs {
        platform,
        channel: channel.to_ascii_lowercase(),
        id,
        emotes,
    }
}

/// the picks of a `chat:refs` frame, each made from its provider and id.
fn picks_of(v: &Value) -> Vec<Emote> {
    v.get("refs")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .take(MAX_REFS)
                .filter_map(|(name, r)| ref_pick(name, r))
                .collect()
        })
        .unwrap_or_default()
}

/// the key a line's exact text is told under before the line is sent (the site's shared/pending-refs-key.ts, the
/// same vectors): FNV-1a over the UTF-16 units, joined to their count: `7.1f225w9` for "KEKW gm".
pub fn pending_text_key(text: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    let mut n = 0usize;
    for u in text.encode_utf16() {
        h ^= u32::from(u);
        h = h.wrapping_mul(0x0100_0193);
        n += 1;
    }
    let mut digits = Vec::new();
    let mut x = h;
    if x == 0 {
        digits.push(b'0');
    }
    while x > 0 {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(x % 36) as usize]);
        x /= 36;
    }
    digits.reverse();
    format!("{n}.{}", String::from_utf8_lossy(&digits))
}

/// the keys a line's text may have been told under: as it reads, and as typed (twitch puts "@parent " before a reply).
pub fn pending_keys_of(text: &str) -> Vec<String> {
    let mut keys = vec![pending_text_key(text)];
    if let Some(sp) = text
        .strip_prefix('@')
        .and(text.find(' '))
        .filter(|sp| *sp > 1)
    {
        keys.push(pending_text_key(&text[sp + 1..]));
    }
    keys
}

/// a told hash is what `pending_text_key` makes: a count, a dot, base 36.
fn pending_key_ok(th: &str) -> bool {
    let Some((n, h)) = th.split_once('.') else {
        return false;
    };
    (1..=3).contains(&n.len())
        && n.bytes().all(|b| b.is_ascii_digit())
        && (1..=8).contains(&h.len())
        && h.bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

/// `chat:gif` {platform: twitch, channel, messageId, gifs: [{text, url}]}: the pictures of a gif-keyboard line,
/// whose text is only a caption. each is checked as the site checks it (`gif::one`) before it can be fetched.
pub(super) fn gif_event(v: &Value) -> Event {
    let channel = field(v, "channel");
    let id = v
        .get("messageId")
        .and_then(Value::as_str)
        .filter(|i| !i.is_empty() && i.len() <= 128 && !i.chars().any(char::is_control));
    let gifs = crate::gif::list(v.get("gifs"));
    match (v.get("platform").and_then(Value::as_str), id) {
        (Some("twitch"), Some(id)) if !channel.is_empty() && !gifs.is_empty() => Event::Gifs {
            channel: channel.trim_start_matches('#').to_ascii_lowercase(),
            id: id.to_string(),
            gifs,
        },
        _ => Event::Ignore,
    }
}

/// one ref of a `chat:refs` frame as the sender's pick for its word.
fn ref_pick(name: &str, r: &Value) -> Option<Emote> {
    if !clean_name(name) {
        return None;
    }
    // taken down, or flagged (this terminal draws no flagged picture): the word stays a word
    if r.get("gone").and_then(Value::as_bool) == Some(true) || crate::cw::flagged(r) {
        return Emote::gone(name);
    }
    let p = r.get("p").and_then(Value::as_str)?;
    let id = r.get("id").and_then(Value::as_str).unwrap_or("");
    let given = r.get("url").and_then(Value::as_str).unwrap_or("");
    let url = match p {
        "7tv" | "bttv" | "ffz" => address(p, id, given)?,
        "hs" | "heatsync" => heatsync_url(given)?,
        _ => return None,
    };
    let mut e = emote::msg_ref(
        name,
        &url,
        p,
        r.get("z").and_then(Value::as_bool) == Some(true),
    )?;
    e.id = id.chars().take(64).collect();
    e.animated = r.get("a").and_then(Value::as_bool) == Some(true);
    e.kind = emote::RefKind::Pick;
    Some(e)
}

/// `emote:broadcast` {username, emoteName, emoteData: {url, provider?, animated?, nsfw?, cw_cats?}}: the
/// word this person's line used and the picture it is. nothing for a flagged picture or an address that
/// is not one of the emote hosts.
pub(super) fn broadcast_event(v: &Value) -> Event {
    let login = field(v, "username").to_ascii_lowercase();
    let name = v.get("emoteName").and_then(Value::as_str).unwrap_or("");
    let Some(data) = v.get("emoteData").filter(|d| d.is_object()) else {
        return Event::Ignore;
    };
    let plain = !login.is_empty()
        && login.len() <= 64
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-');
    let url = data.get("url").and_then(Value::as_str).unwrap_or("");
    if !plain || !clean_name(name) || crate::cw::flagged(data) || !emote_host(url) {
        return Event::Ignore;
    }
    let provider = data
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("heatsync");
    let zero = ["zeroWidth", "zero_width"]
        .iter()
        .any(|k| data.get(k).and_then(Value::as_bool) == Some(true));
    let Some(mut pick) = emote::msg_ref(name, url, provider, zero) else {
        return Event::Ignore;
    };
    pick.animated = data.get("animated").and_then(Value::as_bool) == Some(true);
    pick.kind = emote::RefKind::Pick;
    Event::SenderPick { login, pick }
}

/// the host of an `https://` address, when it is a bare host (no user, port, or odd bytes).
fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    (!host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
    .then_some(host)
}

/// an address on heatsync's own host: where its uploads are served.
fn heatsync_url(url: &str) -> Option<String> {
    let h = host_of(url)?.to_ascii_lowercase();
    (url.len() <= 512 && (h == "heatsync.org" || h.ends_with(".heatsync.org")))
        .then(|| url.to_string())
}

/// an address on a host emote pictures are served from: the three emote services, heatsync's own
/// hosts (uploads and the mirror), twitch's and kick's. a picture is only ever fetched from one of
/// them, whoever's frame or set names it.
pub(crate) fn emote_host(url: &str) -> bool {
    if url.len() > 512 {
        return false;
    }
    let Some(h) = host_of(url) else { return false };
    let h = h.to_ascii_lowercase();
    [
        "7tv.app",
        "betterttv.net",
        "frankerfacez.com",
        "heatsync.org",
    ]
    .iter()
    .any(|d| h == *d || h.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
        || matches!(h.as_str(), "static-cdn.jtvnw.net" | "files.kick.com")
}
