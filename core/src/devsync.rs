//! what this terminal tells the account about what it did, so the person's other devices follow: a dm
//! thread was read, a dm is being typed, every whisper was read, a post was opened, what came in while
//! the app was closed was seen. the routes, the shapes of what they take and answer, and the pace of the
//! ones sent while someone types or browses live here as plain functions, so the app and its tests
//! agree. nothing here waits on a network.

use serde_json::{json, Value};
use std::collections::HashMap;

/// `GET`: the person's dm threads, to find which one a person is in.
pub const THREADS_PATH: &str = "/api/cli/dm/threads";
/// `POST`: every whisper read.
pub const WHISPERS_READ_PATH: &str = "/api/cli/whispers/mark-all-read";

/// a thread or post id as a path takes it: 1-32 of letters, digits, `_` and `-`.
pub fn plain_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `PUT`: a thread read up to a moment.
pub fn read_path(thread: &str) -> String {
    format!("/api/cli/dm/threads/{thread}/read")
}

/// `POST`: you are typing in a thread.
pub fn typing_path(thread: &str) -> String {
    format!("/api/cli/dm/threads/{thread}/typing")
}

/// `POST`: a line to a thread you are in.
pub fn thread_messages_path(thread: &str) -> String {
    format!("/api/cli/dm/threads/{thread}/messages")
}

/// `POST` to [`THREADS_PATH`]: a new group with these people (heatsync names).
pub fn group_body(names: &[String]) -> Value {
    json!({ "members": names, "isGroup": true })
}

/// a line to a thread: its words, the picks its emotes are, and the id this press of send goes under.
pub fn thread_send_body(
    content: &str,
    refs: serde_json::Map<String, Value>,
    send_id: &str,
) -> Value {
    let mut b = json!({ "content": content });
    if !send_id.is_empty() {
        b["sendId"] = json!(send_id);
    }
    if !refs.is_empty() {
        b["emoteRefs"] = Value::Object(refs);
    }
    b
}

/// the thread a create answered with, and how many people are in it.
pub fn created_thread(v: &Value) -> Option<(String, usize)> {
    let t = v.get("thread")?;
    let id = match t.get("id")? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let n = t
        .get("members")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    plain_id(&id).then_some((id, n))
}

/// the group routes' own refusals, as the key of their words; `None` for anything else.
pub fn group_refusal(status: u16, v: &Value) -> Option<&'static str> {
    if v.get("error_code").is_some() || v.get("relink_required").is_some() {
        return None;
    }
    let err = v.get("error").and_then(Value::as_str).unwrap_or("");
    match status {
        403 if err.contains("mutual follow") => Some("group.mutual"),
        403 if err.contains("blocked") => Some("group.blocked"),
        403 if err.contains("not a member") => Some("group.not_member"),
        400 if err.contains("no valid members") => Some("group.nobody"),
        _ => None,
    }
}

/// `DELETE`: one of your own lines in a thread, gone for everyone in it.
pub fn thread_message_path(thread: &str, message: &str) -> String {
    format!("/api/cli/dm/threads/{thread}/messages/{message}")
}

/// the dm id inside a whispers row's id (`d<id>`, see `proto::dm_row_id`): digits only, or none.
pub fn dm_message_id(row_id: &str) -> Option<&str> {
    row_id
        .strip_prefix('d')
        .filter(|m| (1..=20).contains(&m.len()) && m.bytes().all(|b| b.is_ascii_digit()))
}

/// the thread-message route's own refusals, as the key of their words; `None` for anything else (a
/// missing permission or a dead login carries an `error_code` and is said the usual way).
pub fn dm_refusal(status: u16, v: &Value) -> Option<&'static str> {
    if v.get("error_code").is_some() || v.get("relink_required").is_some() {
        return None;
    }
    match status {
        403 => Some("feedact.dm_not_yours"),
        404 | 410 => Some("feedact.dm_gone"),
        _ => None,
    }
}

/// `POST`: one click on a feed post.
pub fn heat_path(post: &str) -> String {
    format!("/api/cli/messages/{post}/heat")
}

/// the read route's body: everything up to `at` (unix seconds) is read.
pub fn read_body(at: u64) -> Value {
    json!({ "last_read_at": iso(at) })
}

