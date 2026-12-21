use super::*;
use crate::app::Feed;
use crate::hsauth::testkit::{client as fake_client, Fake};
use crate::net::ChatEvent;
use crate::special;
use heatsync_core::social::Contact;
use serde_json::json;
use std::time::{Duration, Instant};

/// a live-mode app whose heatsync login answers from `f`.
fn live(f: &Arc<Fake>) -> App {
    let mut a = special::tests::app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.hs = Some(fake_client(f));
    a
}

/// the one answer a spawned call sends back.
fn answer(a: &App) -> Msg {
    a.special
        .social_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("the call answered")
}

/// what the fake server saw, as (method, path after the host).
fn seen(f: &Arc<Fake>) -> Vec<(String, String)> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .map(|r| (r.0.clone(), r.1.replace("https://h.test", "")))
        .collect()
}

/// the whispers tab in front, opened with no login so its history load asks the fake nothing.
fn whispers(a: &mut App, f: &Arc<Fake>) {
    a.hs = None;
    let i = special::add(a, TabKind::Whispers);
    a.hs = Some(fake_client(f));
    a.focus = i;
}

#[test]
fn a_dm_that_landed_is_told_read_when_the_whispers_tab_is_in_front_and_not_before() {
    let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
    let mut a = live(&f);
    a.hs = Some(fake_client(&f));
    dm_landed(&mut a, Some("u_12"), Some("4".into()));
    dm_landed(&mut a, Some("u_12"), Some("4".into()));
    // a chat tab is in front: the thread is not read yet
    tick(&mut a);
    assert!(seen(&f).is_empty(), "{:?}", seen(&f));
    // the whispers tab comes to the front: one call, up to now, for the one thread
    whispers(&mut a, &f);
    tick(&mut a);
    assert!(matches!(answer(&a), Msg::Say(t) if t.is_empty()));
    let s = seen(&f);
    assert_eq!(
        s,
        [("PUT".to_string(), "/api/cli/dm/threads/4/read".to_string())]
    );
    let body = f.seen.lock().unwrap()[0].3.clone().unwrap();
    let at = body["last_read_at"].as_str().unwrap();
    assert!(
        at.len() == 20 && at.ends_with('Z') && at.as_bytes()[10] == b'T',
        "{at}"
    );
    // told once: the next loop has nothing to say
    tick(&mut a);
    assert_eq!(seen(&f).len(), 1);
}

#[test]
fn a_dm_with_no_thread_in_its_frame_has_nothing_to_tell() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    whispers(&mut a, &f);
    dm_landed(&mut a, Some("u_12"), None);
    tick(&mut a);
    assert!(seen(&f).is_empty());
}

fn typing_app(f: &Arc<Fake>) -> App {
    let mut a = live(f);
    a.special.contacts.push(Contact {
        name: "Cat".into(),
        login: "cat".into(),
        id: "u_12".into(),
        dm: true,
    });
    a.mode = InputMode::Insert;
    a
}

fn draft(a: &mut App, text: &str) {
    let n = a.line.text().chars().count();
    a.line.replace_range(0, n, text);
}

#[test]
fn a_dm_being_typed_is_told_to_its_thread_after_a_pause_and_not_again_inside_the_gap() {
    let f = Fake::new(vec![Ok((200, json!({"ok": true}))); 3]);
    let mut a = typing_app(&f);
    dm_landed(&mut a, Some("u_12"), Some("4".into()));
    a.special.sync.unread.clear();
    draft(&mut a, "/dm cat hel");
    typing_due(&mut a, 1_000);
    typing_due(&mut a, 1_200);
    assert!(seen(&f).is_empty(), "inside the pause");
    typing_due(&mut a, 1_500);
    answer(&a);
    assert_eq!(
        seen(&f),
        [(
            "POST".to_string(),
            "/api/cli/dm/threads/4/typing".to_string()
        )]
    );
    // more words right after: the same person is not told again inside the gap
    draft(&mut a, "/dm cat hello there");
    typing_due(&mut a, 2_000);
    typing_due(&mut a, 2_600);
    assert_eq!(seen(&f).len(), 1);
    // after it, they are
    draft(&mut a, "/dm cat hello there friend");
    typing_due(&mut a, 6_000);
    typing_due(&mut a, 6_500);
    answer(&a);
    assert_eq!(seen(&f).len(), 2);
}

