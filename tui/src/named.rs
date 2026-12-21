//! said your name (the site's list, the ext's multichat/own-name.js): the lines heatsync read in chat, on all
//! three platforms, that said your name while you were away. `@` opens them as a list over the chat (the
//! archive view's keys: j/k move, enter opens the room's log at the line, esc closes), and opening the list
//! is looking at it, so the unread count restarts (`POST /api/cli/own-name/seen`, here and on every other
//! client of the account). at a logged-in start the count is asked for once and said in the status line.
//! account-only: signed out there is nothing to read and nothing is sent. an older server answers 404 and the
//! list says so; the start-up ask says nothing then.

use std::sync::mpsc::channel;

use heatsync_core::i18n::{tr, trf};
use heatsync_core::ownname::{self, State, View};
use serde_json::{json, Value};

use crate::app::{App, InputMode};
use crate::hsauth::Client;
use crate::http::LogWhy;
use crate::social::Msg;
use crate::talk;
use crate::userlog::{self, Answer, Log};

const PATH: &str = "/api/cli/own-name";
const SEEN_PATH: &str = "/api/cli/own-name/seen";

/// the sentence (a locale key) that says why a read gave no list.
fn why_of(status: u16, _v: &Value) -> &'static str {
    match status {
        401 => "input.talk_no_login",
        // a login that never ticked account, or agreed to older wording: both end in logging in again
        403 => "named.no_scope",
        // this server does not have the route yet
        404 => "named.not_deployed",
        _ => "named.failed",
    }
}

impl Client {
    /// the account's list. Err = the sentence (a locale key) for why there is none.
    pub(crate) fn own_name(&self) -> Result<View, &'static str> {
        match self.call("GET", PATH, None) {
            Ok((200, v)) => ownname::read(&v).ok_or("named.failed"),
            Ok((st, v)) => {
                // a dead login is over, as every other call finds out
                if st == 401 {
                    self.forget();
                }
                Err(why_of(st, &v))
            }
            Err(_) => Err("named.failed"),
        }
    }

    /// "I looked": the account's unread count restarts. best effort, nothing to say if it fails: the next
    /// look says it again.
    pub(crate) fn own_name_seen(&self) {
        let _ = self.call("POST", SEEN_PATH, Some(json!({})));
    }
}

/// why a list with no rows has none.
fn empty_why(state: State) -> &'static str {
    match state {
        State::Off => "named.off",
        State::NoName => "named.no_name",
        State::SettingUp => "named.setting_up",
        State::Pending => "named.pending",
        State::Timeout | State::Done => "named.none",
    }
}

/// the list as the log view takes it: read, marked seen when there was anything new, rows or the reason there
/// are none. runs on its own thread.
pub(crate) fn page(c: &Client) -> Answer {
    let v = c.own_name().map_err(LogWhy::Named)?;
    if v.unread > 0 {
        c.own_name_seen();
    }
    if !v.state.listed() || v.hits.is_empty() {
        return Err(LogWhy::Named(empty_why(v.state)));
    }
    Ok((userlog::rows_of_named(v.hits), None))
}

/// `@`: the list, over the chat.
pub(crate) fn open(app: &mut App) {
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(page(&c));
    });
    app.archive = Some(Log::named(rx, userlog::ask));
    app.mode = InputMode::Archive;
    app.status = None;
}

/// a logged-in start: how many lines said your name since the list was last looked at, asked once. anything
/// but a list with something new in it says nothing.
pub(crate) fn peek(app: &App) {
    let Some(c) = talk::client(app) else { return };
    talk::spawn(app, c, |c| match c.own_name() {
        Ok(v) if v.state.listed() && v.unread > 0 => Msg::Named(v.unread),
        _ => Msg::Say(String::new()),
    });
}