/// unix seconds as `2026-12-18T07:00:00Z`.
pub fn iso(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// the thread of two you share with `user`, from the thread list: the one non-group thread that lists
/// them among its members (a group is never the answer, and nobody else's id is in your thread of two).
pub fn thread_with(v: &Value, user: &str) -> Option<String> {
    v.get("threads")?
        .as_array()?
        .iter()
        .filter(|t| t.get("is_group").and_then(Value::as_bool) != Some(true))
        .find(|t| {
            t.get("members").and_then(Value::as_array).is_some_and(|m| {
                m.iter().any(|m| {
                    m.get("user_id").is_some_and(|u| match u {
                        Value::String(s) => s == user,
                        Value::Number(n) => n.to_string() == user,
                        _ => false,
                    })
                })
            })
        })
        .and_then(|t| match t.get("id")? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|id| plain_id(id))
}

/// how many threads one press of `U` marks read: the read route has its own pace, so a long inbox is
/// taken in turns.
pub const MAX_READ_THREADS: usize = 40;

/// the threads of the list that hold lines you have not read, as ids the read route takes: the count
/// comes as a number or as the digits of a bigint; no count, none, or an id that is not a plain one is left.
pub fn unread_threads(v: &Value) -> Vec<String> {
    let count = |t: &Value| match t.get("unread_count")? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    v.get("threads")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|t| count(t).is_some_and(|n| n > 0))
        .filter_map(|t| match t.get("id")? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|id| plain_id(id))
        .take(MAX_READ_THREADS)
        .collect()
}

/// how many whispers the mark-all route says it changed.
pub fn marked(v: &Value) -> u64 {
    v.get("marked").and_then(Value::as_u64).unwrap_or(0)
}

/// `GET`: what came in while the app was closed (the site's unread counts); `POST` + [`notifs_read_body`]: one kind read.
pub const NOTIFS_PATH: &str = "/api/cli/notifications";
pub const NOTIFS_READ_PATH: &str = "/api/cli/notifications/mark-read";
/// the most the server counts of one kind; past it the kind reads one more and means "at least this".
const NOTIFS_CAP: u64 = 200;

/// what came in while the app was closed: replies to your posts (`op`), replies to your replies (`re`),
/// and posts that named you. the server's own counts, each at most one past its cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Away {
    pub op: u64,
    pub re: u64,
    pub mentions: u64,
}

impl Away {
    /// the counts route's answer; anything missing or not a count is none.
    pub fn of(v: &Value) -> Away {
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        Away {
            op: n("op_replies"),
            re: n("re_replies"),
            mentions: n("mentions"),
        }
    }

    pub fn any(&self) -> bool {
        self.op + self.re + self.mentions > 0
    }

    /// the replies, as said: `3`, or `200+` past what the server counts.
    pub fn replies_text(&self) -> String {
        let past = self.op > NOTIFS_CAP || self.re > NOTIFS_CAP;
        let n = self.op.min(NOTIFS_CAP) + self.re.min(NOTIFS_CAP);
        if past {
            format!("{n}+")
        } else {
            n.to_string()
        }
    }

    /// the mentions, as said.
    pub fn mentions_text(&self) -> String {
        if self.mentions > NOTIFS_CAP {
            format!("{NOTIFS_CAP}+")
        } else {
            self.mentions.to_string()
        }
    }

    /// the kinds to mark read once they have been in front of the person, in the route's words: only the
    /// ones counted (a kind this app never said, like fixed feedback, is left for the site).
    pub fn kinds(&self) -> Vec<&'static str> {
        [
            (self.op, "op"),
            (self.re, "re"),
            (self.mentions, "mentions"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(_, k)| k)
        .collect()
    }
}

/// the read route's body for one kind.
pub fn notifs_read_body(kind: &str) -> Value {
    json!({ "type": kind })
}

/// a dm being typed is told after this long without a key (the site's own pause), and never more often
/// than [`TYPING_GAP_MS`] for one person.
pub const TYPING_PAUSE_MS: u64 = 400;
/// the least time between two "typing" calls for one person.
pub const TYPING_GAP_MS: u64 = 3_000;
/// people's last "typing" kept.
const TYPING_KEEP: usize = 32;

/// when to tell a thread you are typing: the draft's target and a mark of its text are watched each
/// loop; a change starts the pause, and when it ends with the text left alone the call is due.
#[derive(Default)]
pub struct Typing {
    target: Option<String>,
    mark: u64,
    due: Option<u64>,
    sent: HashMap<String, u64>,
}

impl Typing {
    /// the draft now: `target` is who a `/dm` draft with words is for, `mark` a stand-in for its text.
    pub fn see(&mut self, target: Option<&str>, mark: u64, now_ms: u64) {
        match target {
            None => {
                self.target = None;
                self.due = None;
            }
            Some(t) => {
                if self.target.as_deref() != Some(t) || self.mark != mark {
                    self.target = Some(t.to_string());
                    self.mark = mark;
                    self.due = Some(now_ms + TYPING_PAUSE_MS);
                }
            }
        }
    }

