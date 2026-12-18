use super::*;
use crate::app::{Feed, InputMode};
use crate::hsauth::testkit::{client as fake_client, Fake};
use crate::special;
use serde_json::json;
use std::sync::Arc;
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
fn every_whisper_is_marked_read_with_the_key_and_the_count_is_said() {
    let f = Fake::new(vec![
        Ok((200, json!({"success": true, "marked": 3}))),
        Ok((200, json!({"success": true, "marked": 0}))),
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
    assert!(matches!(answer(&a), Msg::Say(t) if t == "3 whispers marked read"));
    press(&mut a);
    assert!(matches!(answer(&a), Msg::Say(t) if t == tr("devsync.none")));
    press(&mut a);
    assert!(
        matches!(answer(&a), Msg::Say(t) if t.is_empty()),
        "an older server: silent"
    );
    assert!(seen(&f).iter().all(|s| *s
        == (
            "POST".to_string(),
            "/api/cli/whispers/mark-all-read".to_string()
        )));
}