#[test]
fn only_a_dm_line_to_someone_you_can_dm_is_told() {
    let f = Fake::new(vec![]);
    let mut a = typing_app(&f);
    dm_landed(&mut a, Some("u_12"), Some("4".into()));
    a.special.sync.unread.clear();
    // an ordinary line, a whisper, a name nobody knows, a dm with no words yet
    for text in ["hello", "/w cat hi", "/dm ghost hi", "/dm cat "] {
        draft(&mut a, text);
        typing_due(&mut a, 1_000);
        typing_due(&mut a, 2_000);
    }
    // and a dm line while not typing at all
    a.mode = InputMode::Normal;
    draft(&mut a, "/dm cat hi");
    typing_due(&mut a, 3_000);
    typing_due(&mut a, 4_000);
    assert!(seen(&f).is_empty(), "{:?}", seen(&f));
}

#[test]
fn a_person_with_no_thread_known_is_looked_up_once_and_then_told() {
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"threads": [
                {"id": "3", "is_group": true, "members": [{"user_id": "u_12"}, {"user_id": "u_9"}]},
                {"id": "8", "is_group": false, "members": [{"user_id": "u_me"}, {"user_id": "u_12"}]},
            ]}),
        )),
        Ok((200, json!({"ok": true}))),
        Ok((200, json!({"ok": true}))),
    ]);
    let mut a = typing_app(&f);
    draft(&mut a, "/dm cat hi");
    typing_due(&mut a, 1_000);
    typing_due(&mut a, 1_500);
    let m = answer(&a);
    let Msg::Thread {
        person,
        thread,
        say,
    } = &m
    else {
        panic!("the lookup names the thread")
    };
    assert_eq!(
        (person.as_str(), thread.as_str(), say.as_str()),
        ("u_12", "8", "")
    );
    a.special.social_tx.send(m).unwrap();
    crate::talk::drain(&mut a);
    assert_eq!(
        seen(&f),
        [
            ("GET".to_string(), "/api/cli/dm/threads".to_string()),
            (
                "POST".to_string(),
                "/api/cli/dm/threads/8/typing".to_string()
            )
        ]
    );
    // the thread is known now: the next one needs no list
    draft(&mut a, "/dm cat hi there");
    typing_due(&mut a, 6_000);
    typing_due(&mut a, 6_500);
    answer(&a);
    assert_eq!(seen(&f).len(), 3);
    assert_eq!(seen(&f)[2].1, "/api/cli/dm/threads/8/typing");
}

#[test]
fn a_person_the_list_has_no_thread_for_is_not_asked_again_inside_a_minute() {
    let f = Fake::new(vec![Ok((200, json!({"threads": []})))]);
    let mut a = typing_app(&f);
    draft(&mut a, "/dm cat hi");
    typing_due(&mut a, 1_000);
    typing_due(&mut a, 1_500);
    answer(&a);
    draft(&mut a, "/dm cat hi again");
    typing_due(&mut a, 6_000);
    typing_due(&mut a, 6_500);
    assert_eq!(seen(&f).len(), 1, "no second list inside the minute");
}

#[test]
fn a_login_to_renew_says_so_once_and_signs_nobody_out_and_an_older_server_says_nothing() {
    let old = json!({"error_code": "consent_outdated"});
    let f = Fake::new(vec![
        Ok((403, old.clone())),
        Ok((403, old)),
        Ok((404, json!({}))),
    ]);
    let mut a = live(&f);
    a.hs = Some(fake_client(&f));
    // the first refusal speaks
    opened(&mut a, "k3x9");
    let Msg::Say(first) = answer(&a) else {
        panic!("a line")
    };
    assert!(first.contains("log in again to allow this"), "{first}");
    assert!(!crate::hsauth::is_logged_out(&first), "{first}");
    assert!(a.hs.is_some(), "never signed out for it");
    // the second is silent, so is a 404 from an older server
    opened(&mut a, "b2");
    assert!(matches!(answer(&a), Msg::Say(t) if t.is_empty()));
    opened(&mut a, "c3");
    assert!(matches!(answer(&a), Msg::Say(t) if t.is_empty()));
    assert!(a.hs.is_some());
}

#[test]
fn a_missing_permission_is_said_in_the_words_of_every_other_refusal() {
    let f = Fake::new(vec![Ok((
        403,
        json!({"error": "no", "error_code": "scope_missing"}),
    ))]);
    let mut a = live(&f);
    whispers(&mut a, &f);
    dm_landed(&mut a, None, Some("4".into()));
    tick(&mut a);
    let Msg::Say(t) = answer(&a) else {
        panic!("a line")
    };
    assert_eq!(
        t,
        tr("input.social_no_read_scope"),
        "an account route needs the account scope"
    );
}

