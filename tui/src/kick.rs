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
    /// anything else: a refusal of the line itself, a hiccup, kick down.
    Other,
}

fn classify(status: u16) -> Option<Fail> {
    match status {
        200..=299 => None,
        401 => Some(Fail::Refused),
        _ => Some(Fail::Other),
    }
}

fn say(notes: &Sender<Note>, slug: &str, text: &str) {
    let _ = notes.send(Note {
        channel: Some(slug.to_lowercase()),
        text: text.into(),
        held: false,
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
        if result.is_err() {
            say(&notes, &slug, tr("input.kick_not_sent"));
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
    let r = agent()
        .post(&format!("{API}/chat"))
        .header("Authorization", &format!("Bearer {token}"))
        .send_json(body(id, text, reply))
        .map_err(|_| Fail::Other)?;
    classify(r.status().as_u16()).map_or(Ok(()), Err)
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
}
