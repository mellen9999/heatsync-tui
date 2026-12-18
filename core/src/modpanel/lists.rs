//! what the panel's list screens read out of the server's answers: blocked terms, unban requests,
//! chatters. pure. every string in an answer is somebody else's text: it goes through the app's
//! sanitiser (controls, direction overrides, zero-width characters, accent piles) and long ones are cut before they reach a screen, and an id is kept only if it is safe to
//! send back.

use crate::sanitize;
use serde_json::Value;

/// the longest text one row keeps, in characters.
pub const SHOWN: usize = 200;
/// the longest a blocked term or a note may be (twitch: terms 2 to 500).
pub const TERM_MIN: usize = 2;
pub const TERM_MAX: usize = 500;
pub const NOTE_MAX: usize = 500;

/// one line of a list screen: what it acts on, what it says, and a dim word beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub text: String,
    pub meta: String,
}

/// a whole answer: its rows, and how many there are in all when the server says.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub rows: Vec<Row>,
    pub total: Option<u64>,
    /// the server kept only the first page.
    pub more: bool,
    /// the channel's number, when the read had to learn it (a held-message watch is asked by it).
    pub room: Option<String>,
    /// the live rows of the tools screen.
    pub tools: Option<Tools>,
    /// the first thing that went wrong while reading, when a list was read in more than one go.
    pub note: Option<String>,
}

/// what the tools screen shows live: shield mode and automod's level, `None` when a read failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    pub shield: Option<bool>,
    pub level: Option<Level>,
}

/// automod's strictness: one overall level, or set category by category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Overall(u8),
    ByCategory,
}

/// somebody else's text made safe to show: a control becomes a space (so two words stay two), then
/// the app's own sanitiser drops what bends or hides text (direction overrides, zero-width and
/// format characters, piles of stacked accents), then it is trimmed and cut at `max` characters.
pub fn tidy(s: &str, max: usize) -> String {
    let spaced: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    sanitize::clean(&spaced)
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// an id the server gave, kept only when nothing odd is in it (it goes back in a request).
pub fn id_of(v: &Value, key: &str) -> Option<String> {
    let id = v.get(key).and_then(Value::as_str)?;
    (!id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| id.to_string())
}

fn text(v: &Value, key: &str) -> String {
    tidy(v.get(key).and_then(Value::as_str).unwrap_or(""), SHOWN)
}

/// the day of an iso time (`2026-12-17T…` → `2026-12-17`).
fn day(v: &Value, key: &str) -> String {
    let s = v.get(key).and_then(Value::as_str).unwrap_or("");
    sanitize::clean(&s.chars().take(10).collect::<String>())
}

fn array<'a>(v: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    v.get(key).and_then(Value::as_array)
}

/// `GET blocked-terms` → `{terms:[{id,text,created_at}],truncated}`.
pub fn blocked(v: &Value) -> Option<Listing> {
    let rows = array(v, "terms")?
        .iter()
        .filter_map(|t| {
            Some(Row {
                id: id_of(t, "id")?,
                text: text(t, "text"),
                meta: day(t, "created_at"),
            })
        })
        .collect();
    Some(Listing {
        rows,
        total: None,
        more: v.get("truncated").and_then(Value::as_bool) == Some(true),
        ..Listing::default()
    })
}

/// `GET unban-requests` → `{requests:[{id,user_login,user_name,text,created_at}]}`.
pub fn unban(v: &Value) -> Option<Listing> {
    let rows = array(v, "requests")?
        .iter()
        .filter_map(|r| {
            let who = match text(r, "user_name") {
                n if n.is_empty() => text(r, "user_login"),
                n => n,
            };
            Some(Row {
                id: id_of(r, "id")?,
                text: format!("{who}: {}", text(r, "text")),
                meta: day(r, "created_at"),
            })
        })
        .collect();
    Some(Listing {
        rows,
        ..Listing::default()
    })
}

/// `GET chatters` → `{total,chatters:[{user_id,user_login,user_name}]}`.
pub fn chatters(v: &Value) -> Option<Listing> {
    let list = array(v, "chatters")?;
    let rows: Vec<Row> = list
        .iter()
        .filter_map(|c| {
            let login = text(c, "user_login");
            (!login.is_empty()).then(|| Row {
                id: id_of(c, "user_id").unwrap_or_default(),
                text: login,
                meta: String::new(),
            })
        })
        .collect();
    let total = v.get("total").and_then(Value::as_u64);
    Some(Listing {
        more: total.is_some_and(|t| t as usize > rows.len()),
        rows,
        total,
        ..Listing::default()
    })
}

/// one held message, as a list row and the login of the room it is held in. both the watch's
/// backfill (`pending`) and an `automod:hold` frame carry this shape.
pub fn held_row(v: &Value) -> Option<(String, Row)> {
    let room = text(v, "broadcasterLogin").to_lowercase();
    let who = match text(v, "senderName") {
        n if n.is_empty() => text(v, "senderLogin"),
        n => n,
    };
    let why = match (text(v, "category"), v.get("level").and_then(Value::as_u64)) {
        (c, Some(l)) if !c.is_empty() => format!("{c} {l}"),
        (c, None) if !c.is_empty() => c,
        _ => text(v, "reason"),
    };
    Some((
        room,
        Row {
            id: id_of(v, "msgId")?,
            text: format!("{who}: {}", text(v, "text")),
            meta: tidy(&why, 40),
        },
    ))
}

