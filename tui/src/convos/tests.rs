use super::*;
use crate::feedact::tests::{on_a_post, said, seen};
use crate::hsauth::testkit::Fake;
use crate::net::ChatEvent;
use crate::special;
use crossterm::event::KeyEvent;
use heatsync_core::proto::{self, Event};
use heatsync_core::social::{Next, Page};
use serde_json::json;

fn key(a: &mut App, c: KeyCode) {
    crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

fn frame(a: &mut App, v: serde_json::Value) {
    match proto::parse(&v.to_string()) {
        Event::Special(s) => special::event(a, ChatEvent::Special(s)),
        Event::Echo(e) => special::event(a, ChatEvent::Echo(e)),
        _ => panic!("not a whispers frame"),
    }
}

fn whisper(a: &mut App, id: &str, login: &str, text: &str) {
    frame(
        a,
        json!({"type": "whisper:new", "from_twitch_id": id, "from_twitch_login": login,
               "from_display_name": login, "content": text}),
    );
}

/// a live app on its whispers tab: bob's line, yours to bob, amy's; the list has both (amy newest, two of
/// hers unread), bob's conversation read to its start, amy's never loaded.
fn on_whispers(f: &std::sync::Arc<Fake>) -> App {
    let mut a = on_a_post(f, false);
    // the tab opens with no login, so it asks for no history: the test hands it the list below
    let hs = a.hs.take();
    let i = special::add(&mut a, TabKind::Whispers);
    a.hs = hs;
    a.focus = i;
    whisper(&mut a, "42", "bob", "hi from bob");
    frame(
        &mut a,
        json!({"type": "whisper:sent", "id": 9, "to_twitch_id": "42", "content": "hi bob"}),
    );
    whisper(&mut a, "43", "amy", "hi from amy");
    let l = social::inbox(
        Some(&json!({"conversations": [
            {"other_twitch_id": "43", "other_twitch_login": "amy", "content": "hi from amy",
             "created_at": "2026-10-04T20:00:09.000Z", "unread_count": 2},
            {"other_twitch_id": "42", "other_twitch_login": "bob", "content": "hi bob",
             "created_at": "2026-10-04T20:00:05.000Z"}]})),
        None,
    );
    a.special.pages = Some(
        l.iter()
            .map(|c| Page {
                who: c.who.clone(),
                next: if c.who.login == "bob" {
                    Next::Done
                } else {
                    Next::Unloaded
                },
            })
            .collect(),
    );
    a.special.inbox = Some(l);
    a.mode = InputMode::Normal;
    a
}

fn shown(a: &App) -> Vec<String> {
    let f = a.search.on.as_ref().expect("a conversation is open");
    a.channels[a.focus]
        .messages
        .iter()
        .filter(|m| f.test(m))
        .map(|m| m.text.clone())
        .collect()
}

fn text(rows: &[Line]) -> Vec<String> {
    rows.iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

#[test]
fn w_lists_the_conversations_and_enter_shows_one_both_ways_and_typing_goes_to_them() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = on_whispers(&f);
    // not on the whispers tab: it says where the key works
    let here = a.focus;
    a.focus = (here + 1) % a.channels.len();
    key(&mut a, KeyCode::Char('w'));
    assert_eq!(a.status.as_deref(), Some(tr("convos.only_whispers")));
    assert_eq!(a.mode, InputMode::Normal);
    a.focus = here;
    key(&mut a, KeyCode::Char('w'));
    assert_eq!(a.mode, InputMode::Convos);
    let rows = text(&lines(&a, 60, 10));
    assert_eq!(rows.len(), 3, "the head and two conversations: {rows:?}");
    assert!(rows[0].contains(&trf("convos.head", &[("n", "2")])));
    assert!(
        rows[1].contains("amy") && rows[1].contains(&trf("convos.unread", &[("n", "2")])),
        "newest first, with what is unread: {rows:?}"
    );
    assert!(rows[2].contains("bob") && rows[2].contains("hi bob"));
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.mode, InputMode::Normal);
    assert_eq!(
        shown(&a),
        ["hi from bob", "hi bob"],
        "yours and theirs, not amy's"
    );
    assert!(seen(&f).is_empty(), "read to its start: nothing to ask for");
    // what is typed now goes to bob, by the route bob is on
    assert!(special::send(&mut a, TabKind::Whispers, "yo", None));
    said(&mut a);
    let s = seen(&f);
    assert_eq!(
        (s[0].0.as_str(), s[0].1.as_str()),
        ("POST", "/api/cli/twitch/whisper")
    );
    assert_eq!(s[0].2.as_ref().unwrap()["to_user_id"], "42");
    // esc: every conversation again, and typing asks who to again
    key(&mut a, KeyCode::Esc);
    assert!(a.search.on.is_none() && a.search.with.is_none());
    assert!(!special::send(&mut a, TabKind::Whispers, "yo", None));
    assert_eq!(a.status.as_deref(), Some(tr("special.say_who")));
}

