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

/// the tags you follow.
pub const TAGS_PATH: &str = "/api/cli/tags/following";

/// follow (POST) or unfollow (DELETE) one tag; `tag` is a `tag_name` (the route lowercases it, a path
/// is no place for anything else).
pub fn tag_follow_path(tag: &str) -> String {
    format!("/api/cli/tags/{tag}/follow")
}

/// a tag as the route takes it: a leading `#` dropped, lowercase, a letter then 1 to 29 of letters,
/// digits and `_`.
pub fn tag_name(word: &str) -> Option<String> {
    let t = word.trim().trim_start_matches('#').to_ascii_lowercase();
    let mut b = t.bytes();
    let ok = (2..=30).contains(&t.len())
        && b.next().is_some_and(|c| c.is_ascii_lowercase())
        && b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
    ok.then_some(t)
}

/// the `#tags` of a post's text, the way the site saves them (shared/message-tags.ts): links are cut
/// out first, a `#` right after a letter, digit, `_` or `/` starts none, a tag is a letter and 1 to 29
/// of letters, digits and `_` that no other letter follows. lowercase, each once, in order.
pub fn post_tags(text: &str) -> Vec<String> {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = ["https://", "http://"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()
    {
        plain.push_str(&rest[..at]);
        let end = rest[at..]
            .find(char::is_whitespace)
            .map_or(rest.len(), |e| at + e);
        rest = &rest[end..];
    }
    plain.push_str(rest);
    let chars: Vec<char> = plain.chars().collect();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out: Vec<String> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        if *c != '#' || (i > 0 && (word(chars[i - 1]) || chars[i - 1] == '/')) {
            continue;
        }
        let run: Vec<char> = chars[i + 1..]
            .iter()
            .copied()
            .take_while(|c| word(*c))
            .collect();
        if !run.first().is_some_and(char::is_ascii_alphabetic) {
            continue;
        }
        // the longest name (2 to 30) that no letter follows; a name the cap cut short is followed by
        // a word character, so it only stands when that one is a digit or `_`
        let top = run.len().min(30);
        let after = |n: usize| chars.get(i + 1 + n).copied();
        let name = (2..=top)
            .rev()
            .find(|n| !after(*n).is_some_and(char::is_alphabetic));
        if let Some(n) = name {
            let t: String = run[..n].iter().collect::<String>().to_ascii_lowercase();
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// the followed tags the list route answered: name and post count, in its order (newest follow first).
pub fn tags_listed(v: &Value) -> Vec<(String, u64)> {
    v.get("tags")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    let n = t.get("name")?.as_str().and_then(tag_name)?;
                    Some((n, t.get("post_count").and_then(Value::as_u64).unwrap_or(0)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// the tag route's own 404 for a tag nobody has used (an older server's missing route says something else).
pub fn tag_unknown(v: &Value) -> bool {
    v.get("error").and_then(Value::as_str) == Some("Tag not found")
}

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

/// your own post's route: PATCH edits it, DELETE takes it back.
pub fn own_path(id: &str) -> String {
    format!("/api/cli/messages/{id}")
}

/// can your post still be edited, and for how long.
pub fn can_edit_path(id: &str) -> String {
    format!("/api/cli/messages/{id}/can-edit")
}

/// the most an edited post may say (the edit route's own limit, in characters).
pub const POST_MAX: usize = 500;

/// an edit's body: the post's new words, control characters out.
pub fn edit_body(text: &str) -> Value {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    json!({"content": t.trim()})
}

/// what the can-edit route said.
#[derive(Debug, PartialEq, Eq)]
pub enum CanEdit {
    /// yes, for this many seconds more.
    Left(u64),
    /// the post is someone else's.
    NotYours,
    /// the ten minutes are over.
    Over,
}

pub fn can_edit(v: &Value) -> CanEdit {
    if v.get("can_edit").and_then(Value::as_bool) == Some(true) {
        let ms = v
            .get("time_remaining_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        return CanEdit::Left(ms.div_ceil(1000));
    }
    match v.get("reason").and_then(Value::as_str) {
        Some("not_owner") => CanEdit::NotYours,
        _ => CanEdit::Over,
    }
}

/// the time an edit has left, as `m:ss`.
pub fn left(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// the edit and delete routes' own refusals, as the key of their words; `None` for anything else (a
/// missing permission or a dead login carries an `error_code` and is said the usual way).
pub fn own_refusal(status: u16, v: &Value) -> Option<&'static str> {
    if v.get("error_code").is_some() || v.get("relink_required").is_some() {
        return None;
    }
    let err = v.get("error").and_then(Value::as_str).unwrap_or("");
    match status {
        403 if err.contains("window") => Some("feedact.edit_late"),
        403 if err.contains("your own") => Some("feedact.not_yours"),
        403 if err.contains("removed") => Some("feedact.post_gone"),
        404 | 410 => Some("feedact.post_gone"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_goes_to_the_cli_routes_the_server_has() {
        assert_eq!(vote_path("k3x"), "/api/cli/messages/k3x/vote");
        assert_eq!(react_path("k3x"), "/api/cli/messages/k3x/react");
        assert_eq!(unreact_path("k3x", 42), "/api/cli/messages/k3x/react/42");
        assert_eq!(bookmark_path("k3x"), "/api/cli/bookmarks/k3x");
        assert_eq!(tag_follow_path("linux"), "/api/cli/tags/linux/follow");
        assert_eq!(REPORT_PATH, "/api/cli/report");
        assert_eq!(TAGS_PATH, "/api/cli/tags/following");
        // the bodies: one vote the route knows, a reaction by its emote id
        assert_eq!(vote_body(), json!({"vote_type": 1}));
        assert_eq!(react_body(42), json!({"emote_id": 42}));
        // a path is only ever built from an id the shape check let through
        for id in ["k3x", "A_b-1"] {
            assert!(post_id(id) && vote_path(id).starts_with("/api/cli/messages/"));
        }
    }

    #[test]
    fn a_tag_is_read_the_way_the_site_saves_it() {
        let t = |s: &str| post_tags(s);
        assert_eq!(
            t("love #Linux and #rust_lang #linux"),
            ["linux", "rust_lang"]
        );
        // mid-token, mid-link, one letter, a digit first, a unicode letter after: none
        assert!(t("a#b x#yz https://x.y/#anchor #a #1ab #café").is_empty());
        assert_eq!(t("end #tag."), ["tag"]);
        assert_eq!(t("#ab1é"), ["ab"]);
        // 30 characters is the longest; a longer word of letters is no tag at all
        assert_eq!(t(&format!("#{}", "a".repeat(30))), ["a".repeat(30)]);
        assert!(t(&format!("#{}", "a".repeat(31))).is_empty());
        assert_eq!(t("see http://a.b/c #ok"), ["ok"]);
    }

    #[test]
    fn a_typed_tag_is_checked_before_it_goes_into_a_path() {
        assert_eq!(tag_name("#Linux").as_deref(), Some("linux"));
        assert_eq!(tag_name(" rust_2 ").as_deref(), Some("rust_2"));
        for bad in [
            "",
            "#",
            "a",
            "1ab",
            "a/b",
            "a b",
            "../x",
            "é",
            &"z".repeat(31),
        ] {
            assert_eq!(tag_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_followed_list_reads_name_and_count() {
        let v = serde_json::json!({"tags": [{"name": "linux", "post_count": 12}, {"name": "../x"}, {"name": "a_b"}]});
        assert_eq!(tags_listed(&v), [("linux".into(), 12), ("a_b".into(), 0)]);
        assert!(tags_listed(&serde_json::json!({})).is_empty());
        assert!(tag_unknown(&serde_json::json!({"error": "Tag not found"})));
        assert!(!tag_unknown(&serde_json::json!({"error": "NOT_FOUND"})));
    }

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

    #[test]
    fn your_own_post_is_edited_and_deleted_by_its_routes() {
        assert_eq!(own_path("k3x"), "/api/cli/messages/k3x");
        assert_eq!(can_edit_path("k3x"), "/api/cli/messages/k3x/can-edit");
        assert_eq!(
            edit_body("  fixed\u{7} it  "),
            json!({"content": "fixed it"})
        );
    }

    #[test]
    fn the_edit_window_is_read_with_its_time_left() {
        let yes =
            json!({"can_edit": true, "time_remaining_ms": 412_001, "time_remaining_seconds": 412});
        assert_eq!(can_edit(&yes), CanEdit::Left(413));
        assert_eq!(left(412), "6:52");
        assert_eq!(left(9), "0:09");
        assert_eq!(
            can_edit(&json!({"can_edit": false, "reason": "not_owner"})),
            CanEdit::NotYours
        );
        assert_eq!(
            can_edit(&json!({"can_edit": false, "reason": "window_expired"})),
            CanEdit::Over
        );
        assert_eq!(can_edit(&json!({})), CanEdit::Over);
    }

    #[test]
    fn the_routes_own_refusals_have_words_and_a_missing_permission_does_not() {
        let r = |st, v: Value| own_refusal(st, &v);
        assert_eq!(
            r(403, json!({"error": "edit window expired"})),
            Some("feedact.edit_late")
        );
        assert_eq!(
            r(403, json!({"error": "can only delete your own messages"})),
            Some("feedact.not_yours")
        );
        assert_eq!(
            r(403, json!({"error": "this post has been removed"})),
            Some("feedact.post_gone")
        );
        assert_eq!(
            r(410, json!({"error": "message already deleted"})),
            Some("feedact.post_gone")
        );
        assert_eq!(r(404, json!({})), Some("feedact.post_gone"));
        assert_eq!(
            r(403, json!({"error": "x", "error_code": "scope_missing"})),
            None
        );
        assert_eq!(r(400, json!({"error": "content too long"})), None);
    }
}
