//! twitch's own eventsub frames for the whispers of a login with no heatsync account, and the answers of the
//! two helix calls that go with them. every frame is hostile: size bound, control characters stripped, anything
//! odd is [`Frame::Other`].

use super::line::{field, str_or_num};
use super::social::incoming;
use super::SpecialLine;
use crate::TabKind;
use serde_json::{json, Value};

/// no frame longer than this is read: a whisper is 10,000 characters at most.
pub const FRAME_MAX: usize = 128 << 10;
/// the keepalive wait when the welcome names none, and the most one is believed.
const KEEPALIVE: u64 = 10;
const KEEPALIVE_MAX: u64 = 600;

/// one thing eventsub said.
#[derive(Debug, PartialEq)]
pub enum Frame {
    /// the session to subscribe on, and how many silent seconds mean the line is dead.
    Welcome {
        session: String,
        keepalive: u64,
    },
    Keepalive,
    /// a whisper to you. its row id carries twitch's whisper id, so a redelivery is the same row.
    Whisper(Box<SpecialLine>),
    /// move to this address; the subscription comes along.
    Reconnect(String),
    /// the subscription is gone (the login or the permission was taken back).
    Revoked,
    Other,
}

/// a short opaque word off the wire (ids, session): printable, no spaces, bounded.
fn word(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic()))
        .then(|| s.to_string())
}

pub fn frame(text: &str) -> Frame {
    if text.len() > FRAME_MAX {
        return Frame::Other;
    }
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Frame::Other;
    };
    let kind = v
        .pointer("/metadata/message_type")
        .and_then(Value::as_str)
        .unwrap_or("");
    let at = |p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or("");
    match kind {
        "session_welcome" => match word(at("/payload/session/id")) {
            Some(session) => Frame::Welcome {
                session,
                keepalive: v
                    .pointer("/payload/session/keepalive_timeout_seconds")
                    .and_then(Value::as_u64)
                    .filter(|s| (1..=KEEPALIVE_MAX).contains(s))
                    .unwrap_or(KEEPALIVE),
            },
            None => Frame::Other,
        },
        "session_keepalive" => Frame::Keepalive,
        "session_reconnect" => match word(at("/payload/session/reconnect_url")) {
            Some(url) => Frame::Reconnect(url),
            None => Frame::Other,
        },
        "revocation" => Frame::Revoked,
        "notification" => whisper(&v).unwrap_or(Frame::Other),
        _ => Frame::Other,
    }
}

fn whisper(v: &Value) -> Option<Frame> {
    let e = v.pointer("/payload/event")?;
    let whisper_id = word(e.get("whisper_id")?.as_str()?)?;
    let text = field(e.get("whisper")?, "text");
    let login = field(e, "from_user_login");
    let name = match field(e, "from_user_name") {
        n if n.is_empty() => login.clone(),
        n => n,
    };
    if login.is_empty() || text.is_empty() {
        return None;
    }
    let line = incoming(
        TabKind::Whispers,
        false,
        Some(format!("w{whisper_id}")),
        name,
        &login,
        None,
        text,
        str_or_num(e, &["from_user_id"]),
        Vec::new(),
    );
    Some(Frame::Whisper(Box::new(line)))
}

/// the body of `POST helix/eventsub/subscriptions` for whispers to `user_id` on `session`.
pub fn subscription(user_id: &str, session: &str) -> Value {
    json!({
        "type": "user.whisper.message",
        "version": "1",
        "condition": { "user_id": user_id },
        "transport": { "method": "websocket", "session_id": session },
    })
}

/// `GET helix/users?login=`: that person's twitch id and login.
pub fn user_of(v: &Value) -> Option<(String, String)> {
    let u = v.get("data")?.as_array()?.first()?;
    let id = str_or_num(u, &["id"])?;
    let login = field(u, "login").to_lowercase();
    (id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) && !login.is_empty())
        .then_some((id, login))
}
