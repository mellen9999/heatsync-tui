use super::*;
use crate::app::Feed;
use crate::hsauth::testkit::{client as fake_client, Fake};
use crate::special;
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
    dm_landed(&mut a, Some("4".into()));
    dm_landed(&mut a, Some("4".into()));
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
    dm_landed(&mut a, None);
    tick(&mut a);
    assert!(seen(&f).is_empty());
}

#[test]
fn a_missing_permission_is_said_in_the_words_of_every_other_refusal() {
    let f = Fake::new(vec![Ok((
        403,
        json!({"error": "no", "error_code": "scope_missing"}),
    ))]);
    let mut a = live(&f);
    whispers(&mut a, &f);
    dm_landed(&mut a, Some("4".into()));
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
