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
