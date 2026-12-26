//! the emotes twitch itself lets this person use in a room: their sub emotes, the follower emotes of
//! the room's streamer, twitch's own. they are the law's native list for the room: offered when a word
//! is typed, and sent as plain text (twitch draws them). two doors bring them: twitch's own answer to the
//! terminal's twitch login (`from_helix`), or the heatsync account's (`from_account`). both are hostile
//! json: names are chat words, every address is a plain https link, sizes and pages are bounded.

use std::collections::HashSet;

use serde_json::Value;

use crate::emote::{msg_ref, Emote, RefKind};

/// the most emotes kept for a room, whatever the answers hold.
pub const MAX: usize = 5000;
/// the most pages of twitch's answer read for a room.
pub const MAX_PAGES: usize = 40;
const MAX_ID: usize = 64;

/// twitch's picture of an emote id, as the chat lines draw theirs: the dark 2x still.
fn twitch_url(id: &str) -> Option<String> {
    let ok = !id.is_empty()
        && id.len() <= MAX_ID
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0"))
}

fn row(name: &str, url: &str, provider: &str, id: &str) -> Option<Emote> {
    let mut e = msg_ref(name, url, provider, false)?;
    e.id = id
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_ID)
        .collect();
    e.kind = RefKind::default();
    Some(e)
}

/// one page of twitch's "get user emotes" (`data[].{id,name}`), and the cursor of the next page when it
/// names one. only the id and the word are read: the picture is twitch's address for the id.
pub fn from_helix(v: &Value) -> (Vec<Emote>, Option<String>) {
    let list = v
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let s = |k: &str| r.get(k).and_then(Value::as_str);
            let (id, name) = (s("id")?, s("name")?);
            row(name, &twitch_url(id)?, "twitch", id)
        })
        .collect();
    let cursor = v
        .get("pagination")
        .and_then(|p| p.get("cursor"))
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty() && c.len() <= 512)
        .filter(|c| {
            c.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "-_=+/.".contains(ch))
        })
        .map(str::to_string);
    (list, cursor)
}

/// the account's answer: `{subscriptionEmotes: [{custom_name, url, source, source_id, …}]}`.
pub fn from_account(v: &Value) -> Vec<Emote> {
    v.get("subscriptionEmotes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX)
        .filter_map(|r| {
            let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("");
            let id = s("source_id");
            let provider = if s("source").is_empty() {
                "twitch"
            } else {
                s("source")
            };
            // a row with no address of its own is twitch's picture of its id
            let url = if s("url").is_empty() {
                twitch_url(id)?
            } else {
                s("url").to_string()
            };
            row(s("custom_name"), &url, &provider.to_lowercase(), id)
        })
        .collect()
}

/// pages joined: one emote per name (the first), at most [`MAX`].
pub fn joined(lists: impl IntoIterator<Item = Vec<Emote>>) -> Vec<Emote> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for e in lists.into_iter().flatten() {
        if out.len() >= MAX {
            break;
        }
        if seen.insert(e.name.clone()) {
            out.push(e);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_helix_page_gives_words_drawn_from_twitchs_cdn_and_the_next_cursor() {
        let v = json!({"data": [
            {"id": "emotesv2_abc", "name": "catJAM", "emote_type": "subscriptions"},
            {"id": "25", "name": "Kappa", "emote_type": "globals"},
            {"id": "9", "name": "has space"},
            {"id": "../x", "name": "evil"},
            {"name": "noid"}
        ], "pagination": {"cursor": "eyJiIjpudWxsfQ"}});
        let (got, next) = from_helix(&v);
        let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["catJAM", "Kappa"]);
        assert_eq!(
            got[0].url,
            "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_abc/default/dark/2.0"
        );
        assert_eq!(
            (got[0].provider.as_str(), got[0].id.as_str()),
            ("twitch", "emotesv2_abc")
        );
        assert_eq!(got[0].kind, RefKind::default());
        assert_eq!(next.as_deref(), Some("eyJiIjpudWxsfQ"));
        // a last page has no cursor; a hostile cursor is not followed
        assert_eq!(from_helix(&json!({"data": [], "pagination": {}})).1, None);
        let bad = json!({"pagination": {"cursor": "a&user_id=1"}});
        assert_eq!(from_helix(&bad).1, None);
    }

    #[test]
    fn the_accounts_rows_are_read_by_their_own_words() {
        let v = json!({"subscriptionEmotes": [
            {"custom_name": "xstL", "url": "https://static-cdn.jtvnw.net/emoticons/v2/77/default/dark/2.0",
             "width": 56, "height": 56, "source": "twitch", "source_id": "77"},
            {"custom_name": "noaddr", "source": "twitch", "source_id": "78"},
            {"custom_name": "http", "url": "http://x/y.png", "source": "twitch", "source_id": "1"},
            {"custom_name": "two words", "url": "https://x/y.png"}
        ]});
        let got = from_account(&v);
        let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["xstL", "noaddr"]);
        assert!(got[1].url.ends_with("/78/default/dark/2.0"));
        assert!(from_account(&json!({})).is_empty());
        assert!(from_account(&json!({"subscriptionEmotes": "x"})).is_empty());
    }

    #[test]
    fn joined_pages_keep_one_emote_a_name() {
        let a =
            from_helix(&json!({"data": [{"id": "1", "name": "A"}, {"id": "2", "name": "B"}]})).0;
        let b =
            from_helix(&json!({"data": [{"id": "3", "name": "A"}, {"id": "4", "name": "C"}]})).0;
        let got = joined([a, b]);
        let ids: Vec<&str> = got.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "4"]);
    }
}