/// the count came: said once, unless the status line already says something.
pub(crate) fn landed(app: &mut App, unread: u32) {
    if app.status.is_none() {
        app.status = Some(trf("named.unread", &[("n", &unread.to_string())]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use crate::userlog::Src;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::cell::RefCell;
    use std::sync::mpsc::Receiver;

    fn list(state: &str, unread: u32, hits: Value) -> Result<(u16, Value), String> {
        Ok((
            200,
            json!({"state": state, "on": true, "unread": unread, "seen": 0, "hits": hits}),
        ))
    }

    fn hit(text: &str) -> Value {
        json!({"platform": "twitch", "channel": "xqc", "username": "bob", "display_name": "Bob", "snippet": text,
            "matched_at": "2026-12-20T10:00:00.000Z", "row": {"message": text, "message_id": "m-9"}})
    }

    fn seen(f: &std::sync::Arc<Fake>) -> Vec<(String, String)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.clone()))
            .collect()
    }

    #[test]
    fn the_list_is_read_with_the_login_and_looking_at_it_marks_it_seen() {
        let f = Fake::new(vec![
            list("done", 2, json!([hit("hey mellen")])),
            Ok((200, json!({"ok": true}))),
        ]);
        let (rows, next) = page(&client(&f)).unwrap();
        assert_eq!((rows.len(), next), (1, None));
        assert_eq!(
            seen(&f),
            vec![
                (
                    "GET".to_string(),
                    "https://h.test/api/cli/own-name".to_string()
                ),
                (
                    "POST".to_string(),
                    "https://h.test/api/cli/own-name/seen".to_string()
                ),
            ]
        );
        assert_eq!(
            f.seen.lock().unwrap()[1].3,
            Some(json!({})),
            "the body is empty, as the route wants"
        );
        assert_eq!(f.seen.lock().unwrap()[0].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn a_list_with_nothing_new_is_not_marked_again() {
        let f = Fake::new(vec![list("done", 0, json!([hit("old")]))]);
        assert!(page(&client(&f)).is_ok());
        assert_eq!(seen(&f).len(), 1, "no POST: nothing was unread");
    }

    #[test]
    fn no_rows_say_why_and_a_refusal_marks_nothing() {
        for (reply, want) in [
            (list("off", 0, json!([])), "named.off"),
            (list("no-name", 0, json!([])), "named.no_name"),
            (list("setting-up", 0, json!([])), "named.setting_up"),
            (list("pending", 0, json!([])), "named.pending"),
            (list("done", 0, json!([])), "named.none"),
            (list("timeout", 0, json!([])), "named.none"),
            (
                Ok((
                    404,
                    json!({"error": "not found", "path": "/api/cli/own-name"}),
                )),
                "named.not_deployed",
            ),
            (
                Ok((
                    403,
                    json!({"error_code": "scope_missing", "scope": "account"}),
                )),
                "named.no_scope",
            ),
            (
                Ok((403, json!({"error_code": "consent_outdated"}))),
                "named.no_scope",
            ),
            (Ok((500, json!({}))), "named.failed"),
            (Ok((200, json!("not a list"))), "named.failed"),
            (Err("no network".to_string()), "named.failed"),
        ] {
            let f = Fake::new(vec![reply]);
            assert_eq!(
                page(&client(&f)).unwrap_err(),
                LogWhy::Named(want),
                "{want}"
            );
            assert_eq!(
                seen(&f).len(),
                1,
                "{want}: only the read, never a seen mark"
            );
            assert!(
                heatsync_core::i18n::tr(want).len() > 3,
                "{want} is a sentence"
            );
        }
    }

    thread_local! {
        static ASKED: RefCell<Vec<Src>> = const { RefCell::new(Vec::new()) };
    }

    fn room_log(src: &Src, _: Option<String>, _: Option<String>) -> Receiver<Answer> {
        ASKED.with(|a| a.borrow_mut().push(src.clone()));
        let (tx, rx) = channel();
        let _ = tx.send(Ok((Vec::new(), None)));
        rx
    }

    #[test]
    fn enter_on_a_line_opens_that_rooms_log_at_the_line() {
        let f = Fake::new(vec![list("done", 0, json!([hit("hey mellen")]))]);
        let (tx, rx) = channel();
        tx.send(page(&client(&f))).unwrap();
        let mut l = Log::named(rx, room_log);
        l.pump();
        let shown: String = l
            .lines(100, 10)
            .iter()
            .flat_map(|x| x.spans.iter().map(|s| s.content.to_string()))
            .collect();
        assert!(
            shown.contains("#xqc") && shown.contains("Bob: hey mellen"),
            "{shown}"
        );
        assert!(!l.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        let asked = ASKED.with(|a| a.borrow().clone());
        assert_eq!(
            asked,
            vec![Src::Around {
                platform: heatsync_core::Platform::Twitch,
                room: "xqc".into(),
                at: "2026-12-20T10:00:00.000Z".into(),
                id: Some("m-9".into()),
            }]
        );
        // esc comes back to the list, and a second esc closes it
        assert!(!l.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(l.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    }

    #[test]
    fn a_reason_is_what_the_view_says_and_there_is_no_search_in_it() {
        let (tx, rx) = channel();
        tx.send(Err(LogWhy::Named("named.off"))).unwrap();
        let mut l = Log::named(rx, room_log);
        l.pump();
        let shown: String = l
            .lines(100, 10)
            .iter()
            .flat_map(|x| x.spans.iter().map(|s| s.content.to_string()))
            .collect();
        assert!(
            shown.contains(heatsync_core::i18n::tr("named.off")),
            "{shown}"
        );
        l.key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        assert!(
            !l.lines(100, 10)[0]
                .spans
                .iter()
                .any(|s| s.content.contains('/')),
            "no filter to type into"
        );
    }

    #[test]
    fn the_start_up_count_is_said_once_and_never_over_another_word() {
        let mut a = crate::special::tests::app();
        landed(&mut a, 3);
        assert_eq!(
            a.status.as_deref(),
            Some(trf("named.unread", &[("n", "3")]).as_str())
        );
        a.status = Some("something else".into());
        landed(&mut a, 5);
        assert_eq!(a.status.as_deref(), Some("something else"));
    }

    #[test]
    fn signed_out_or_in_the_demo_the_key_says_to_log_in_and_asks_nothing() {
        let mut a = crate::special::tests::app();
        open(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
        assert!(a.archive.is_none());
    }
}
