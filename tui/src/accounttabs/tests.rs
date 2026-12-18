use super::*;
use crate::special::tests::app;
use std::sync::mpsc;

fn tab(parts: &[(Platform, &str)]) -> Vec<(Platform, String)> {
    parts.iter().map(|(p, n)| (*p, n.to_string())).collect()
}

fn names(a: &App) -> Vec<String> {
    a.channels.iter().map(|c| c.name.clone()).collect()
}

fn list() -> Vec<Vec<(Platform, String)>> {
    vec![
        tab(&[(Platform::Twitch, "xqc"), (Platform::Kick, "xqc")]),
        tab(&[(Platform::Twitch, "forsen")]),
        tab(&[(Platform::Youtube, "@SomeName"), (Platform::Kick, "kripp")]),
    ]
}

#[test]
fn a_saved_tab_is_its_channels_joined_the_way_open_takes_them() {
    assert_eq!(
        spec(&tab(&[(Platform::Twitch, "xqc"), (Platform::Kick, "xqc")])),
        "xqc+kick:xqc"
    );
    assert_eq!(
        spec(&tab(&[(Platform::Youtube, "@SomeName")])),
        "yt:@SomeName"
    );
}

#[test]
fn with_the_setting_off_a_list_that_arrives_opens_nothing() {
    let mut a = app();
    let before = names(&a);
    arrived(&mut a, list(), Some(3.0));
    assert_eq!(names(&a), before);
    assert_eq!(a.status, None);
}

#[test]
fn with_the_setting_on_the_tabs_open_behind_the_one_being_read_and_none_is_closed() {
    let mut a = app();
    a.special.tabs.on = true;
    let before = names(&a);
    a.focus = 1;
    arrived(&mut a, list(), Some(3.0));
    let now = names(&a);
    assert_eq!(
        &now[..before.len()],
        &before[..],
        "what was open stays, in place"
    );
    assert!(now.contains(&"forsen".to_string()), "{now:?}");
    assert_eq!(a.focus, 1, "the tab being read is still the one in view");
    assert!(a.status.as_deref().unwrap().contains("from your account"));
}

#[test]
fn a_socket_that_comes_back_with_the_same_list_does_not_open_a_tab_closed_since() {
    let mut a = app();
    a.special.tabs.on = true;
    arrived(&mut a, list(), Some(3.0));
    let held = a.channels.len();
    let i = a.channels.iter().position(|c| c.name == "forsen").unwrap();
    a.channels.remove(i);
    a.emotes.remove(i);
    arrived(&mut a, list(), Some(3.0)); // the reconnect's push: the same revision
    assert_eq!(a.channels.len(), held - 1, "it stays closed");
    arrived(&mut a, list(), Some(4.0)); // another app saved: a newer list
    assert_eq!(a.channels.len(), held, "a newer list is read again");
}

#[test]
fn a_pull_by_hand_reads_the_list_whatever_the_setting_and_says_when_nothing_is_new() {
    let mut a = app();
    let (tx, rx) = mpsc::channel();
    a.out = Some(tx);
    // a guest has no list to ask for
    pull(&mut a);
    assert!(a.status.as_deref().unwrap().contains("login"));
    assert!(rx.try_recv().is_err());
    a.special.ws_cli = true;
    a.status = None;
    pull(&mut a);
    assert!(matches!(rx.try_recv(), Ok(Outbound::TabPull)));
    arrived(&mut a, list(), Some(9.0));
    assert!(a.channels.iter().any(|c| c.name == "forsen"));
    // asking again for the same list opens nothing new, and says so
    pull(&mut a);
    arrived(&mut a, list(), Some(9.0));
    assert!(a.status.as_deref().unwrap().contains("already"));
}

#[test]
fn an_account_with_no_saved_tabs_answers_a_pull_and_stays_quiet_otherwise() {
    let mut a = app();
    none(&mut a);
    assert_eq!(a.status, None);
    a.special.tabs.asked = true;
    none(&mut a);
    assert!(a.status.as_deref().unwrap().contains("no tabs"));
}
