//! against a helix and an eventsub of this test's own, on this machine: nothing here reaches twitch.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;

use super::*;
use crate::grant::{plain, Net, Refreshed};
use heatsync_core::i18n::tr;

struct Login(Check);

impl Net for Login {
    fn refresh(&self, _: Platform, _: &str, _: &str) -> Refreshed {
        Refreshed::Down
    }
    fn validate(&self, _: &str) -> Check {
        match &self.0 {
            Check::Valid {
                login,
                client_id,
                user_id,
                scopes,
            } => Check::Valid {
                login: login.clone(),
                client_id: client_id.clone(),
                user_id: user_id.clone(),
                scopes: scopes.clone(),
            },
            Check::Invalid => Check::Invalid,
            Check::Down => Check::Down,
        }
    }
    fn revoke(&self, _: &str, _: &str) -> bool {
        false
    }
    fn revoke_kick(&self, _: &str, _: &str, _: &str) -> bool {
        false
    }
}

fn login(scopes: &[&str]) -> Arc<Source> {
    let check = Check::Valid {
        login: "amy".into(),
        client_id: "CID".into(),
        user_id: "11".into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
    };
    Source::new(
        Platform::Twitch,
        plain("amy", "TOK"),
        Arc::new(Login(check)),
        None,
    )
}