#[test]
fn every_whisper_and_dm_is_marked_read_with_the_key_and_the_counts_are_said() {
    let f = Fake::new(vec![
        // press 1: three whispers, then two of three dm threads have unread lines
        Ok((200, json!({"success": true, "marked": 3}))),
        Ok((
            200,
            json!({"threads": [
                {"id": 4, "unread_count": "2"},
                {"id": 9, "unread_count": 0},
                {"id": 5, "unread_count": 1},
            ]}),
        )),
        Ok((200, json!({"ok": true}))),
        Ok((200, json!({"ok": true}))),
        // press 2: nothing of either
        Ok((200, json!({"success": true, "marked": 0}))),
        Ok((200, json!({"threads": [{"id": 4, "unread_count": 0}]}))),
        // press 3: only dms
        Ok((200, json!({"success": true, "marked": 0}))),
        Ok((200, json!({"threads": [{"id": 4, "unread_count": 7}]}))),
        Ok((200, json!({"ok": true}))),
        // press 4: an older server has neither route
        Ok((404, json!({}))),
        Ok((404, json!({}))),
    ]);
    let mut a = live(&f);
    a.mode = InputMode::Normal;
    // not on the whispers tab: it says where the key works and asks nothing
    crate::input::handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('U'),
            crossterm::event::KeyModifiers::SHIFT,
        ),
    );
    assert_eq!(a.status.as_deref(), Some(tr("devsync.only_whispers")));
    assert!(seen(&f).is_empty());
    whispers(&mut a, &f);
    a.mode = InputMode::Normal;
    let press = |a: &mut App| {
        crate::input::handle_key(
            a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('U'),
                crossterm::event::KeyModifiers::SHIFT,
            ),
        )
    };
    press(&mut a);
    assert!(
        matches!(answer(&a), Msg::Say(t) if t == "3 whispers marked read · 2 dm threads marked read")
    );
    press(&mut a);
    assert!(matches!(answer(&a), Msg::Say(t) if t == tr("devsync.none")));
    press(&mut a);
    assert!(matches!(answer(&a), Msg::Say(t) if t == "1 dm threads marked read"));
    press(&mut a);
    assert!(
        matches!(answer(&a), Msg::Say(t) if t.is_empty()),
        "an older server: silent"
    );
    let want = |m: &str, p: &str| (m.to_string(), p.to_string());
    assert_eq!(
        seen(&f),
        vec![
            want("POST", "/api/cli/whispers/mark-all-read"),
            want("GET", "/api/cli/dm/threads"),
            want("PUT", "/api/cli/dm/threads/4/read"),
            want("PUT", "/api/cli/dm/threads/5/read"),
            want("POST", "/api/cli/whispers/mark-all-read"),
            want("GET", "/api/cli/dm/threads"),
            want("POST", "/api/cli/whispers/mark-all-read"),
            want("GET", "/api/cli/dm/threads"),
            want("PUT", "/api/cli/dm/threads/4/read"),
            want("POST", "/api/cli/whispers/mark-all-read"),
            want("GET", "/api/cli/dm/threads"),
        ]
    );
    // each thread is read up to now, the way a thread opened is
    let body = f.seen.lock().unwrap()[2].3.clone().unwrap();
    assert!(body["last_read_at"]
        .as_str()
        .is_some_and(|t| t.ends_with('Z')));
}

#[test]
fn a_dm_thread_the_server_refuses_says_why() {
    let f = Fake::new(vec![
        Ok((200, json!({"success": true, "marked": 0}))),
        Ok((200, json!({"threads": [{"id": 4, "unread_count": 2}]}))),
        Ok((
            401,
            json!({"error": "gone", "error_code": "cli_token_invalid"}),
        )),
    ]);
    let mut a = live(&f);
    whispers(&mut a, &f);
    a.mode = InputMode::Normal;
    crate::input::handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('U'),
            crossterm::event::KeyModifiers::SHIFT,
        ),
    );
    assert!(matches!(answer(&a), Msg::Say(t) if !t.is_empty() && t != tr("devsync.none")));
}

