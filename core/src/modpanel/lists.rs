//! what the panel's list screens read out of the server's answers: blocked terms, unban requests,
//! chatters. pure. every string in an answer is somebody else's text: control characters are
//! blanked and long ones cut before they reach a screen, and an id is kept only if it is safe to
//! send back.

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
}

/// somebody else's text made safe to show: controls blanked, trimmed, cut at `max` characters.
pub fn tidy(s: &str, max: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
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
    s.chars().take(10).filter(|c| !c.is_control()).collect()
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
    })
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
    fn a_long_text_is_cut_and_the_automod_level_is_zero_to_four() {
        assert_eq!(tidy(&"x".repeat(500), SHOWN).chars().count(), SHOWN);
        assert_eq!(automod_level(&json!({"overall_level":3})), Some(3));
        assert_eq!(automod_level(&json!({"overall_level":0})), Some(0));
        assert_eq!(automod_level(&json!({"overall_level":9})), None);
        assert_eq!(automod_level(&json!({"overall_level":null})), None);
    }
}
