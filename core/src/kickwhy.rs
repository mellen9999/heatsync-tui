//! why kick turned a line down, in the few ways its two sources can tell apart. kick's own message
//! (a refusal body's `message`, `status.message` or `error`) is read for the room rules by the one law
//! every app reads it by (`shared/kick-refusal.ts`, run here against core/tests/kick-refusal.vectors.json):
//! lowercase, `_` and `-` as breaks, whole words, and what is about the LINE (a banned or blocked word,
//! term, phrase or link, anything naming an emote) is read first and names no room rule. links off is this
//! app's own reading on top. the status says too fast (429), no permission (403) or down (5xx). anything
//! else stays unknown: never guessed from other words.

use serde_json::Value;

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Banned,
    Followers,
    Subs,
    /// slow mode: wait a moment
    Slow,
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
            Why::Slow => "input.notice_msg_slowmode",
            Why::Links => "input.kick_links_off",
            Why::Rate => "hsauth.err_too_fast",
            Why::Scope => "hsauth.err_scope",
            Why::Down => "input.kick_down",
        })
    }
}

/// kick's refusal body: what it says of the room's rules. `raw` may be cut mid-json (heatsync passes
/// kick's body along at 200 chars); a body that will not parse is still read for the lock words (links
/// is a whole-word match on a message, so it needs a whole one).
pub fn from_body(raw: &str) -> Option<Why> {
    // `whole`: the words are kick's message, not a cut piece of json (where a key name could be read as one)
    let (said, whole) = match serde_json::from_str::<Value>(raw) {
        Ok(v) => match message(&v) {
            Some(m) => (m, true),
            None => (raw.to_string(), false),
        },
        Err(_) if raw.trim_start().starts_with('{') => (raw.to_string(), false),
        Err(_) if raw.trim_start().starts_with(['<', '[']) => return None,
        Err(_) => (raw.to_string(), true),
    };
    let w = words(&said);
    match room_rule(&w) {
        Some(why) => Some(why),
        None if whole && links(&w) => Some(Why::Links),
        None => None,
    }
}

/// a parsed body's message text: `message`, else `status.message`, else `error`, the first that is text.
fn message(v: &Value) -> Option<String> {
    [
        v.get("message"),
        v.pointer("/status/message"),
        v.get("error"),
    ]
    .into_iter()
    .flatten()
    .find_map(|m| m.as_str().filter(|s| !s.is_empty()))
    .map(str::to_string)
}

/// what kick said as lowercase words: at most 400 characters, each run of `_` and `-` one space, so a code
/// in capitals (FOLLOWERS_ONLY_ERROR) and a sentence read the same.
fn words(said: &str) -> String {
    let mut out = String::new();
    let mut brk = false;
    for c in said.to_lowercase().chars().take(400) {
        if matches!(c, '_' | '-') {
            if !brk {
                out.push(' ');
            }
            brk = true;
        } else {
            out.push(c);
            brk = false;
        }
    }
    out
}

/// one word of the text and what follows it up to the next word.
struct Tok<'a> {
    word: &'a str,
    after: &'a str,
}

/// the whole words (runs of a-z and 0-9, as a regex `\b` sees them), each with its gap to the next.
fn toks(w: &str) -> Vec<Tok<'_>> {
    let word_char = |c: char| c.is_ascii_alphanumeric();
    let mut out = Vec::new();
    let mut i = 0;
    while i < w.len() {
        let rest = &w[i..];
        let Some(s) = rest.find(word_char) else { break };
        let from = i + s;
        let len = w[from..]
            .find(|c: char| !word_char(c))
            .unwrap_or(w.len() - from);
        let to = from + len;
        let gap = w[to..].find(word_char).map_or(w.len(), |g| to + g);
        out.push(Tok {
            word: &w[from..to],
            after: &w[to..gap],
        });
        i = to;
    }
    out
}

