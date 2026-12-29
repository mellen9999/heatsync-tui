//! direct kick chat sending with a login that lives on this machine: `heatsync-tui login kick` (no
//! heatsync account), or a token the person pasted (KICK_TOKEN env or `kick_token=` in
//! ~/.config/heatsync/token). a heatsync login sends through heatsync.org instead (hsauth.rs).
//! a login made here is renewed shortly before it ends and once after kick turns it down (401).

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use heatsync_core::i18n::tr;
use heatsync_core::kickwhy::{self, Why};
use heatsync_core::Platform;
use serde_json::{json, Value};

use crate::clock;
use crate::grant::{self, Fate, Source};
use crate::ticket::{Stamper, Tag};
use crate::twitch::Note;

const API: &str = "https://api.kick.com/public/v1";

/// (channel slug, text, reply-parent message id, the picks a ticket carries) to post.
pub type Send = (String, String, Option<String>, Option<Tag>);

/// spawn the kick sender; runs until the handle is dropped. a line kick would not take is said on `notes`
/// (the tab it was typed in), never dropped quietly.
pub fn spawn(src: Arc<Source>, notes: Sender<Note>) -> Sender<Send> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || run(src, rx, notes));
    tx
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// why a call to kick did not work out.
#[derive(Debug, PartialEq)]
enum Fail {
    /// 401: kick does not accept this token (any more).
    Refused,
    /// kick said why: a room rule (banned, followers-only, subscribers-only, links), too fast, no permission
    /// or down (core/kickwhy.rs). the person is told that.
    Rule(Why),
    /// slow mode or too fast, with how long kick said to wait (ms): the person is told the number.
    Wait(Why, u64),
    /// anything else: a refusal of the line itself kick gave no reason for, a hiccup.
    Other,
    /// the line went out and no answer came back (a timeout, a connection cut): kick may have taken it.
    Maybe,
}

/// did the request fail before it could have reached kick (no connection, no name, no tls)? any other
/// failure of a post may have come after kick had the line.
fn never_left(e: &ureq::Error) -> bool {
    use ureq::Error::{BadUri, ConnectionFailed, HostNotFound, InvalidProxyUrl, Tls};
    matches!(
        e,
        BadUri(_) | ConnectionFailed | HostNotFound | InvalidProxyUrl | Tls(_)
    )
}

fn classify(status: u16) -> Option<Fail> {
    match status {
        200..=299 => None,
        401 => Some(Fail::Refused),
        _ => Some(Fail::Other),
    }
}

/// a room's rule said in words (`said`: kickroom's, with how long for followers-only): for a room that takes only
/// followers, the way to follow comes after (its page, a link).
fn rule_text(why: Why, slug: &str, said: String) -> String {
    match why {
        Why::Followers => heatsync_core::followlink::with_follow(&said, Platform::Kick, slug),
        _ => said,
    }
}

fn say(notes: &Sender<Note>, slug: &str, text: &str) {
    let _ = notes.send(Note {
        channel: Some(slug.to_lowercase()),
        text: text.into(),
        held: false,
        lock: None,
    });
}

fn run(src: Arc<Source>, rx: Receiver<Send>, notes: Sender<Note>) {
    let mut ids: HashMap<String, u64> = HashMap::new();
    let mut stamper = Stamper::new(src.made_here());
    while let Ok((slug, text, reply, tag)) = rx.recv() {
        if src.is_gone() {
            say(&notes, &slug, &grant::log_in_again(Platform::Kick));
            continue;
        }
        // a token near its end is renewed before it is used
        if src.ensure(clock::now_secs() as i64) == Fate::Dropped {
            say(&notes, &slug, &grant::log_in_again(Platform::Kick));
            continue;
        }
        // the ticket is asked for here, in line: sends keep their order, and the wait is capped
        let who = src.user();
        let text = stamper.stamp(Platform::Kick, &who, text, tag.as_ref());
        let mut result = attempt(&src.creds().1, &mut ids, &slug, &text, reply.as_deref());
        if result == Err(Fail::Refused) {
            // kick turned the token down: renew once and try the line again
            let used = src.creds().1;
            match src.refused(&used) {
                Fate::Renewed => {
                    result = attempt(&src.creds().1, &mut ids, &slug, &text, reply.as_deref())
                }
                Fate::Dropped => {
                    say(&notes, &slug, &grant::log_in_again(Platform::Kick));
                    continue;
                }
                _ => {}
            }
        }
        match result {
            Ok(()) => {}
            // no word is not a refusal: the line stays out as it was, goes "no word" if kick never echoes
            // it, and is not given back to the box (typing it again could post it twice)
            Err(Fail::Maybe) => {
                let _ = notes.send(Note {
                    channel: None,
                    text: tr("input.kick_maybe_sent").into(),
                    held: false,
                    lock: None,
                });
            }
            Err(Fail::Rule(why)) => {
                let said = crate::kickroom::words(why, &slug);
                say(&notes, &slug, &rule_text(why, &slug, said))
            }
            Err(Fail::Wait(why, ms)) => say(&notes, &slug, &why.text_wait(Some(ms))),
            Err(_) => say(&notes, &slug, tr("input.kick_not_sent")),
        }
    }
}

