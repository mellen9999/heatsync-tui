//! said your name: the lines heatsync read in chat, on all three platforms, that said your name while you were
//! away (the site's `GET /api/own-name`, the terminal's `GET /api/cli/own-name`). the answer is
//! `{state, on, unread, seen, hits[]}`; every byte of it is hostile, so the view is rebuilt field by field
//! and bounded, and a line the answer cannot place (no platform, no room, no time) is dropped.

use serde_json::Value;

use crate::{dupe, iso, sanitize, Platform};

/// the server lists 50.
pub const MAX_HITS: usize = 50;
const MAX_ROOM: usize = 64;
const MAX_WHO: usize = 64;
const MAX_TEXT: usize = 500;
const MAX_ID: usize = 128;
const MAX_UNREAD: u32 = 999;

/// where the account's list stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// the switch is off (`ownNameAlerts`).
    Off,
    /// the account has no twitch, kick or youtube name to listen for.
    NoName,
    /// the rule is being made.
    SettingUp,
    /// the first look back over the last day is still running.
    Pending,
    /// the look back timed out (new lines still arrive).
    Timeout,
    Done,
}

impl State {
    fn parse(s: &str) -> Option<State> {
        Some(match s {
            "off" => State::Off,
            "no-name" => State::NoName,
            "setting-up" => State::SettingUp,
            "pending" => State::Pending,
            "timeout" => State::Timeout,
            "done" => State::Done,
            _ => return None,
        })
    }

    /// the states that have a list to show; the others are a note.
    pub fn listed(self) -> bool {
        matches!(self, State::Pending | State::Timeout | State::Done)
    }
}

/// one line that said your name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub platform: Platform,
    pub room: String,
    pub who: String,
    pub text: String,
    /// when it was said, as heatsync wrote it (an iso time).
    pub at: String,
    /// the platform's id of the line, when the archive still holds it.
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub state: State,
    pub unread: u32,
    pub hits: Vec<Hit>,
}

fn clean(s: &str, max: usize) -> String {
    sanitize::clean(s)
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn hit(h: &Value) -> Option<Hit> {
    let s = |k: &str| h.get(k).and_then(Value::as_str);
    let row = h.get("row").filter(|r| r.is_object());
    let in_row = |k: &str| row.and_then(|r| r.get(k)).and_then(Value::as_str);
    let at = s("matched_at").filter(|t| iso::parse(t).is_some())?;
    let who = clean(
        s("display_name")
            .filter(|n| !n.trim().is_empty())
            .or(s("username"))
            .unwrap_or(""),
        MAX_WHO,
    );
    // the stored line, drawn as the logs draw it, is the better words; the snippet is what the match kept
    let words = in_row("message")
        .filter(|m| !m.trim().is_empty())
        .or(s("snippet"))
        .unwrap_or("");
    let text = dupe::strip(&sanitize::clean(words))
        .chars()
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_string();
    let room = clean(s("channel")?, MAX_ROOM);
    (!room.is_empty() && !text.is_empty()).then_some(Hit {
        platform: Platform::from_id(s("platform")?)?,
        room,
        who,
        text,
        at: at.to_string(),
        id: in_row("message_id")
            .filter(|i| !i.is_empty() && i.len() <= MAX_ID)
            .map(str::to_string),
    })
}

/// the answer, rebuilt. None = not a list at all.
pub fn read(v: &Value) -> Option<View> {
    let state = State::parse(v.get("state")?.as_str()?)?;
    let unread = v
        .get("unread")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n > 0.0)
        .map_or(0, |n| n.min(f64::from(MAX_UNREAD)) as u32);
    let hits = v
        .get("hits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Some(View {
        state,
        unread,
        hits: hits.iter().take(MAX_HITS).filter_map(hit).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(extra: Value) -> Value {
        let mut r = json!({"platform": "kick", "channel": "xqc", "username": "bob", "display_name": "Bob",
            "snippet": "hey mellen", "matched_at": "2026-12-20T10:00:00.000Z", "url": "/logs/kick/xqc?m=1", "row": null});
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    }

    #[test]
    fn a_list_is_read_field_by_field() {
        let row = json!({"message": "hey mellen, you there", "message_id": "m-1"});
        let v = read(&json!({"state": "done", "on": true, "unread": 2, "seen": 5, "hits": [line(json!({"row": row}))]})).unwrap();
        assert_eq!((v.state, v.unread, v.hits.len()), (State::Done, 2, 1));
        let h = &v.hits[0];
        assert_eq!(
            (h.platform, &*h.room, &*h.who),
            (Platform::Kick, "xqc", "Bob")
        );
        assert_eq!(
            (&*h.text, &*h.at, h.id.as_deref()),
            (
                "hey mellen, you there",
                "2026-12-20T10:00:00.000Z",
                Some("m-1")
            )
        );
    }

    #[test]
    fn a_line_the_archive_lost_keeps_its_snippet_and_no_place() {
        let v = read(&json!({"state": "done", "hits": [line(json!({}))]})).unwrap();
        assert_eq!(
            (&*v.hits[0].text, v.hits[0].id.as_deref()),
            ("hey mellen", None)
        );
    }

    #[test]
    fn only_three_states_have_a_list() {
        for (s, listed) in [
            ("off", false),
            ("no-name", false),
            ("setting-up", false),
            ("pending", true),
            ("timeout", true),
            ("done", true),
        ] {
            let v = read(&json!({"state": s})).unwrap();
            assert_eq!(
                (v.state.listed(), v.unread, v.hits.len()),
                (listed, 0, 0),
                "{s}"
            );
        }
    }

    #[test]
    fn hostile_answers_are_bounded_or_nothing() {
        for bad in [
            json!({"state": "nope"}),
            json!({"state": 4}),
            json!("x"),
            json!({}),
        ] {
            assert_eq!(read(&bad), None);
        }
        let long = "y".repeat(2000);
        let many: Vec<Value> = (0..80)
            .map(|_| line(json!({"snippet": long, "channel": long, "display_name": long})))
            .collect();
        let v = read(&json!({"state": "done", "unread": 1e12, "hits": many})).unwrap();
        assert_eq!((v.hits.len(), v.unread), (MAX_HITS, 999));
        assert_eq!(
            (
                v.hits[0].text.chars().count(),
                v.hits[0].room.chars().count(),
                v.hits[0].who.chars().count()
            ),
            (MAX_TEXT, MAX_ROOM, MAX_WHO)
        );
        // a line with no platform, room or time is dropped; the rest stay
        let v = read(&json!({"state": "done", "hits": [
            line(json!({"platform": "myspace"})), line(json!({"matched_at": "soon"})), line(json!({"matched_at": null})),
            line(json!({"channel": ""})), line(json!({"snippet": "", "row": null})), line(json!({}))]})).unwrap();
        assert_eq!(v.hits.len(), 1);
        // control bytes never reach a row; a username stands in for a missing display name
        let v = read(&json!({"state": "done", "hits": [line(json!({"display_name": null, "username": "a\nb", "snippet": "x\u{7}y"}))]})).unwrap();
        assert_eq!((&*v.hits[0].who, &*v.hits[0].text), ("ab", "xy"));
    }
}