/// `POST automod-watch` → `{ok, pending:[…held…]}`, newest first.
pub fn held(v: &Value) -> Option<Listing> {
    let rows = array(v, "pending")?
        .iter()
        .filter_map(|h| held_row(h).map(|(_, r)| r))
        .collect();
    Some(Listing {
        rows,
        ..Listing::default()
    })
}

/// the channel's number from `GET automod-settings` (twitch names it `broadcaster_id`).
pub fn room_id(v: &Value) -> Option<String> {
    id_of(v, "broadcaster_id")
}

/// `GET shield` → `{is_active}`; `None` when the answer does not say (never read as off).
pub fn shield_on(v: &Value) -> Option<bool> {
    v.get("is_active").and_then(Value::as_bool)
}

/// the level of twitch's automod from `GET automod-settings`: the overall level when one is set,
/// `None` when the categories are set one by one (or the answer does not say).
pub fn automod_level(v: &Value) -> Option<u8> {
    v.get("overall_level")
        .and_then(Value::as_u64)
        .filter(|n| *n <= 4)
        .map(|n| n as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blocked_terms_keep_their_id_and_text_and_say_when_cut() {
        let l = blocked(&json!({"terms":[
            {"id":"a-1","text":"bad\nword","created_at":"2026-12-17T10:00:00Z"},
            {"id":"../x","text":"hostile id"},
            {"text":"no id"}],"truncated":true}))
        .unwrap();
        assert_eq!(
            l.rows,
            [Row {
                id: "a-1".into(),
                text: "bad word".into(),
                meta: "2026-12-17".into()
            }]
        );
        assert!(l.more);
        assert!(blocked(&json!({"terms":"nope"})).is_none());
        assert!(blocked(&json!({})).is_none());
    }

    #[test]
    fn unban_requests_name_the_person_and_their_plea() {
        let l = unban(&json!({"requests":[
            {"id":"r1","user_login":"bob","user_name":"Bob","text":"sorry\u{7}!","created_at":"2026-12-16T01:02:03Z"},
            {"id":"r2","user_login":"amy","text":"please"}]}))
        .unwrap();
        assert_eq!(l.rows[0].text, "Bob: sorry !");
        assert_eq!(l.rows[0].meta, "2026-12-16");
        assert_eq!(l.rows[1].text, "amy: please");
        assert_eq!(l.rows.len(), 2);
    }

    #[test]
    fn chatters_show_logins_and_flag_a_cut_list() {
        let l = chatters(&json!({"total":3,"chatters":[
            {"user_id":"1","user_login":"a"},{"user_id":"2","user_login":"b"}]}))
        .unwrap();
        assert_eq!((l.rows.len(), l.total, l.more), (2, Some(3), true));
        let all =
            chatters(&json!({"total":1,"chatters":[{"user_id":"1","user_login":"a"}]})).unwrap();
        assert!(!all.more);
    }

    #[test]
    fn a_held_message_says_who_what_and_why_and_a_hostile_id_is_dropped() {
        let h = |id: &str| {
            json!({"broadcasterLogin":"Room","msgId":id,"senderLogin":"bob","senderName":"Bob",
            "text":"bad\u{7}word","category":"swearing","level":3,"reason":"automod"})
        };
        let (room, row) = held_row(&h("m-1")).unwrap();
        assert_eq!(room, "room");
        assert_eq!(
            row,
            Row {
                id: "m-1".into(),
                text: "Bob: bad word".into(),
                meta: "swearing 3".into()
            }
        );
        assert!(held_row(&h("../x")).is_none());
        let l = held(&json!({"ok":true,"pending":[h("a"), h("../b"), h("c")]})).unwrap();
        assert_eq!(l.rows.len(), 2);
        assert!(held(&json!({"ok":true})).is_none());
        // no category: the reason stands in
        let (_, r) =
            held_row(&json!({"msgId":"z","senderLogin":"amy","text":"x","reason":"blocked term"}))
                .unwrap();
        assert_eq!(
            (r.text.as_str(), r.meta.as_str()),
            ("amy: x", "blocked term")
        );
        assert_eq!(
            room_id(&json!({"broadcaster_id":"123"})),
            Some("123".into())
        );
        assert_eq!(room_id(&json!({"broadcaster_id":"1 2"})), None);
    }

    #[test]
    fn the_shield_answer_is_never_guessed() {
        assert_eq!(shield_on(&json!({"is_active":true})), Some(true));
        assert_eq!(shield_on(&json!({"is_active":false})), Some(false));
        assert_eq!(shield_on(&json!({"is_active":"yes"})), None);
        assert_eq!(shield_on(&json!({})), None);
    }

    #[test]
    fn a_long_text_is_cut_and_the_automod_level_is_zero_to_four() {
        assert_eq!(tidy(&"x".repeat(500), SHOWN).chars().count(), SHOWN);
        assert_eq!(automod_level(&json!({"overall_level":3})), Some(3));
        assert_eq!(automod_level(&json!({"overall_level":0})), Some(0));
        assert_eq!(automod_level(&json!({"overall_level":9})), None);
        assert_eq!(automod_level(&json!({"overall_level":null})), None);
    }
}