/// what the words say of the room, by the shared law. what is about the line (a banned or blocked
/// word, term, phrase, link or url, or any emote) comes first and names no rule; then, in order,
/// ban, followers only, subscribers only, slow mode.
fn room_rule(w: &str) -> Option<Why> {
    let t = toks(w);
    let has = |any: &[&str]| t.iter().any(|k| any.contains(&k.word));
    const THING: [&str; 10] = [
        "word", "words", "term", "terms", "phrase", "phrases", "link", "links", "url", "urls",
    ];
    // "banned word", "blocked emote": a word of the line named as the thing refused
    let named = t.windows(2).any(|p| {
        matches!(
            p[0].word,
            "banned" | "blocked" | "prohibited" | "forbidden" | "restricted"
        ) && p[0].after.chars().all(char::is_whitespace)
            && (THING.contains(&p[1].word) || matches!(p[1].word, "emote" | "emotes"))
    });
    // "links are banned", "that word is blocked": the thing first, the verdict after, on one line
    let after = t.iter().enumerate().any(|(i, k)| {
        THING.contains(&k.word)
            && t[i..].iter().enumerate().skip(1).any(|(n, later)| {
                matches!(later.word, "banned" | "blocked")
                    && t[i..i + n]
                        .iter()
                        .all(|g| !g.after.contains(['\n', '\r', '\u{2028}', '\u{2029}']))
            })
    });
    if named || after || has(&["emote", "emotes"]) {
        return None;
    }
    if has(&["banned", "ban"]) {
        Some(Why::Banned)
    } else if has(&["follower", "followers"]) && has(&["only"]) {
        Some(Why::Followers)
    } else if has(&["subscriber", "subscribers", "sub", "subs"]) && has(&["only"]) {
        Some(Why::Subs)
    } else if t.iter().any(|k| k.word.starts_with("slow")) {
        Some(Why::Slow)
    } else {
        None
    }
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

/// too fast and down answer by their status, whatever the body says (the shared law drops a reading for
/// a 429 or a 5xx). any other: kick's body first (the room's rule is what the person can act on), then
/// the status.
pub fn of(status: u16, raw: &str) -> Option<Why> {
    match status {
        429 | 500..=599 => from_status(status),
        _ => from_body(raw).or_else(|| from_status(status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the room rules themselves are walked by core/tests/kick_refusal_vectors.rs (the shared case list)
    #[test]
    fn links_off_is_this_apps_own_reading_of_a_whole_message() {
        let body = |m: &str| format!(r#"{{"message":"{m}"}}"#);
        assert_eq!(from_body(&body("Links are not allowed")), Some(Why::Links));
        assert_eq!(
            from_body(&body("links are banned in this chat")),
            Some(Why::Links)
        );
    }

    #[test]
    fn what_kick_did_not_say_is_not_guessed() {
        assert_eq!(from_body(r#"{"message":"bad request"}"#), None);
        assert_eq!(from_body(""), None);
        assert_eq!(from_body("<html>blocked: links</html>"), None);
        // a key name is not kick's message
        assert_eq!(from_body(r#"{"followers":1,"message":"nope"}"#), None);
    }

    #[test]
    fn the_line_is_not_the_person() {
        // a banned word or an emote the sender may not use is not a ban, nor a room that is subscribers only
        for m in [
            "Your message contains a banned word",
            "SUBSCRIBERS_ONLY_EMOTE_ERROR",
            "This emote is for subscribers only",
        ] {
            let got = from_body(&format!(r#"{{"message":"{m}"}}"#));
            assert!(got.is_none(), "{m}: {got:?}");
        }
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
    fn too_fast_and_down_answer_by_their_status() {
        assert_eq!(of(429, r#"{"message":"followers only"}"#), Some(Why::Rate));
        assert_eq!(of(502, r#"{"message":"you are banned"}"#), Some(Why::Down));
        assert_eq!(of(400, r#"{"message":"slow down"}"#), Some(Why::Slow));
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
