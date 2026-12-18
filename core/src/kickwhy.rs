//! why kick turned a line down, in the few ways its two sources can tell apart. kick's own message
//! (a refusal body's `message`, `status.message` or `error`) is read for the room rules the desktop app
//! reads (banned, followers-only, subscribers-only, links off); its status says too fast (429), no
//! permission (403) or down (5xx). anything else stays unknown: never guessed from other words.

use serde_json::Value;

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Banned,
    Followers,
    Subs,
    Links,
    /// 429: kick says slow down
    Rate,
    /// 403: this login may not chat
    Scope,
    /// 5xx: kick itself had a problem
    Down,
}

impl Why {
    /// the plain words, in the person's language.
    pub fn text(self) -> &'static str {
        tr(match self {
            Why::Banned => "input.notice_msg_banned",
            Why::Followers => "input.notice_msg_followersonly",
            Why::Subs => "input.notice_msg_subsonly",
            Why::Links => "input.kick_links_off",
            Why::Rate => "hsauth.err_too_fast",
            Why::Scope => "hsauth.err_scope",
            Why::Down => "input.kick_down",
        })
    }
}

/// kick's refusal body: what it says of the room's rules. `raw` may be cut mid-json (heatsync passes
/// kick's body along at 200 chars); a body that will not parse is still read for the three lock words
/// (links is a whole-word match on a message, so it needs a parsed one).
pub fn from_body(raw: &str) -> Option<Why> {
    // `whole`: the words are kick's message, not a cut piece of json (where a key name could be read as one)
    let (said, whole) = match serde_json::from_str::<Value>(raw) {
        Ok(v) => (message(&v), true),
        Err(_) if raw.trim_start().starts_with('{') => (raw.to_string(), false),
        Err(_) if raw.trim_start().starts_with(['<', '[']) => return None,
        Err(_) => (raw.to_string(), true),
    };
    let w: String = said.chars().take(400).collect::<String>().to_lowercase();
    if w.contains("banned") {
        Some(Why::Banned)
    } else if w.contains("followers") {
        Some(Why::Followers)
    } else if w.contains("subscriber") {
        Some(Why::Subs)
    } else if whole && links(&w) {
        Some(Why::Links)
    } else {
        None
    }
}

/// a parsed body's message text.
fn message(v: &Value) -> String {
    [
        v.get("message"),
        v.pointer("/status/message"),
        v.get("error"),
    ]
    .into_iter()
    .flatten()
    .find_map(Value::as_str)
    .unwrap_or("")
    .to_string()
}

fn links(w: &str) -> bool {
    w.split(|c: char| !c.is_alphanumeric()).any(|w| {
        matches!(
            w,
            "link" | "links" | "url" | "urls" | "hyperlink" | "hyperlinks"
        )
    })
}

/// the reason a status alone gives; `None` for the ones that say nothing (400, 404, 422 …).
pub fn from_status(status: u16) -> Option<Why> {
    match status {
        429 => Some(Why::Rate),
        403 => Some(Why::Scope),
        500..=599 => Some(Why::Down),
        _ => None,
    }
}

/// kick's body first (the room's rule is what the person can act on), then the status.
pub fn of(status: u16, raw: &str) -> Option<Why> {
    from_body(raw).or_else(|| from_status(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_rule_in_kicks_message_is_named() {
        let body = |m: &str| format!(r#"{{"message":"{m}"}}"#);
        assert_eq!(
            from_body(&body("You are banned from this channel")),
            Some(Why::Banned)
        );
        assert_eq!(
            from_body(&body("This chat is Followers only")),
            Some(Why::Followers)
        );
        assert_eq!(from_body(&body("subscribers only mode")), Some(Why::Subs));
        assert_eq!(from_body(&body("Links are not allowed")), Some(Why::Links));
        assert_eq!(
            from_body(r#"{"status":{"message":"you are banned"}}"#),
            Some(Why::Banned)
        );
        assert_eq!(
            from_body(r#"{"error":"followers only"}"#),
            Some(Why::Followers)
        );
    }

    #[test]
    fn what_kick_did_not_say_is_not_guessed() {
        assert_eq!(
            from_body(&format!(r#"{{"message":"{}"}}"#, "slow down")),
            None
        );
        assert_eq!(from_body(r#"{"message":"bad request"}"#), None);
        assert_eq!(from_body(""), None);
        assert_eq!(from_body("<html>blocked: links</html>"), None);
        // a key name is not kick's message
        assert_eq!(from_body(r#"{"followers":1,"message":"nope"}"#), None);
    }

    #[test]
    fn a_body_cut_mid_json_still_names_a_lock() {
        assert_eq!(
            from_body(r#"{"message":"You are banned from this ch"#),
            Some(Why::Banned)
        );
        assert_eq!(from_body(r#"{"message":"links are n"#), None);
    }

    #[test]
    fn a_plain_text_body_is_read_too() {
        assert_eq!(from_body("followers only"), Some(Why::Followers));
    }

    #[test]
    fn the_status_says_too_fast_no_permission_or_down() {
        assert_eq!(from_status(429), Some(Why::Rate));
        assert_eq!(from_status(403), Some(Why::Scope));
        assert_eq!(from_status(503), Some(Why::Down));
        for s in [400, 404, 422] {
            assert_eq!(from_status(s), None, "{s}");
        }
    }

    #[test]
    fn the_rule_wins_over_the_status() {
        assert_eq!(
            of(403, r#"{"message":"you are banned"}"#),
            Some(Why::Banned)
        );
        assert_eq!(of(403, "{}"), Some(Why::Scope));
        assert_eq!(of(400, "{}"), None);
    }
}