fn attempt(
    token: &str,
    ids: &mut HashMap<String, u64>,
    slug: &str,
    text: &str,
    reply: Option<&str>,
) -> Result<(), Fail> {
    let id = match ids.get(slug) {
        Some(&id) => id,
        None => {
            let id = resolve(token, slug)?;
            ids.insert(slug.to_string(), id);
            id
        }
    };
    post(token, id, text, reply)
}

/// slug → numeric broadcaster_user_id (kick's send API needs the id, not slug).
fn resolve(token: &str, slug: &str) -> Result<u64, Fail> {
    let mut r = agent()
        .get(&format!("{API}/channels?slug={slug}"))
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|_| Fail::Other)?;
    if let Some(f) = classify(r.status().as_u16()) {
        return Err(f);
    }
    let v: Value = r.body_mut().read_json().map_err(|_| Fail::Other)?;
    let d = v.get("data").ok_or(Fail::Other)?;
    let obj = if d.is_array() { d.get(0) } else { Some(d) };
    obj.and_then(|o| o.get("broadcaster_user_id"))
        .and_then(Value::as_u64)
        .ok_or(Fail::Other)
}

fn post(token: &str, id: u64, text: &str, reply: Option<&str>) -> Result<(), Fail> {
    let mut r = agent()
        .post(&format!("{API}/chat"))
        .header("Authorization", &format!("Bearer {token}"))
        .send_json(body(id, text, reply))
        .map_err(|e| {
            if never_left(&e) {
                Fail::Other
            } else {
                Fail::Maybe
            }
        })?;
    let status = r.status().as_u16();
    let retry = r
        .headers()
        .get("retry-after")
        .and_then(|h| h.to_str().ok())
        .map(str::to_string);
    // kick says in its own answer whether it took the line, and why not (small: a long one is not kick's)
    let said = r
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .unwrap_or_default();
    landed_in(status, &said, retry.as_deref())
}

/// a 2xx that kick answers with `data.is_sent: false` is a line it did not take (filtered, muted, slow
/// mode): not sent, however well the request went. no word on it is a line taken. a refusal carries
/// kick's reason when its body or its status gives one.
#[cfg(test)]
fn landed(status: u16, said: &str) -> Result<(), Fail> {
    landed_in(status, said, None)
}

/// [`landed`] with kick's `retry-after` header: slow mode and too fast carry the wait it names.
fn landed_in(status: u16, said: &str, retry: Option<&str>) -> Result<(), Fail> {
    let why = |status| match kickwhy::of(status, said) {
        Some(w @ (Why::Slow | Why::Rate)) => match kickwhy::wait_ms(retry, said) {
            Some(ms) => Fail::Wait(w, ms),
            None => Fail::Rule(w),
        },
        Some(w) => Fail::Rule(w),
        None => Fail::Other,
    };
    match classify(status) {
        Some(Fail::Refused) => return Err(Fail::Refused),
        Some(_) => return Err(why(status)),
        None => {}
    }
    let sent = serde_json::from_str::<Value>(said)
        .ok()
        .and_then(|v| v.pointer("/data/is_sent").and_then(Value::as_bool));
    match sent {
        Some(false) => Err(why(status)),
        _ => Ok(()),
    }
}

