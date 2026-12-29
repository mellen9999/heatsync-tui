//! the channels a chat tab holds, one rule for every app (the site's `shared/tab-legs.ts`, vendored as
//! `core/tests/tab-legs.vectors.json`). a tab has primary legs (its twitch, kick and youtube channel) and may carry
//! extra legs after them. a tab is at most 6 legs in all and at most 2 of them youtube. an extra is always asked for
//! by a person: it is never guessed, healed or judged. in a `/m/` link the extras follow the primaries as `t2:<login>`,
//! `k2:<slug>`, `y2:<id>`; a parser that only knows t, k and y skips the codes it does not know, so an older client
//! opens the same link as the tab's primaries.
//!
//! pure: the typed form of the rule (a tab's legs as they are held), no json. the vector runner turns the site's
//! synced entry into this form and back.

use crate::Platform;

pub const MAX_LEGS: usize = 6;
pub const MAX_YOUTUBE_LEGS: usize = 2;
/// the chat tabs a device holds open, as the extension and the desktop app: one number for what a restart reopens
/// and what a person may add by hand.
pub const MAX_OPEN_TABS: usize = 50;
/// the rooms one socket may sit in (the server's `roomsPerSocket`): a room past it is refused by name, not by chance.
pub const SOCKET_ROOMS: usize = 50;

/// the order the primaries sit in a tab.
const ORDER: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];

/// a tab as the rule reads it: the primary legs in twitch, kick, youtube order, then the extras as written.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub primary: [Option<&'a str>; 3],
    pub more: &'a [(Platform, String)],
}

/// one leg as the tab holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub platform: Platform,
    /// what two legs are compared by (`twitch:x_7`).
    pub key: String,
    /// the value as written, trimmed.
    pub value: String,
}

fn word(s: &str, max: usize, extra: &[u8]) -> bool {
    (1..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || extra.contains(&b))
}

fn channel_id(s: &str) -> bool {
    crate::ytname::channel_id(s)
}

/// the shapes a leg may take, per platform.
pub fn value_ok(platform: Platform, v: &str) -> bool {
    match platform {
        Platform::Twitch => word(v, 30, b""),
        Platform::Kick => word(v, 30, b"-"),
        Platform::Youtube => word(v.strip_prefix('@').unwrap_or(v), 100, b".-") || youtube_url(v),
    }
}