/// answers one request per entry, and keeps what was asked (request line, headers, body).
fn helix(answers: Vec<(u16, &'static str)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (status, body) in answers {
            let (s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s);
            let mut head = String::new();
            let mut len = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            // ureq writes its json out on several lines
            match serde_json::from_slice::<Value>(&b) {
                Ok(v) => head.push_str(&v.to_string()),
                Err(_) => head.push_str(&String::from_utf8_lossy(&b)),
            }
            log.lock().unwrap().push(head);
            let _ = write!(
                r.get_mut(),
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, seen)
}

type Ws = tungstenite::WebSocket<std::net::TcpStream>;

/// an eventsub that runs `serve` on its own thread. returns its address.
fn eventsub_server(serve: impl FnOnce(TcpListener, String) + Send + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/ws", l.local_addr().unwrap());
    let at = url.clone();
    std::thread::spawn(move || serve(l, at));
    url
}

fn take(l: &TcpListener) -> Ws {
    tungstenite::accept(l.accept().unwrap().0).unwrap()
}

fn say(ws: &mut Ws, frame: Value) {
    let _ = ws.send(WsMsg::text(frame.to_string()));
}

fn welcome(ws: &mut Ws, session: &str, keepalive: u64) {
    say(
        ws,
        json!({"metadata": {"message_type": "session_welcome"},
               "payload": {"session": {"id": session, "keepalive_timeout_seconds": keepalive}}}),
    );
}

fn whisper(message: &str, id: &str, text: &str) -> Value {
    json!({"metadata": {"message_type": "notification", "message_id": message},
           "payload": {"event": {"from_user_id": "22", "from_user_login": "bob", "from_user_name": "Bob",
                       "to_user_id": "11", "whisper_id": id, "whisper": {"text": text}}}})
}

fn ends(helix: &str, ws: &str) -> Ends {
    Ends {
        helix: helix.into(),
        ws: ws.into(),
        slack: Duration::from_millis(200),
    }
}

/// a live run with no heatsync login, the whispers tab open, and a twitch login.
fn app(src: Arc<Source>, e: Ends) -> App {
    let mut a = special::tests::app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.twitch_src = Some(src);
    a.special.direct.ends = e;
    special::add(&mut a, TabKind::Whispers);
    a
}

fn until(a: &mut App, done: impl Fn(&App) -> bool) {
    let began = Instant::now();
    while !done(a) {
        assert!(
            began.elapsed() < Duration::from_secs(15),
            "never happened; status {:?}",
            a.status
        );
        std::thread::sleep(Duration::from_millis(10));
        tick(a);
    }
}

fn rows(a: &App) -> Vec<String> {
    let i = special::find(a, TabKind::Whispers).unwrap();
    a.channels[i]
        .messages
        .iter()
        .map(|m| format!("{} {}", m.user, m.text))
        .collect()
}

#[test]
fn welcome_subscribes_and_a_notification_is_a_row_told_once() {
    let (base, seen) = helix(vec![(202, "{}")]);
    let ws = eventsub_server(|l, _| {
        let mut ws = take(&l);
        welcome(&mut ws, "S1", 30);
        say(&mut ws, json!("not a frame"));
        say(&mut ws, whisper("m1", "w1", "hi\u{1b}[31m there"));
        say(&mut ws, whisper("m1", "w1", "hi again"));
        say(&mut ws, whisper("m2", "w1", "same whisper, new delivery"));
        say(&mut ws, whisper("m3", "w2", "second"));
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(login(&[READ]), ends(&base, &ws));
    until(&mut a, |a| a.special.direct.told_history);
    // routine: nothing stands by the box, the empty tab says it
    assert_eq!(a.status, None);
    until(&mut a, |a| rows(a).len() >= 2);
    assert_eq!(rows(&a), ["Bob hi[31m there", "Bob second"]);
    assert_eq!(a.special.last_from.as_ref().unwrap().id, "22");
    let asked = seen.lock().unwrap()[0].clone();
    for want in [
        "POST /eventsub/subscriptions",
        "Bearer TOK",
        "CID",
        "user.whisper.message",
        r#""session_id":"S1""#,
        r#""user_id":"11""#,
    ] {
        assert!(
            asked.to_lowercase().contains(&want.to_lowercase()),
            "{want}: {asked}"
        );
    }
}

#[test]
fn a_reconnect_moves_to_the_new_address_without_subscribing_again() {
    let (base, seen) = helix(vec![(202, "{}")]);
    let ws = eventsub_server(|l, url| {
        let mut old = take(&l);
        welcome(&mut old, "S1", 30);
        say(
            &mut old,
            json!({"metadata": {"message_type": "session_reconnect"},
                   "payload": {"session": {"reconnect_url": url}}}),
        );
        let mut new = take(&l);
        say(&mut old, whisper("m1", "w1", "late on the old line"));
        welcome(&mut new, "S2", 30);
        say(&mut new, whisper("m2", "w2", "on the new one"));
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(login(&[MANAGE]), ends(&base, &ws));
    until(&mut a, |a| rows(a).len() >= 2);
    assert_eq!(rows(&a), ["Bob late on the old line", "Bob on the new one"]);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_silent_line_is_dialled_again_and_subscribed_again() {
    let (base, seen) = helix(vec![(202, "{}"), (202, "{}")]);
    let ws = eventsub_server(|l, _| {
        let mut first = take(&l);
        welcome(&mut first, "S1", 1);
        let mut second = take(&l);
        welcome(&mut second, "S2", 30);
        say(&mut second, whisper("m1", "w1", "back"));
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(login(&[READ]), ends(&base, &ws));
    until(&mut a, |a| !rows(a).is_empty());
    assert!(seen.lock().unwrap()[1].contains(r#""session_id":"S2""#));
}

#[test]
fn a_revocation_stops_the_reader_and_says_why() {
    let (base, _) = helix(vec![(202, "{}")]);
    let ws = eventsub_server(|l, _| {
        let mut ws = take(&l);
        welcome(&mut ws, "S1", 30);
        say(&mut ws, json!({"metadata": {"message_type": "revocation"}}));
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(
        login(&[READ, "moderator:manage:banned_users"]),
        ends(&base, &ws),
    );
    until(&mut a, |a| a.special.direct.ended.is_some());
    // an empty tab says it in the pane, nothing by the box
    assert_eq!(a.status, None);
    let said = line(&mut a).expect("a line");
    assert!(said.starts_with(tr("whispers.revoked")), "{said}");
    assert!(said.contains("heatsync-tui login twitch"), "{said}");
    tick(&mut a);
    assert!(a.special.direct.reader.is_none(), "not started again");
}

#[test]
fn twitch_not_answering_yet_is_said_by_the_empty_tab_and_never_by_the_box() {
    // the subscribe is refused with a server error: the reader tries again, and the tab says so until it does
    let (base, _) = helix(vec![(500, "{}"), (500, "{}")]);
    let ws = eventsub_server(|l, _| {
        let mut ws = take(&l);
        welcome(&mut ws, "S1", 30);
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(login(&[READ]), ends(&base, &ws));
    until(&mut a, |a| a.special.direct.retrying);
    assert_eq!(a.status, None);
    assert_eq!(line(&mut a).as_deref(), Some(tr("whispers.retrying")));
}

#[test]
fn a_connection_lost_with_whispers_on_the_tab_is_still_told_by_the_status() {
    let (base, _) = helix(vec![(202, "{}")]);
    let ws = eventsub_server(|l, _| {
        let mut ws = take(&l);
        welcome(&mut ws, "S1", 30);
        say(&mut ws, whisper("m1", "w1", "hi"));
        std::thread::sleep(Duration::from_millis(300));
        say(&mut ws, json!({"metadata": {"message_type": "revocation"}}));
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(login(&[READ]), ends(&base, &ws));
    until(&mut a, |a| a.special.direct.ended.is_some());
    // the pane has lines, so it has no room for the line: the reader stopping would be silent
    assert_eq!(rows(&a).len(), 1);
    let said = a.status.clone().expect("told");
    assert!(said.starts_with(tr("whispers.revoked")), "{said}");
}

#[test]
fn a_heatsync_login_turned_down_for_whispers_with_no_twitch_one_says_the_way_in_on_the_tab() {
    let f = crate::hsauth::testkit::Fake::new(vec![]);
    let mut a = app(login(&[]), Ends::default());
    a.twitch_src = None;
    a.hs = Some(crate::hsauth::testkit::client(&f));
    a.special.direct.refused = true;
    assert_eq!(line(&mut a).as_deref(), Some(tr("whispers.need_twitch")));
    crate::talk::load_history(&mut a);
    assert_eq!(a.status, None);
}

#[test]
fn a_login_without_the_permission_says_the_one_command_and_opens_nothing_on_the_tab() {
    // mod or not, the same line and the same command: one login covers both
    for scopes in [
        vec!["chat:read"],
        vec!["chat:read", "moderator:manage:banned_users"],
    ] {
        let mut a = app(
            login(&scopes),
            ends("http://127.0.0.1:1", "ws://127.0.0.1:1/"),
        );
        until(&mut a, |a| a.special.direct.ended.is_some());
        assert_eq!(a.status, None);
        assert_eq!(line(&mut a).as_deref(), Some(tr("whispers.need_scope")));
        // opening the tab asks for nothing and says nothing by the box: no pairing, no page, no thread
        crate::talk::load_history(&mut a);
        assert_eq!(a.status, None);
    }
    assert!(tr("whispers.need_scope").contains("login twitch`"));
}

#[test]
fn with_no_twitch_login_the_tab_and_w_say_how_to_get_one() {
    let mut a = app(login(&[]), Ends::default());
    a.twitch_src = None;
    crate::talk::load_history(&mut a);
    assert_eq!(a.status, None);
    assert!(!crate::talk::direct(&mut a, false, "bob", "hi"));
    assert_eq!(a.status.as_deref(), Some(tr("whispers.need_twitch")));
    tick(&mut a);
    assert!(a.special.direct.reader.is_none());
}

#[test]
fn a_heatsync_login_keeps_the_whispers_and_stops_a_running_reader() {
    let f = crate::hsauth::testkit::Fake::new(vec![]);
    let dead = ends("http://127.0.0.1:1", "ws://127.0.0.1:1/");
    let mut a = app(login(&[MANAGE]), dead);
    a.hs = Some(crate::hsauth::testkit::client(&f));
    tick(&mut a);
    assert!(a.special.direct.reader.is_none());
    a.hs = None;
    tick(&mut a);
    let flag = a.special.direct.reader.as_ref().unwrap().stop.clone();
    // one appears mid-run
    a.hs = Some(crate::hsauth::testkit::client(&f));
    tick(&mut a);
    assert!(a.special.direct.reader.is_none() && flag.load(Ordering::SeqCst));
    // one the site refused for whispers (no account permission) leaves the direct path on
    a.special.ws_cli = true;
    special::auth(&mut a, false);
    tick(&mut a);
    assert!(a.special.direct.reader.is_some());
    // a socket signed in by a token from the environment carries them with no saved login
    a.hs = None;
    special::auth(&mut a, true);
    tick(&mut a);
    assert!(a.special.direct.reader.is_none());
}

/// send and wait for the call's answer.
fn send_and_drain(a: &mut App, to: &str, text: &str) {
    assert!(crate::talk::direct(a, false, to, text));
    let m = a
        .special
        .social_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("answered");
    a.special.social_tx.send(m).unwrap();
    crate::talk::drain(a);
}

const BOB: &str = r#"{"data":[{"id":"22","login":"bob"}]}"#;

#[test]
fn w_looks_the_person_up_sends_and_shows_your_own_line() {
    let (base, seen) = helix(vec![(200, BOB), (204, ""), (204, "")]);
    let mut a = app(login(&[MANAGE]), ends(&base, "ws://127.0.0.1:1/"));
    send_and_drain(&mut a, "@Bob", "hello");
    assert_eq!(rows(&a), [format!("{} hello", tr("social.you"))]);
    let asked = seen.lock().unwrap().clone();
    assert!(
        asked[0].starts_with("GET /users?login=bob "),
        "{}",
        asked[0]
    );
    assert!(
        asked[1].starts_with("POST /whispers?from_user_id=11&to_user_id=22 "),
        "{}",
        asked[1]
    );
    assert!(asked[1].contains(r#"{"message":"hello"}"#) && asked[1].contains("Bearer TOK"));
    // the person is known now: no second lookup
    send_and_drain(&mut a, "bob", "again");
    assert_eq!(seen.lock().unwrap().len(), 3);
    assert_eq!(rows(&a).len(), 2);
}

#[test]
fn every_refusal_is_said_in_plain_words_and_the_command_comes_back() {
    for (status, key) in [
        (400, "whispers.err_refused"),
        (401, "whispers.err_phone"),
        (403, "whispers.err_closed"),
        (429, "whispers.err_rate"),
        (500, "whispers.err_down"),
        (404, "nobody"),
    ] {
        let (base, _) = helix(vec![(200, BOB), (status, "{}")]);
        let mut a = app(login(&[MANAGE]), ends(&base, "ws://127.0.0.1:1/"));
        a.line = Default::default();
        send_and_drain(&mut a, "bob", "hello");
        let want = match key {
            "nobody" => trf("input.talk_no_user_twitch", &[("to", "bob")]),
            k => tr(k).to_string(),
        };
        assert_eq!(a.status, Some(want), "{status}");
        assert_eq!(a.line.text(), "/w bob hello", "{status}");
        assert!(rows(&a).is_empty());
    }
    // nobody by that name
    let (base, _) = helix(vec![(200, r#"{"data":[]}"#)]);
    let mut a = app(login(&[MANAGE]), ends(&base, "ws://127.0.0.1:1/"));
    send_and_drain(&mut a, "ghost", "boo");
    assert_eq!(
        a.status,
        Some(trf("input.talk_no_user_twitch", &[("to", "ghost")]))
    );
    // read permission is not send permission
    let mut a = app(
        login(&[READ]),
        ends("http://127.0.0.1:1", "ws://127.0.0.1:1/"),
    );
    send_and_drain(&mut a, "bob", "hello");
    let off = trf(
        "devtools.off",
        &[("what", "whispers"), ("platform", "twitch")],
    );
    assert_eq!(a.status, Some(off));
}

#[test]
fn a_reconnect_address_off_twitch_is_not_followed() {
    let e = Ends::default();
    assert!(ours("wss://eventsub.wss.twitch.tv/ws?x=1", &e));
    assert!(ours("wss://cell-b.eventsub.wss.twitch.tv/ws", &e));
    for bad in [
        "ws://eventsub.wss.twitch.tv/ws",
        "wss://evil.test/ws",
        "wss://eventsub.wss.twitch.tv.evil.test/ws",
        "wss://eventsub.wss.twitch.tv:81/ws",
        "nonsense",
    ] {
        assert!(!ours(bad, &e), "{bad}");
    }
}

/// the line the whispers tab draws first, the tab being empty and in front.
fn line(a: &mut App) -> Option<String> {
    a.focus = special::find(a, TabKind::Whispers).unwrap();
    crate::convos::signed_out(a).map(String::from)
}

#[test]
fn a_twitch_login_alone_reads_whispers_and_the_tab_says_so_not_log_in() {
    let (base, _) = helix(vec![(202, "{}")]);
    let ws = eventsub_server(|l, _| {
        let mut ws = take(&l);
        welcome(&mut ws, "S1", 30);
        std::thread::sleep(Duration::from_millis(300));
        say(&mut ws, whisper("m1", "w1", "hi there"));
        std::thread::sleep(Duration::from_secs(20));
    });
    let mut a = app(login(&[MANAGE]), ends(&base, &ws));
    assert!(a.hs.is_none());
    until(&mut a, |a| a.special.direct.told_history);
    // listening, nothing yet: it says whispers are on and what the other login is for, never "log in" for these
    let said = line(&mut a).expect("a line");
    assert_eq!(said, tr("whispers.twitch_only"));
    assert!(
        said.contains("dms") && said.contains("heatsync-tui login"),
        "{said}"
    );
    assert_ne!(said, tr("whispers.signed_out"));
    // the box takes a line: a twitch login is enough to whisper
    assert!(!crate::composer::readonly(&a, a.channels.get(a.focus)));
    until(&mut a, |a| !rows(a).is_empty());
    assert_eq!(rows(&a), ["Bob hi there"]);
    // a line in the tab: no line over it
    assert_eq!(line(&mut a), None);
}

#[test]
fn a_twitch_login_without_the_permission_asks_for_it_by_name_and_a_dm_asks_for_the_account() {
    let mut a = app(
        login(&["chat:read"]),
        ends("http://127.0.0.1:1", "ws://127.0.0.1:1/"),
    );
    until(&mut a, |a| a.special.direct.ended.is_some());
    let said = line(&mut a).expect("a line");
    assert_eq!(said, tr("whispers.need_scope"));
    assert!(said.contains("heatsync-tui login twitch"), "{said}");
    // still a box that sends (the send says the same thing), never read-only
    assert!(!crate::composer::readonly(&a, a.channels.get(a.focus)));
    // a dm, and the list of conversations, are the heatsync login's: say that, name its command, send nothing
    a.status = None;
    assert!(!crate::talk::direct(&mut a, true, "bob", "hi"));
    assert_eq!(a.status.as_deref(), Some(tr("whispers.need_heatsync")));
    assert!(tr("whispers.need_heatsync").contains("heatsync-tui login"));
    a.status = None;
    crate::convos::open(&mut a);
    assert_eq!(a.status.as_deref(), Some(tr("whispers.need_heatsync")));
}

#[test]
fn no_login_names_both_ways_in_and_a_heatsync_login_alone_says_nothing() {
    // neither: the tab is read-only and says the two commands
    let mut a = app(login(&[]), Ends::default());
    a.twitch_src = None;
    let said = line(&mut a).expect("a line");
    assert_eq!(said, tr("whispers.signed_out"));
    assert!(said.ends_with("heatsync-tui login"), "{said}");
    // opening the tab leaves the box alone: the way in is the pane's line, and `/w` says the twitch one
    crate::talk::load_history(&mut a);
    assert_eq!(a.status, None);
    assert!(tr("whispers.need_twitch").contains("heatsync-tui login twitch"));
    assert!(crate::composer::readonly(&a, a.channels.get(a.focus)));
    // a dm with neither says the plain not-logged-in line, and its command
    a.status = None;
    assert!(!crate::talk::direct(&mut a, true, "bob", "hi"));
    assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    // heatsync only: whispers and dms come with the account, as they did; no line, no direct reader
    let f = crate::hsauth::testkit::Fake::new(vec![]);
    let mut b = app(login(&[]), Ends::default());
    b.twitch_src = None;
    b.hs = Some(crate::hsauth::testkit::client(&f));
    assert_eq!(line(&mut b), None);
    assert!(!crate::composer::readonly(&b, b.channels.get(b.focus)));
    tick(&mut b);
    assert!(b.special.direct.reader.is_none());
    // both: the account carries them, the same, even with a twitch login that lacks the permission
    let mut c = app(login(&["chat:read"]), Ends::default());
    c.hs = Some(crate::hsauth::testkit::client(&f));
    tick(&mut c);
    assert_eq!(line(&mut c), None);
    assert!(c.special.direct.reader.is_none());
}

// whoever holds what, every line names a command, and none sends them to one that leaves the tab as it is
#[test]
fn every_line_names_a_command_that_moves_the_tab_on() {
    // neither login -> `login` (everything), and `login twitch` from the status line (twitch only)
    let neither = tr("whispers.signed_out");
    // twitch without the permission -> `login twitch`, which asks for all of it at once
    let scope = tr("whispers.need_scope");
    // twitch with it -> `login` for the dms
    let only = tr("whispers.twitch_only");
    for (text, command) in [
        (neither, "heatsync-tui login"),
        (tr("whispers.need_twitch"), "heatsync-tui login twitch"),
        (scope, "heatsync-tui login twitch"),
        (only, "heatsync-tui login"),
        (tr("whispers.need_heatsync"), "heatsync-tui login"),
    ] {
        assert!(text.contains(command), "{text}");
    }
    // one login: no line sends anyone to a separate `whispers` or `mod` login
    for key in [
        "whispers.need_twitch",
        "whispers.need_scope",
        "devtools.off",
    ] {
        let text = tr(key);
        assert!(
            !text.contains("login twitch whispers") && !text.contains("login twitch mod"),
            "{text}"
        );
    }
}

#[test]
fn a_whisper_sent_from_a_chat_is_told_back_in_that_chat() {
    let (base, _) = helix(vec![(200, BOB), (204, "")]);
    let mut a = app(login(&[MANAGE]), ends(&base, "ws://127.0.0.1:1/"));
    let chat = a.channels.iter().position(|c| c.name == "x_7").unwrap();
    a.focus = chat;
    send_and_drain(&mut a, "bob", "psst");
    let told: Vec<_> = a.channels[chat]
        .messages
        .iter()
        .map(|m| (m.text.clone(), m.extra.whisper_to.clone()))
        .collect();
    assert_eq!(told, [("psst".to_string(), "bob".to_string())]);
    // and the whispers tab has its own row of it, once
    assert_eq!(rows(&a), [format!("{} psst", tr("social.you"))]);
}