#[test]
fn a_post_is_clicked_once_a_minute_however_often_it_is_opened() {
    let f = Fake::new(vec![Ok((200, json!({"success": true}))); 2]);
    let mut a = live(&f);
    opened(&mut a, "k3x9");
    answer(&a);
    opened(&mut a, "k3x9");
    opened(&mut a, "a/b");
    opened(&mut a, "");
    opened(&mut a, "z1");
    answer(&a);
    assert_eq!(
        seen(&f),
        [
            (
                "POST".to_string(),
                "/api/cli/messages/k3x9/heat".to_string()
            ),
            ("POST".to_string(), "/api/cli/messages/z1/heat".to_string())
        ]
    );
}

#[test]
fn opening_the_replies_of_a_feed_post_counts_one_click_and_a_chat_line_counts_none() {
    use heatsync_core::scroll;
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live(&f);
    let i = special::add(&mut a, TabKind::Feed);
    let mk = |id: &str, parent: &str| {
        let mut m = crate::sendmark::stand_in(heatsync_core::Platform::Twitch, "x", "amy", "hi", 1);
        m.extra.send = None;
        m.id = Some(id.into());
        if !parent.is_empty() {
            m.reply_to = Some("amy".into());
            m.extra.parent = parent.into();
            m.extra.root = parent.into();
        }
        m
    };
    a.channels[i].deliver(mk("k3x9", ""));
    a.channels[i].deliver(mk("k3xa", "k3x9"));
    a.focus = i;
    let ch = &a.channels[i];
    a.cursor = scroll::abs_of(ch.seq, ch.messages.len(), 0);
    crate::thread::open(&mut a);
    assert_eq!(a.thread.as_deref(), Some("k3x9"));
    answer(&a);
    assert_eq!(
        seen(&f),
        [(
            "POST".to_string(),
            "/api/cli/messages/k3x9/heat".to_string()
        )]
    );
    // a chat room's thread is not a post: nothing is sent
    a.thread = None;
    let chat = a
        .channels
        .iter()
        .position(|c| c.kind == TabKind::Channel)
        .unwrap();
    a.channels[chat].deliver(mk("c1", ""));
    a.channels[chat].deliver(mk("c2", "c1"));
    a.focus = chat;
    let ch = &a.channels[chat];
    a.cursor = scroll::abs_of(ch.seq, ch.messages.len(), 0);
    crate::thread::open(&mut a);
    assert_eq!(a.thread.as_deref(), Some("c1"));
    assert_eq!(seen(&f).len(), 1);
}

#[test]
fn nothing_is_told_for_a_bare_name_and_a_line_sent_or_cleared_or_left_before_the_pause_is_never_told(
) {
    let f = Fake::new(vec![]);
    let mut a = typing_app(&f);
    dm_landed(&mut a, Some("u_12"), Some("4".into()));
    a.special.sync.unread.clear();
    // a name with no words after it (and one with only spaces) is no dm yet
    for text in ["/dm cat", "/dm cat   "] {
        draft(&mut a, text);
        typing_due(&mut a, 1_000);
        typing_due(&mut a, 2_000);
    }
    // words, then the box is cleared (sent, or wiped) inside the pause
    draft(&mut a, "/dm cat hel");
    typing_due(&mut a, 10_000);
    draft(&mut a, "");
    typing_due(&mut a, 10_200);
    typing_due(&mut a, 11_000);
    // words, then esc to normal mode inside the pause
    draft(&mut a, "/dm cat hello");
    typing_due(&mut a, 20_000);
    a.mode = InputMode::Normal;
    typing_due(&mut a, 20_200);
    typing_due(&mut a, 21_000);
    assert!(seen(&f).is_empty(), "{:?}", seen(&f));
}

fn contact(a: &mut App, name: &str, id: &str) {
    a.special.contacts.push(Contact {
        name: name.into(),
        login: name.into(),
        id: id.into(),
        dm: true,
    });
}

fn typing(a: &mut App, id: &str) {
    special::event(a, ChatEvent::DmTyping(id.into()));
}

// the site shows "typing…" for a thread's other side for three seconds; the terminal says it in the
// footer's passive word while the whispers tab is in front, with the person's name when it knows it
#[test]
fn someone_typing_in_a_dm_is_said_while_the_whispers_tab_is_in_front() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    contact(&mut a, "cat", "u_12");
    whispers(&mut a, &f);
    assert_eq!(typing_note(&a), None);
    typing(&mut a, "u_12");
    assert_eq!(typing_note(&a), Some(trf("dm.typing", &[("name", "cat")])));
    // somebody who is not a contact: the site's bare word
    typing(&mut a, "u_99");
    assert_eq!(typing_note(&a), Some(tr("dm.typing_some").to_string()));
    // another tab in front: nothing said
    a.focus = a
        .channels
        .iter()
        .position(|c| c.kind == TabKind::Channel)
        .unwrap();
    assert_eq!(typing_note(&a), None);
}