/// `https://[www.|m.]youtube.com/…` or `youtu.be/…`, one to 300 non-space characters after the host.
fn youtube_url(v: &str) -> bool {
    let Some(rest) = v
        .get(..8)
        .filter(|h| h.eq_ignore_ascii_case("https://"))
        .map(|_| &v[8..])
    else {
        return false;
    };
    let low = rest.to_ascii_lowercase();
    let low = low
        .strip_prefix("www.")
        .or_else(|| low.strip_prefix("m."))
        .unwrap_or(&low);
    let Some(path) = ["youtube.com/", "youtu.be/"]
        .iter()
        .find_map(|h| low.strip_prefix(h))
    else {
        return false;
    };
    (1..=300).contains(&path.encode_utf16().count()) && !path.contains(char::is_whitespace)
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// what a youtube leg points at, for telling two apart: the `@handle` lowercased, a channel id as it is (it is case
/// sensitive), anything else the url itself. a pasted handle, a bare handle, a `/@handle/live` url and a link's
/// `y:handle` are one channel.
pub fn yt_key(v: &str) -> String {
    let s = v.trim();
    if s.is_empty() {
        return String::new();
    }
    if channel_id(s) {
        return s.to_string();
    }
    for (at, _) in s.match_indices('@') {
        let h: String = s[at + 1..]
            .chars()
            .take_while(|c| name_char(*c) || *c == '.' || *c == '-')
            .collect();
        if !h.is_empty() {
            return format!("@{}", h.to_ascii_lowercase());
        }
    }
    for (at, _) in s.match_indices("/channel/") {
        let rest = &s[at + 9..];
        let id: String = rest.chars().take(24).collect();
        let next = rest.chars().nth(24);
        if channel_id(&id) && next.is_none_or(|c| !(name_char(c) || c == '-')) {
            return id;
        }
    }
    if s.chars().all(|c| name_char(c) || c == '.' || c == '-') {
        return format!("@{}", s.to_ascii_lowercase());
    }
    s.to_string()
}

/// `platform:normalized`, empty when there is nothing to compare.
pub fn leg_key(platform: Platform, value: &str) -> String {
    let norm = if platform == Platform::Youtube {
        yt_key(value)
    } else {
        value.trim().to_ascii_lowercase()
    };
    if norm.is_empty() {
        String::new()
    } else {
        format!("{}:{norm}", platform.id())
    }
}

/// every leg of a tab in order, and how many of them are primaries. an extra that repeats a primary or an earlier
/// extra, a value the platform does not allow and anything past the caps is left out.
pub fn legs(e: &Entry) -> (Vec<Leg>, usize) {
    let mut out: Vec<Leg> = Vec::new();
    let mut youtube = 0;
    let mut take = |out: &mut Vec<Leg>, platform: Platform, raw: &str| {
        let value = raw.trim();
        if out.len() >= MAX_LEGS || !value_ok(platform, value) {
            return;
        }
        let key = leg_key(platform, value);
        if out.iter().any(|l| l.key == key)
            || (platform == Platform::Youtube && youtube >= MAX_YOUTUBE_LEGS)
        {
            return;
        }
        if platform == Platform::Youtube {
            youtube += 1;
        }
        out.push(Leg {
            platform,
            key,
            value: value.to_string(),
        });
    };
    for (p, v) in ORDER.iter().zip(e.primary) {
        if let Some(v) = v {
            take(&mut out, *p, v);
        }
    }
    let primaries = out.len();
    for (p, v) in e.more {
        take(&mut out, *p, v);
    }
    (out, primaries)
}

/// the extra legs a tab keeps, as a writer sends them: logins lowercased, a youtube leg as written.
pub fn clean_more(e: &Entry) -> Vec<(Platform, String)> {
    let (all, primaries) = legs(e);
    all.into_iter()
        .skip(primaries)
        .map(|l| {
            let v = if l.platform == Platform::Youtube {
                l.value
            } else {
                l.value.to_ascii_lowercase()
            };
            (l.platform, v)
        })
        .collect()
}

/// can a tab holding `have` take one more leg on `platform`.
pub fn room_for(have: &[Platform], platform: Platform) -> bool {
    have.len() < MAX_LEGS
        && (platform != Platform::Youtube
            || have.iter().filter(|p| **p == Platform::Youtube).count() < MAX_YOUTUBE_LEGS)
}

// ---- the /m/ link form ----

/// the platform a link code names as an extra's (`t2`..`t9`), else None (`t`, `k`, `y` and the unknown are not).
pub fn extra_code_platform(code: &str) -> Option<Platform> {
    match code.as_bytes() {
        [b't', b'2'..=b'9'] => Some(Platform::Twitch),
        [b'k', b'2'..=b'9'] => Some(Platform::Kick),
        [b'y', b'2'..=b'9'] => Some(Platform::Youtube),
        _ => None,
    }
}

fn code_of(p: Platform) -> char {
    match p {
        Platform::Twitch => 't',
        Platform::Kick => 'k',
        Platform::Youtube => 'y',
    }
}

/// a leg's value as a link carries it: a login lowercased, a youtube handle bare and lowercased, a channel id exact.
/// empty when the link grammar cannot hold it.
pub fn link_value(platform: Platform, raw: &str) -> String {
    let s = raw.trim();
    let s = s.strip_prefix('@').unwrap_or(s);
    if platform != Platform::Youtube {
        let v = s.to_ascii_lowercase();
        let ok = (1..=30).contains(&v.len())
            && v.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        return if ok { v } else { String::new() };
    }
    if channel_id(s) {
        return s.to_string();
    }
    let v = s.to_ascii_lowercase();
    let ok = (1..=40).contains(&v.len())
        && v.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        });
    if ok {
        v
    } else {
        String::new()
    }
}

/// the `t2:x` segments for a tab's extra legs, in order; one the link cannot hold is left out. the digit counts
/// that platform's legs, 2 = its second.
pub fn extra_link_segments(e: &Entry) -> Vec<String> {
    let mut count = [1usize; 3];
    let mut segs = Vec::new();
    for (platform, value) in clean_more(e) {
        let source = if platform == Platform::Youtube {
            let k = yt_key(&value);
            k.strip_prefix('@')
                .map_or_else(|| k.clone(), str::to_string)
        } else {
            value
        };
        let value = link_value(platform, &source);
        if value.is_empty() {
            continue;
        }
        let slot = ORDER.iter().position(|p| *p == platform).unwrap_or(0);
        count[slot] += 1;
        segs.push(format!("{}{}:{value}", code_of(platform), count[slot]));
    }
    segs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caps_are_the_ones_written_down() {
        assert_eq!((MAX_LEGS, MAX_YOUTUBE_LEGS), (6, 2));
    }

    #[test]
    fn room_stops_at_six_legs_and_two_youtube() {
        use Platform::*;
        assert!(room_for(&[Twitch, Twitch, Kick], Twitch));
        assert!(!room_for(&[Twitch; 6], Twitch));
        assert!(room_for(&[Youtube, Twitch], Youtube));
        assert!(!room_for(&[Youtube, Youtube], Youtube));
        assert!(room_for(&[Youtube, Youtube], Kick));
    }

    #[test]
    fn a_pasted_handle_a_bare_handle_and_a_live_url_are_one_youtube_channel() {
        let k = leg_key(Platform::Youtube, "@LoFi");
        assert_eq!(k, "youtube:@lofi");
        assert_eq!(leg_key(Platform::Youtube, "lofi"), k);
        assert_eq!(
            leg_key(Platform::Youtube, "https://www.youtube.com/@lofi/live"),
            k
        );
    }

    #[test]
    fn the_codes_are_t_k_y_and_a_digit_two_to_nine() {
        assert_eq!(extra_code_platform("t2"), Some(Platform::Twitch));
        assert_eq!(extra_code_platform("y9"), Some(Platform::Youtube));
        for c in ["t", "t1", "t10", "q2", "T2", "", "k0"] {
            assert_eq!(extra_code_platform(c), None, "{c}");
        }
    }
}