#[test]
fn a_conversation_never_loaded_is_asked_for_when_opened_and_its_unread_is_read() {
    let f = Fake::new(vec![Ok((
        200,
        json!({"messages": [{"from_twitch_id": "43", "from_twitch_login": "amy", "content": "older from amy",
                             "created_at": "2026-10-04T19:00:00.000Z"}]}),
    ))]);
    let mut a = on_whispers(&f);
    key(&mut a, KeyCode::Char('w'));
    key(&mut a, KeyCode::Enter);
    said(&mut a);
    assert_eq!(seen(&f)[0].1, "/api/cli/whispers/43?limit=15");
    assert_eq!(shown(&a), ["older from amy", "hi from amy"]);
    assert_eq!(a.special.inbox.as_ref().unwrap()[0].unread, 0);
}

#[test]
fn a_live_line_moves_its_conversation_up_and_is_unread_unless_it_is_open() {
    let f = Fake::new(vec![]);
    let mut a = on_whispers(&f);
    // bob is open: his new line is read as it lands
    key(&mut a, KeyCode::Char('w'));
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Enter);
    whisper(&mut a, "42", "bob", "still there?");
    let l = a.special.inbox.clone().unwrap();
    assert_eq!(
        (l[0].who.login.as_str(), l[0].last.as_str(), l[0].unread),
        ("bob", "still there?", 0)
    );
    assert_eq!(shown(&a), ["hi from bob", "hi bob", "still there?"]);
    // a new person, while bob is open: on top, one unread
    whisper(&mut a, "44", "cat", "meow");
    let l = a.special.inbox.clone().unwrap();
    assert_eq!(
        (l[0].who.login.as_str(), l[0].unread, l.len()),
        ("cat", 1, 3)
    );
    // your own line told back counts nothing unread
    frame(
        &mut a,
        json!({"type": "whisper:sent", "id": 10, "to_twitch_id": "43", "content": "hey amy"}),
    );
    let l = a.special.inbox.clone().unwrap();
    assert_eq!(
        (l[0].who.login.as_str(), l[0].unread, l[0].last.as_str()),
        ("amy", 2, "hey amy")
    );
}

#[test]
fn the_list_waits_for_the_history_and_needs_a_login() {
    let f = Fake::new(vec![]);
    let mut a = on_whispers(&f);
    a.special.inbox = None;
    key(&mut a, KeyCode::Char('w'));
    assert_eq!(a.status.as_deref(), Some(tr("input.status_working")));
    assert_eq!(a.mode, InputMode::Normal);
    a.special.inbox = Some(Vec::new());
    key(&mut a, KeyCode::Char('w'));
    assert_eq!(a.mode, InputMode::Convos);
    assert_eq!(
        text(&lines(&a, 60, 10))[1].trim(),
        tr("convos.empty"),
        "an empty list says so"
    );
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.mode, InputMode::Convos, "nothing to open");
    key(&mut a, KeyCode::Char('q'));
    assert_eq!(a.mode, InputMode::Normal);
    a.hs = None;
    key(&mut a, KeyCode::Char('w'));
    assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
}