/// the chat POST body; a reply adds the parent's id.
fn body(id: u64, text: &str, reply: Option<&str>) -> Value {
    let mut b = json!({ "content": text, "type": "user", "broadcaster_user_id": id });
    if let Some(r) = reply.filter(|r| !r.is_empty()) {
        b["reply_to_message_id"] = json!(r);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    // a kick room that takes only followers says where to follow after its words, as a page in the line
    #[test]
    fn a_followers_only_room_names_its_page_and_other_rules_do_not() {
        assert_eq!(
            rule_text(Why::Followers, "Zq-7", "followers-only mode: 6 min".into()),
            "followers-only mode: 6 min · follow on kick: https://kick.com/zq-7"
        );
        for why in [Why::Banned, Why::Subs, Why::Links] {
            assert_eq!(rule_text(why, "zq-7", why.text().into()), why.text());
        }
        assert_eq!(
            rule_text(Why::Followers, "a/b", "followers-only mode".into()),
            "followers-only mode"
        );
    }

    #[test]
    fn a_reply_adds_the_parent_id_and_a_plain_send_does_not() {
        assert_eq!(body(7, "hi", None).get("reply_to_message_id"), None);
        assert_eq!(body(7, "hi", Some("")).get("reply_to_message_id"), None);
        assert_eq!(body(7, "hi", Some("m1"))["reply_to_message_id"], "m1");
    }

    #[test]
    fn only_a_401_is_the_token_being_turned_down() {
        assert_eq!(classify(200), None);
        assert_eq!(classify(204), None);
        assert_eq!(classify(401), Some(Fail::Refused));
        for st in [400, 403, 404, 429, 500, 503] {
            assert_eq!(classify(st), Some(Fail::Other), "{st}");
        }
    }
    #[test]
    fn kick_saying_it_did_not_take_the_line_is_a_line_that_never_landed() {
        assert_eq!(
            landed(
                200,
                r#"{"data":{"is_sent":true,"message_id":"m1"},"message":"OK"}"#
            ),
            Ok(())
        );
        assert_eq!(
            landed(
                200,
                r#"{"data":{"is_sent":false,"message_id":""},"message":"OK"}"#
            ),
            Err(Fail::Other)
        );
        // an answer that says nothing about it, or none, is a line taken
        assert_eq!(landed(200, r#"{"message":"OK"}"#), Ok(()));
        assert_eq!(landed(204, ""), Ok(()));
        // and a refusal is still a refusal
        assert_eq!(landed(401, ""), Err(Fail::Refused));
        assert_eq!(landed(400, ""), Err(Fail::Other));
    }
    #[test]
    fn a_refusal_tells_the_person_why_kick_gave() {
        let msg = |m: &str| format!(r#"{{"message":"{m}"}}"#);
        assert_eq!(
            landed(400, &msg("you are banned")),
            Err(Fail::Rule(Why::Banned))
        );
        assert_eq!(
            landed(403, &msg("followers only")),
            Err(Fail::Rule(Why::Followers))
        );
        assert_eq!(
            landed(400, &msg("subscribers only")),
            Err(Fail::Rule(Why::Subs))
        );
        assert_eq!(landed(400, &msg("no links")), Err(Fail::Rule(Why::Links)));
        // the status alone: too fast, no permission, kick down
        assert_eq!(landed(429, ""), Err(Fail::Rule(Why::Rate)));
        assert_eq!(landed(403, "{}"), Err(Fail::Rule(Why::Scope)));
        assert_eq!(landed(502, "<html>"), Err(Fail::Rule(Why::Down)));
        // a line kick accepted and did not deliver can name its reason too
        assert_eq!(
            landed(
                200,
                r#"{"data":{"is_sent":false},"message":"you are banned"}"#
            ),
            Err(Fail::Rule(Why::Banned))
        );
        // words it does not give are not guessed
        assert_eq!(landed(400, &msg("bad request")), Err(Fail::Other));
        // a token kick turns down stays a renewal, whatever the body says
        assert_eq!(landed(401, &msg("you are banned")), Err(Fail::Refused));
    }
    #[test]
    fn slow_mode_and_too_fast_say_how_long_kick_said_to_wait() {
        let msg = |m: &str| format!(r#"{{"message":"{m}"}}"#);
        // the header, in seconds
        assert_eq!(
            landed_in(429, "", Some("7")),
            Err(Fail::Wait(Why::Rate, 7000))
        );
        assert_eq!(
            landed_in(400, &msg("slow mode is on"), Some("3")),
            Err(Fail::Wait(Why::Slow, 3000))
        );
        // else the seconds in its words
        assert_eq!(
            landed_in(400, &msg("Slow mode: wait 10 seconds"), None),
            Err(Fail::Wait(Why::Slow, 10_000))
        );
        // no number: the plain reason; a rule that is not waited out takes no number
        assert_eq!(landed_in(429, "", None), Err(Fail::Rule(Why::Rate)));
        assert_eq!(landed_in(429, "", Some("soon")), Err(Fail::Rule(Why::Rate)));
        assert_eq!(
            landed_in(403, &msg("followers only"), Some("9")),
            Err(Fail::Rule(Why::Followers))
        );
        // the words a person is told
        assert_eq!(Why::Slow.text_wait(Some(3000)), "slow mode — wait 3s");
        assert_eq!(Why::Rate.text_wait(Some(1500)), "too fast — wait 2s");
        assert_eq!(Why::Slow.text_wait(None), Why::Slow.text());
    }
    #[test]
    fn only_a_request_that_never_left_is_known_not_to_have_been_sent() {
        use ureq::Error::{ConnectionFailed, HostNotFound, Timeout};
        assert!(never_left(&ConnectionFailed));
        assert!(never_left(&HostNotFound));
        assert!(!never_left(&Timeout(ureq::Timeout::Global)));
        assert!(!never_left(&ureq::Error::Io(std::io::Error::other("cut"))));
    }
}
