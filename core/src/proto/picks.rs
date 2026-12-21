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
    let (Some(id), false) = (id, channel.is_empty()) else {
        return Event::Ignore;
    };
    let emotes: Vec<Emote> = v
        .get("refs")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .take(MAX_REFS)
                .filter_map(|(name, r)| ref_pick(name, r))
                .collect()
        })
        .unwrap_or_default();
    if emotes.is_empty() {
        return Event::Ignore;
    }
    Event::Refs {
        platform,
        channel: channel.to_ascii_lowercase(),
        id,
        emotes,
    }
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