#[test]
fn your_own_typing_told_back_is_not_shown() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    whispers(&mut a, &f);
    a.special.my_id = Some("u_me".into());
    typing(&mut a, "u_me");
    assert_eq!(typing_note(&a), None);
}

#[test]
fn the_typing_note_runs_out_after_three_seconds_and_asks_for_a_redraw() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    whispers(&mut a, &f);
    typing(&mut a, "u_12");
    assert!(!tick(&mut a), "still fresh");
    assert!(typing_note(&a).is_some());
    // told 3s ago
    a.special.sync.heard.as_mut().unwrap().1 = now_ms() - TYPING_SHOWN_MS;
    assert!(tick(&mut a), "ran out: draw again");
    assert_eq!(typing_note(&a), None);
    assert!(!tick(&mut a), "nothing left to run out");
}

/// the feed tab open, behind a chat tab, with no login while it opens so nothing else is asked.
fn feed_behind(a: &mut App, f: &Arc<Fake>) -> usize {
    a.hs = None;
    let i = special::add(a, TabKind::Feed);
    a.hs = Some(fake_client(f));
    a.focus = a.channels.len() - 1;
    assert_ne!(a.focus, i);
    i
}

#[test]
fn what_came_in_while_away_is_said_lights_the_feed_and_is_read_once_the_feed_is_in_front() {
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"mentions": 1, "op_replies": 2, "re_replies": 0, "feedback_fixed": 3, "total": 6, "count": 6, "truncated": false}),
        )),
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"success": true}))),
    ]);
    let mut a = live(&f);
    let feed = feed_behind(&mut a, &f);
    away(&a);
    let m = answer(&a);
    a.special.social_tx.send(m).unwrap();
    talk::drain(&mut a);
    let said = a.status.clone().unwrap_or_default();
    assert!(said.contains(": 2") && said.contains(": 1"), "{said}");
    assert_eq!(
        a.channels[feed].unread(),
        heatsync_core::Unread::Ping,
        "the feed tab lights"
    );
    assert_eq!(
        seen(&f),
        [("GET".to_string(), "/api/cli/notifications".to_string())]
    );
    // a chat tab in front: nothing is read yet
    tick(&mut a);
    assert_eq!(seen(&f).len(), 1);
    // the feed comes to the front: the two kinds it counted are read, fixed feedback (never said here) is not
    a.focus = feed;
    tick(&mut a);
    assert!(matches!(answer(&a), Msg::Say(t) if t.is_empty()));
    let calls = f.seen.lock().unwrap().clone();
    let read: Vec<_> = calls[1..]
        .iter()
        .map(|c| (c.1.replace("https://h.test", ""), c.3.clone().unwrap()))
        .collect();
    assert_eq!(
        read,
        [
            (
                "/api/cli/notifications/mark-read".to_string(),
                json!({"type": "op"})
            ),
            (
                "/api/cli/notifications/mark-read".to_string(),
                json!({"type": "mentions"})
            ),
        ]
    );
    // once: the next loop with the feed in front has nothing to tell
    tick(&mut a);
    assert_eq!(seen(&f).len(), 3);
}

#[test]
fn nothing_while_away_says_nothing_and_an_older_server_is_silent() {
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"mentions": 0, "op_replies": 0, "re_replies": 0, "total": 0}),
        )),
        Ok((
            404,
            json!({"error": "not found", "path": "/api/cli/notifications"}),
        )),
    ]);
    let mut a = live(&f);
    let feed = feed_behind(&mut a, &f);
    for _ in 0..2 {
        a.status = None;
        away(&a);
        let m = answer(&a);
        a.special.social_tx.send(m).unwrap();
        talk::drain(&mut a);
        assert_eq!(a.status, None);
    }
    assert_eq!(a.channels[feed].unread(), heatsync_core::Unread::None);
    a.focus = feed;
    tick(&mut a);
    assert_eq!(seen(&f).len(), 2, "nothing to mark read");
}

#[test]
fn the_demo_and_a_run_with_no_login_never_ask() {
    let f = Fake::new(vec![]);
    let mut a = live(&f);
    a.hs = None;
    away(&a);
    a.feed = Feed::Mock(heatsync_core::mock::Driver::new());
    a.hs = Some(fake_client(&f));
    away(&a);
    assert!(seen(&f).is_empty());
}