    /// who to tell now, once: the pause is over and they were not told within the gap.
    pub fn fire(&mut self, now_ms: u64) -> Option<String> {
        if self.due.is_none_or(|d| d > now_ms) {
            return None;
        }
        self.due = None;
        let who = self.target.clone()?;
        if self
            .sent
            .get(&who)
            .is_some_and(|at| now_ms.saturating_sub(*at) < TYPING_GAP_MS)
        {
            return None;
        }
        if self.sent.len() >= TYPING_KEEP {
            self.sent.clear();
        }
        self.sent.insert(who.clone(), now_ms);
        Some(who)
    }
}

/// a post is counted once a minute (the server's own window): asking again inside it asks nothing.
pub const CLICK_WINDOW_MS: u64 = 60_000;
/// posts remembered.
const CLICK_KEEP: usize = 200;

#[derive(Default)]
pub struct Clicks {
    at: HashMap<String, u64>,
}

impl Clicks {
    /// true = tell the server about this click; false = it was told inside the window.
    pub fn take(&mut self, post: &str, now_ms: u64) -> bool {
        if self
            .at
            .get(post)
            .is_some_and(|at| now_ms.saturating_sub(*at) < CLICK_WINDOW_MS)
        {
            return false;
        }
        if self.at.len() >= CLICK_KEEP {
            let oldest = self
                .at
                .iter()
                .min_by_key(|(_, t)| **t)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.at.remove(&k);
            }
        }
        self.at.insert(post.to_string(), now_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_spelled_the_way_the_route_reads_it() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_766_041_200), "2025-12-18T07:00:00Z");
        // a leap day and the end of a year
        assert_eq!(iso(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(iso(1_798_761_599), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn the_threads_with_unread_lines_are_the_ones_to_mark_read() {
        // the count comes as a number or as the digits of a bigint; a thread with none, a bad id or no count is left
        let v = json!({"threads": [
            {"id": 4, "unread_count": "3"},
            {"id": "5", "unread_count": 0},
            {"id": 6, "unread_count": 2},
            {"id": "a/b", "unread_count": 1},
            {"id": 7},
            {"id": 8, "unread_count": "x"},
        ]});
        assert_eq!(unread_threads(&v), vec!["4", "6"]);
        assert!(unread_threads(&json!({})).is_empty());
        // one press marks at most this many; the next press takes the rest
        let many: Vec<Value> = (1..=MAX_READ_THREADS + 9)
            .map(|i| json!({"id": i, "unread_count": 1}))
            .collect();
        assert_eq!(
            unread_threads(&json!({ "threads": many })).len(),
            MAX_READ_THREADS
        );
    }

    #[test]
    fn the_paths_and_the_body_are_the_routes_own() {
        assert_eq!(read_path("7"), "/api/cli/dm/threads/7/read");
        assert_eq!(typing_path("7"), "/api/cli/dm/threads/7/typing");
        assert_eq!(heat_path("k3x9"), "/api/cli/messages/k3x9/heat");
        assert_eq!(
            read_body(1_766_041_200),
            json!({"last_read_at": "2025-12-18T07:00:00Z"})
        );
        assert!(plain_id("k3x9_-") && !plain_id("") && !plain_id("a/b") && !plain_id("a?b"));
    }

    #[test]
    fn what_came_in_while_away_is_the_servers_count_and_only_its_kinds_are_marked() {
        let a = Away::of(
            &json!({"mentions": 2, "op_replies": 1, "re_replies": 3, "feedback_fixed": 5, "total": 11}),
        );
        assert_eq!(
            a,
            Away {
                op: 1,
                re: 3,
                mentions: 2
            }
        );
        assert!(a.any());
        assert_eq!(
            (a.replies_text(), a.mentions_text()),
            ("4".into(), "2".into())
        );
        assert_eq!(a.kinds(), ["op", "re", "mentions"]);
        assert_eq!(notifs_read_body("op"), json!({"type": "op"}));
        // only feedback (never said here), or nothing at all, or an answer that is not counts: none
        assert!(!Away::of(&json!({"feedback_fixed": 4})).any());
        assert!(!Away::of(&json!({"error": "x"})).any());
        assert!(Away::of(&json!({"mentions": 1})).kinds() == ["mentions"]);
        // past the cap the number is a floor
        let big = Away::of(&json!({"mentions": 201, "op_replies": 201, "re_replies": 7}));
        assert_eq!(
            (big.replies_text(), big.mentions_text()),
            ("207+".into(), "200+".into())
        );
        assert_eq!(NOTIFS_PATH, "/api/cli/notifications");
        assert_eq!(NOTIFS_READ_PATH, "/api/cli/notifications/mark-read");
    }

    #[test]
    fn the_thread_with_a_person_is_the_one_of_two_that_lists_them() {
        let v = json!({"threads": [
            {"id": "3", "is_group": true, "members": [{"user_id": "u_9"}, {"user_id": "u_12"}]},
            {"id": "4", "is_group": false, "members": [{"user_id": "u_me"}, {"user_id": "u_12"}]},
            {"id": 5, "is_group": false, "members": [{"user_id": "u_me"}, {"user_id": 77}]},
        ]});
        assert_eq!(
            thread_with(&v, "u_12").as_deref(),
            Some("4"),
            "never the group"
        );
        assert_eq!(thread_with(&v, "77").as_deref(), Some("5"));
        assert_eq!(thread_with(&v, "nobody"), None);
        assert_eq!(thread_with(&json!({"threads": "x"}), "u_12"), None);
        let odd = json!({"threads": [{"id": "../x", "members": [{"user_id": "u_1"}]}]});
        assert_eq!(
            thread_with(&odd, "u_1"),
            None,
            "an id that is not a path piece is no thread"
        );
    }

    #[test]
    fn typing_is_told_after_a_pause_and_not_again_inside_the_gap() {
        let mut t = Typing::default();
        t.see(Some("u_1"), 1, 1_000);
        assert_eq!(t.fire(1_200), None, "still inside the pause");
        t.see(Some("u_1"), 2, 1_300); // another key restarts the pause
        assert_eq!(t.fire(1_600), None);
        assert_eq!(t.fire(1_700).as_deref(), Some("u_1"));
        assert_eq!(t.fire(1_800), None, "told once");
        // more typing right after: inside the gap, nothing goes
        t.see(Some("u_1"), 3, 2_000);
        assert_eq!(t.fire(2_500), None);
        // later, it does
        t.see(Some("u_1"), 4, 5_000);
        assert_eq!(t.fire(5_500).as_deref(), Some("u_1"));
        // another person is their own gap
        t.see(Some("u_2"), 5, 5_600);
        assert_eq!(t.fire(6_100).as_deref(), Some("u_2"));
        // the draft left alone is silent, a draft that is no dm clears the wait
        t.see(Some("u_2"), 5, 9_000);
        assert_eq!(t.fire(20_000), None);
        t.see(Some("u_2"), 6, 20_000);
        t.see(None, 0, 20_100);
        assert_eq!(t.fire(21_000), None);
    }

    #[test]
    fn a_post_is_counted_once_a_minute() {
        let mut c = Clicks::default();
        assert!(c.take("a", 0));
        assert!(!c.take("a", 59_999));
        assert!(c.take("b", 100), "another post is its own window");
        assert!(c.take("a", 60_000));
        for i in 0..400 {
            c.take(&format!("p{i}"), 70_000 + i);
        }
        assert!(c.at.len() <= CLICK_KEEP, "the memory is bounded");
    }

    #[test]
    fn the_whisper_count_is_what_the_server_says_changed() {
        assert_eq!(marked(&json!({"success": true, "marked": 3})), 3);
        assert_eq!(marked(&json!({"success": true})), 0);
    }

    #[test]
    fn your_dm_line_is_deleted_by_its_thread_and_its_own_id() {
        assert_eq!(
            thread_message_path("4", "52"),
            "/api/cli/dm/threads/4/messages/52"
        );
        assert_eq!(dm_message_id("d52"), Some("52"));
        for bad in ["52", "w52", "d", "d5x", "d../1"] {
            assert_eq!(dm_message_id(bad), None, "{bad}");
        }
        assert_eq!(
            dm_refusal(403, &json!({"error": "forbidden"})),
            Some("feedact.dm_not_yours")
        );
        assert_eq!(
            dm_refusal(404, &json!({"error": "message not found"})),
            Some("feedact.dm_gone")
        );
        assert_eq!(
            dm_refusal(403, &json!({"error": "x", "error_code": "scope_missing"})),
            None
        );
    }

    #[test]
    fn a_group_is_made_by_names_and_a_line_goes_to_its_thread() {
        assert_eq!(
            group_body(&["amy".into(), "bob".into()]),
            json!({"members": ["amy", "bob"], "isGroup": true})
        );
        assert_eq!(thread_messages_path("9"), "/api/cli/dm/threads/9/messages");
        assert_eq!(
            thread_send_body("hi", Default::default(), "s1"),
            json!({"content": "hi", "sendId": "s1"})
        );
        let made = json!({"thread": {"id": 9, "is_group": true, "members": [{}, {}, {}]}, "existing": false});
        assert_eq!(created_thread(&made), Some(("9".into(), 3)));
        assert_eq!(created_thread(&json!({"thread": {"id": "../x"}})), None);
        assert_eq!(created_thread(&json!({})), None);
        let r = |st, e: &str| group_refusal(st, &json!({ "error": e }));
        assert_eq!(r(403, "mutual follow required"), Some("group.mutual"));
        assert_eq!(r(403, "blocked"), Some("group.blocked"));
        assert_eq!(r(403, "not a member"), Some("group.not_member"));
        assert_eq!(r(400, "no valid members found"), Some("group.nobody"));
        assert_eq!(r(400, "invalid body"), None);
    }
}
