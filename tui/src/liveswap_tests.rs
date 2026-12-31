use super::*;
use crate::special::tests::app;
use std::sync::mpsc::channel;

fn held(user: &str, access: &str) -> Held {
    // a login pasted by hand: nothing to renew, so nothing here reaches a network
    grant::plain(user, access)
}

fn send(a: &mut App, c: Change) {
    let (tx, rx) = channel();
    tx.send(c).unwrap();
    a.logins = Some(rx);
    drain(a);
}

#[test]
fn a_first_twitch_login_gets_a_sender_and_a_notice() {
    let mut a = app();
    assert!(a.twitch_tx.is_none() && a.twitch_src.is_none());
    send(&mut a, Change::Twitch(held("Amy", "A1")));
    assert!(a.twitch_tx.is_some() && a.twitch_notes.is_some());
    assert_eq!(a.twitch_src.as_ref().unwrap().creds().1, "A1");
    assert_eq!(a.status.as_deref(), Some("signed in to twitch as Amy"));
    assert!(a.me_twitch.iter().any(|n| n == "Amy") && a.me.iter().any(|n| n == "Amy"));
    assert!(a.kick_tx.is_none(), "the other platform is not touched");
}

#[test]
fn a_different_login_replaces_the_one_in_hand_and_starts_the_connection_over() {
    let mut a = app();
    send(&mut a, Change::Twitch(held("amy", "A1")));
    let src = a.twitch_src.clone().unwrap();
    let before = src.epoch();
    a.status = None;
    send(&mut a, Change::Twitch(held("bob", "B1")));
    assert_eq!(src.creds(), ("bob".to_string(), "B1".to_string()));
    assert!(
        src.epoch() > before,
        "the connection made with amy's is told"
    );
    assert_eq!(a.status.as_deref(), Some("signed in to twitch as bob"));
    assert!(a.me_twitch.iter().all(|n| n != "amy") && a.me_twitch.iter().any(|n| n == "bob"));
    assert!(a.me.iter().all(|n| n != "amy"));
    assert!(std::sync::Arc::ptr_eq(&src, a.twitch_src.as_ref().unwrap()));
}

#[test]
fn the_login_already_held_says_nothing() {
    let mut a = app();
    send(&mut a, Change::Kick(held("kim", "K1")));
    let src = a.kick_src.clone().unwrap();
    a.status = None;
    send(&mut a, Change::Kick(held("kim", "K1")));
    assert!(a.status.is_none());
    assert_eq!(src.epoch(), 0);
}

#[test]
fn a_kick_login_with_no_name_still_says_it_signed_in() {
    let mut a = app();
    send(&mut a, Change::Kick(held("", "K1")));
    assert_eq!(a.status.as_deref(), Some("signed in to kick"));
    assert!(a.kick_tx.is_some() && a.kick_notes.is_some());
    assert!(a.me_kick.is_empty());
}

#[test]
fn a_renewal_made_in_another_terminal_is_used_quietly() {
    let mut a = app();
    let old = Held {
        refresh: Some("R1".into()),
        expires: "2020-01-01T00:00:00.000Z".into(), // long past: due
        ..held("amy", "A1")
    };
    send(&mut a, Change::Twitch(old));
    let src = a.twitch_src.clone().unwrap();
    a.status = None;
    let renewed = Held {
        refresh: Some("R2".into()),
        expires: "2030-01-01T00:00:00.000Z".into(),
        ..held("amy", "A2")
    };
    send(&mut a, Change::Twitch(renewed));
    assert_eq!(src.creds().1, "A2", "the newer token is the one used");
    assert_eq!(src.epoch(), 0, "no connection starts over for a renewal");
    assert!(a.status.is_none(), "and nothing is said");
}

#[test]
fn a_login_is_never_taken_off_by_a_change_that_is_not_one() {
    let mut a = app();
    send(&mut a, Change::Twitch(held("amy", "A1")));
    let src = a.twitch_src.clone().unwrap();
    send(&mut a, Change::Unreadable("token"));
    assert_eq!(src.creds().1, "A1");
    assert!(!src.is_gone());
    assert!(a.twitch_tx.is_some());
}

#[test]
fn a_heatsync_login_signs_the_socket_in_again_and_says_so() {
    let mut a = app();
    let (tx, rx) = channel();
    a.out = Some(tx);
    let s = Session::new(
        "hscli_T1".into(),
        hsauth::DEFAULT_BASE.into(),
        String::new(),
    );
    send(&mut a, Change::Heatsync(s.clone()));
    assert!(a.hs.as_ref().unwrap().holds(&s));
    assert!(a.special.ws_cli);
    assert!(matches!(
        rx.try_recv(),
        Ok(Outbound::Token(Some(t))) if t == "hscli_T1"
    ));
    assert_eq!(a.status.as_deref(), Some("signed in to heatsync"));
    // the same login again: nothing more is sent
    a.status = None;
    send(&mut a, Change::Heatsync(s));
    assert!(rx.try_recv().is_err() && a.status.is_none());
}

#[test]
fn a_login_made_by_the_login_command_reaches_the_app_with_tabs_and_box_kept() {
    // the whole way: written the way `login twitch` writes it, seen by the file watch, taken in
    use crate::grant::{FileStore, Store};
    let d = std::env::temp_dir().join(format!("hs-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let mut t =
        crate::livelogin::Tracker::new(d.join("token"), d.join("session"), Default::default());
    let mut a = app();
    a.input = "half a thought".into();
    let tabs = a.channels.len();
    let h = Held {
        refresh: None,
        ..crate::grant::plain("amy", "A1")
    };
    FileStore(d.join("token"))
        .save(Platform::Twitch, &h)
        .unwrap();
    let mut found = t.look();
    found.extend(t.look());
    let (tx, rx) = channel();
    for c in found {
        tx.send(c).unwrap();
    }
    a.logins = Some(rx);
    drain(&mut a);
    assert_eq!(a.twitch_src.as_ref().unwrap().creds().1, "A1");
    assert_eq!(a.status.as_deref(), Some("signed in to twitch as amy"));
    assert_eq!(a.channels.len(), tabs);
    assert_eq!(a.input, "half a thought");
    let _ = std::fs::remove_dir_all(&d);
}
