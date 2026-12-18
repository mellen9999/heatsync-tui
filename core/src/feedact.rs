//! what a person does to a heatsync feed post from the terminal: upvote it, react to it, save it,
//! report it. the routes, bodies and answers are one place so the app and its tests agree.
//! every post is named by its base36 id, which goes into a path: only its own shape is let through.

use serde_json::{json, Map, Value};

/// the reasons the report route takes, in the order the site lists them.
pub const REASONS: [&str; 7] = [
    "spam",
    "harassment",
    "csam",
    "ncii",
    "impersonation",
    "doxxing",
    "other",
];

/// the most words a report's details may carry (the route's own limit).
const DETAILS_MAX: usize = 500;

/// a post id as the routes take it: 1-32 of letters, digits, `_` and `-`.
pub fn post_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// a post id a quote may name (the route's own shape, stricter than the id of a path: letters and digits, 16 at most).
pub fn quote_id(id: &str) -> bool {
    (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// the reason word as the route spells it (typed in any case), or none.
pub fn reason(word: &str) -> Option<&'static str> {
    let w = word.to_lowercase();
    REASONS.iter().copied().find(|r| *r == w)
}

pub fn vote_path(id: &str) -> String {
    format!("/api/cli/messages/{id}/vote")
}

pub fn react_path(id: &str) -> String {
    format!("/api/cli/messages/{id}/react")
}

pub fn unreact_path(id: &str, emote_id: u64) -> String {
    format!("/api/cli/messages/{id}/react/{emote_id}")
}

pub fn bookmark_path(id: &str) -> String {
    format!("/api/cli/bookmarks/{id}")
}

pub const REPORT_PATH: &str = "/api/cli/report";

/// the one vote the route knows: an upvote.
pub fn vote_body() -> Value {
    json!({"vote_type": 1})
}

pub fn react_body(emote_id: u64) -> Value {
    json!({"emote_id": emote_id})
}

/// a report of a feed post; details only when there are some, control characters out, cut at the limit.
pub fn report_body(id: &str, reason: &str, details: &str) -> Value {
    report_body_of("message", id, reason, details)
}

/// a report of a person (their heatsync user id): the same route, the same reasons.
pub fn report_user_body(id: &str, reason: &str, details: &str) -> Value {
    report_body_of("user", id, reason, details)
}

fn report_body_of(kind: &str, id: &str, reason: &str, details: &str) -> Value {
    let mut b = Map::new();
    b.insert("content_id".into(), id.into());
    b.insert("content_type".into(), kind.into());
    b.insert("reason".into(), reason.into());
    let d: String = details
        .chars()
        .filter(|c| !c.is_control())
        .take(DETAILS_MAX)
        .collect();
    let d = d.trim();
    if !d.is_empty() {
        b.insert("details".into(), d.into());
    }
    Value::Object(b)
}

/// the vote route toggles: did the answer put a vote on (true), or take it off.
pub fn voted(v: &Value) -> bool {
    v.get("action").and_then(Value::as_str) != Some("removed")
}

/// the react route: false = the reaction was already there (the caller then takes it back).
pub fn reaction_added(v: &Value) -> bool {
    v.get("added").and_then(Value::as_bool).unwrap_or(true)
}

/// the saved list's answer: is the post saved now.
pub fn saved(v: &Value) -> bool {
    v.get("bookmarked")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// the report route answers 200 either way: true = this account had reported it already.
pub fn already_reported(v: &Value) -> bool {
    v.get("message").and_then(Value::as_str) == Some("Already reported")
}

/// the id of the inventory emote called `name` (exact), as the react route wants it. the list's rows
/// say it as `emote_id`; a row that does not has none and cannot be reacted with.
pub fn inventory_emote_id(rows: &Value, name: &str) -> Option<u64> {
    rows.get("emotes")?.as_array()?.iter().find_map(|r| {
        let n = r
            .get("custom_name")
            .and_then(Value::as_str)
            .or_else(|| r.get("name").and_then(Value::as_str))?;
        (n == name)
            .then(|| r.get("emote_id").and_then(Value::as_u64))
            .flatten()
            .filter(|id| *id > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_id_goes_into_a_path() {
        for ok in ["a", "k3x9", "A_b-1", &"z".repeat(32)] {
            assert!(post_id(ok), "{ok}");
        }
        for bad in ["", "a/b", "../x", "a b", "a?b", "é", &"z".repeat(33)] {
            assert!(!post_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_quote_names_a_post_by_letters_and_digits_alone() {
        assert!(quote_id("k3x9"));
        assert!(quote_id(&"a".repeat(16)));
        for bad in ["", "a_b", "a-b", "a/b", &"a".repeat(17)] {
            assert!(!quote_id(bad), "{bad}");
        }
    }

    #[test]
    fn reasons_are_the_routes_words_in_any_case() {
        assert_eq!(reason("Spam"), Some("spam"));
        assert_eq!(reason("doxxing"), Some("doxxing"));
        assert_eq!(reason("rude"), None);
        assert_eq!(REASONS.len(), 7);
    }

    #[test]
    fn a_report_of_a_person_names_their_id_and_says_user() {
        assert_eq!(
            report_user_body("u1", "harassment", "  keeps\u{7} at it "),
            json!({"content_id": "u1", "content_type": "user", "reason": "harassment", "details": "keeps at it"})
        );
        assert_eq!(report_user_body("u1", "spam", "")["content_type"], "user");
        assert_eq!(report_body("k3", "spam", "")["content_type"], "message");
    }

    #[test]
    fn a_report_names_the_post_the_reason_and_details_only_when_given() {
        assert_eq!(
            report_body("k3", "spam", ""),
            json!({"content_id": "k3", "content_type": "message", "reason": "spam"})
        );
        let b = report_body("k3", "other", "  it\u{7}s bad ");
        assert_eq!(b["details"], "its bad");
        let long = "x".repeat(900);
        assert_eq!(
            report_body("k3", "other", &long)["details"]
                .as_str()
                .unwrap()
                .len(),
            500
        );
    }

    #[test]
    fn the_answers_are_read_the_way_the_routes_spell_them() {
        assert!(voted(&json!({"action": "added", "upvotes": 4})));
        assert!(!voted(&json!({"action": "removed", "upvotes": 3})));
        assert!(!reaction_added(&json!({"added": false})));
        assert!(reaction_added(&json!({"added": true})));
        assert!(!saved(&json!({"bookmarked": false, "total_bookmarks": 2})));
        assert!(saved(&json!({"bookmarked": true})));
        assert!(already_reported(
            &json!({"success": true, "message": "Already reported"})
        ));
        assert!(!already_reported(&json!({"success": true})));
    }

    #[test]
    fn an_emote_is_found_by_its_exact_name_and_needs_its_id() {
        let rows = json!({"emotes": [
            {"custom_name": "Pog", "emote_id": 12},
            {"custom_name": "pog", "emote_id": 13},
            {"custom_name": "NoId"},
        ]});
        assert_eq!(inventory_emote_id(&rows, "Pog"), Some(12));
        assert_eq!(inventory_emote_id(&rows, "pog"), Some(13));
        assert_eq!(inventory_emote_id(&rows, "NoId"), None);
        assert_eq!(inventory_emote_id(&rows, "Gone"), None);
    }
}
