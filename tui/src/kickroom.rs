//! how long a kick room asks a chatter to have followed (its followers-only minimum), read once per room
//! from kick's public chatroom record (no login, no cookies), and only when kick has just turned a line
//! down for followers-only: a send that works, or any other refusal, never reads it.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use heatsync_core::kickwhy::Why;
use serde_json::Value;

use crate::http;

/// the longest a minimum is trusted before it is read again (a mod can change it).
const KEEP: Duration = Duration::from_secs(600);
/// rooms remembered; a bound, not a tuning.
const MAX_ROOMS: usize = 64;

type Seen = HashMap<String, (Instant, u64)>;
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// the minutes a room's followers-only mode asks for, from kick's chatroom record
/// (`followers_mode: {enabled, min_duration}`, minutes). off, zero or unreadable is none.
fn minimum(body: &str) -> Option<u64> {
    let v: Value = serde_json::from_str(body).ok()?;
    let m = v.get("followers_mode")?;
    if m.get("enabled")?.as_bool()? {
        m.get("min_duration")?.as_u64().filter(|n| *n > 0)
    } else {
        None
    }
}

fn cached(slug: &str) -> Option<u64> {
    let g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref()?
        .get(slug)
        .filter(|(at, _)| at.elapsed() < KEEP)
        .map(|(_, n)| *n)
}

fn remember(slug: &str, mins: u64) {
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() >= MAX_ROOMS {
        m.clear();
    }
    m.insert(slug.to_string(), (Instant::now(), mins));
}

/// the room's followers-only minimum in minutes, if kick names one: read once, then kept ten minutes.
pub fn follow_mins(slug: &str) -> Option<u64> {
    let slug = slug.to_lowercase();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if slug.is_empty() || slug.len() > 64 || !slug.chars().all(plain) {
        return None;
    }
    if let Some(n) = cached(&slug) {
        return Some(n);
    }
    let mut r = http::agent()
        .get(&format!("https://kick.com/api/v2/channels/{slug}/chatroom"))
        .call()
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    let body = r
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .ok()?;
    let n = minimum(&body)?;
    remember(&slug, n);
    Some(n)
}

/// what a kick refusal says: the rule's plain words, and for followers-only how long (`mins` is asked only then).
pub fn words(why: Why, slug: &str) -> String {
    words_with(why, || follow_mins(slug))
}

fn words_with(why: Why, mins: impl FnOnce() -> Option<u64>) -> String {
    match why {
        Why::Followers => why.text_follow(mins()),
        _ => why.text().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_minimum_is_the_followers_mode_minutes_while_it_is_on() {
        let on = |m: &str| {
            format!(
                r#"{{"id":1,"followers_mode":{m},"account_age":{{"enabled":true,"min_duration":60}}}}"#
            )
        };
        assert_eq!(
            minimum(&on(r#"{"enabled":true,"min_duration":6}"#)),
            Some(6)
        );
        assert_eq!(minimum(&on(r#"{"enabled":true,"min_duration":0}"#)), None);
        assert_eq!(minimum(&on(r#"{"enabled":false,"min_duration":6}"#)), None);
        assert_eq!(
            minimum(&on(r#"{"enabled":true,"min_duration":"six"}"#)),
            None
        );
        assert_eq!(minimum(&on(r#"{"enabled":true}"#)), None);
        for bad in ["", "<html>", "[]", r#"{"followers_mode":true}"#] {
            assert_eq!(minimum(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_record_is_read_only_for_followers_only() {
        let mut asked = 0;
        let said = words_with(Why::Followers, || {
            asked += 1;
            Some(6)
        });
        assert_eq!(
            said,
            "followers-only mode: you need to have followed for 6 minutes"
        );
        assert_eq!(asked, 1);
        for why in [Why::Banned, Why::Subs, Why::Slow, Why::Links, Why::Rate] {
            assert_eq!(words_with(why, || panic!("read for {why:?}")), why.text());
        }
        assert_eq!(words_with(Why::Followers, || None), Why::Followers.text());
    }

    #[test]
    fn a_room_is_remembered_and_a_bad_name_is_never_asked() {
        remember("room_a", 6);
        assert_eq!(cached("room_a"), Some(6));
        assert_eq!(cached("room_b"), None);
        assert_eq!(follow_mins("../x"), None);
        assert_eq!(follow_mins(""), None);
    }
}
