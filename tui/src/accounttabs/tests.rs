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
fn a_bare_youtube_name_in_a_saved_tab_opens_as_a_handle_even_at_video_id_length() {
    // `kripparrian` is 11 characters, the shape of a video id: the account means the channel
    assert_eq!(
        spec(&tab(&[
            (Platform::Twitch, "nl_kripp"),
            (Platform::Youtube, "kripparrian")
        ])),
        "nl_kripp+yt:@kripparrian"
    );
    let mut a = app();
    a.special.tabs.on = true;
    arrived(
        &mut a,
        vec![tab(&[(Platform::Youtube, "kripparrian")])],
        Vec::new(),
        Some(3.0),
    );
    assert!(
        names(&a).contains(&"@kripparrian".to_string()),
        "{:?}",
        names(&a)
    );
}

#[test]
fn with_the_setting_off_a_list_that_arrives_opens_nothing() {
    let mut a = app();
    let before = names(&a);
    arrived(&mut a, list(), Vec::new(), Some(3.0));
    assert_eq!(names(&a), before);
    assert_eq!(a.status, None);
}

#[test]
fn with_the_setting_on_the_tabs_open_behind_the_one_being_read_and_none_is_closed() {
    let mut a = app();
    a.special.tabs.on = true;
    let before = names(&a);
    a.focus = 1;
    arrived(&mut a, list(), Vec::new(), Some(3.0));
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
    arrived(&mut a, list(), Vec::new(), Some(3.0));
    let held = a.channels.len();
    let i = a.channels.iter().position(|c| c.name == "forsen").unwrap();
    a.channels.remove(i);
    a.emotes.remove(i);
    arrived(&mut a, list(), Vec::new(), Some(3.0)); // the reconnect's push: the same revision
    assert_eq!(a.channels.len(), held - 1, "it stays closed");
    arrived(&mut a, list(), Vec::new(), Some(4.0)); // another app saved: a newer list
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
    arrived(&mut a, list(), Vec::new(), Some(9.0));
    assert!(a.channels.iter().any(|c| c.name == "forsen"));
    // asking again for the same list opens nothing new, and says so
    pull(&mut a);
    arrived(&mut a, list(), Vec::new(), Some(9.0));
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

// ---- writing the list back ------------------------------------------------------------------------

mod write {
    use super::*;
    use crate::app::Feed;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn raw() -> Vec<Raw> {
        [
            json!({"id": "xqc", "twitch": "xqc", "kick": "xqc", "kickExplicit": true,
                "sendTargets": {"twitch": true}}),
            json!({"id": "forsen", "twitch": "forsen", "theirs": [1]}),
            json!({"id": "odd", "youtube": "{not a channel}"}),
        ]
        .iter()
        .map(|v| v.as_object().unwrap().clone())
        .collect()
    }

    /// a logged-in run with the setting on and the account's list read (revision 3).
    fn answered(f: &Arc<Fake>) -> App {
        let mut a = app();
        a.feed = Feed::Live {
            rx: mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        a.special.tabs.on = true;
        arrived(&mut a, list(), raw(), Some(3.0));
        a
    }

    fn put_done_wait(a: &mut App) {
        let m = a
            .special
            .social_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the write answered");
        a.special.social_tx.send(m).unwrap();
        crate::talk::drain(a);
    }

    fn seen(f: &Arc<Fake>) -> Vec<(String, String, Option<Value>)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
            .collect()
    }

    fn ok(list: Vec<Raw>, rev: u64) -> Result<(u16, Value), String> {
        Ok((200, json!({"channels": list, "rev": rev})))
    }

    #[test]
    fn nothing_is_written_before_the_account_has_said_what_it_holds_or_with_the_setting_off() {
        let f = Fake::new(vec![]);
        let mut a = app();
        a.hs = Some(client(&f));
        a.feed = Feed::Live {
            rx: mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.special.tabs.on = true;
        crate::input::open_channel(&mut a, "newone");
        sync(&mut a);
        assert!(!a.special.tabs.saving);
        a.special.tabs.on = false;
        arrived(&mut a, list(), raw(), Some(3.0));
        crate::input::open_channel(&mut a, "another");
        sync(&mut a);
        assert!(seen(&f).is_empty());
    }

    #[test]
    fn a_tab_opened_here_is_one_new_entry_on_the_list_the_account_holds_and_goes_once() {
        let f = Fake::new(vec![]);
        let mut a = answered(&f);
        crate::input::open_channel(&mut a, "kick:fresh");
        let mut sent = raw();
        sent.push(
            json!({"id": "fresh", "twitch": "", "kick": "fresh", "youtube": "", "kickExplicit": true})
                .as_object()
                .unwrap()
                .clone(),
        );
        let want = sent.clone();
        *f.replies.lock().unwrap() = vec![ok(sent, 4)];
        sync(&mut a);
        assert!(a.special.tabs.saving, "one write is out");
        sync(&mut a);
        put_done_wait(&mut a);
        let s = seen(&f);
        assert_eq!(s.len(), 1, "a second tick does not send a second write");
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("PUT", "/api/cli/multichat")
        );
        let body = s[0].2.clone().unwrap();
        assert_eq!(body["rev"], 3, "the revision it was built on");
        let sent: Vec<Raw> = serde_json::from_value(body["channels"].clone()).unwrap();
        assert_eq!(sent.len(), 4);
        assert_eq!(
            sent[..3],
            raw()[..],
            "every entry that was there goes back as it came"
        );
        assert_eq!(sent[3]["id"], "fresh");
        assert_eq!(a.special.tabs.rev, Some(4.0));
        sync(&mut a);
        assert_eq!(seen(&f).len(), 1, "nothing more to say");
        // the server's echo of our own write is not news
        let before = a.channels.len();
        arrived(&mut a, vec![], want, Some(4.0));
        assert_eq!(a.channels.len(), before);
    }

    #[test]
    fn the_tabs_a_list_opens_here_are_not_written_back_and_a_closed_tab_comes_off() {
        let mut left = raw();
        left.retain(|e| e["id"] != "forsen");
        let f = Fake::new(vec![ok(left.clone(), 4)]);
        let mut a = answered(&f);
        sync(&mut a);
        assert!(
            seen(&f).is_empty(),
            "the tabs the list opened are the account's already"
        );
        let i = a.channels.iter().position(|c| c.name == "forsen").unwrap();
        a.channels.remove(i);
        a.emotes.remove(i);
        sync(&mut a);
        put_done_wait(&mut a);
        let body = seen(&f)[0].2.clone().unwrap();
        let ids: Vec<&str> = body["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            ["xqc", "odd"],
            "its entry is gone, the one this app cannot read stays"
        );
        assert_eq!(body["channels"][0]["sendTargets"], json!({"twitch": true}));
    }

    #[test]
    fn a_refused_write_takes_the_list_the_server_holds_opens_its_tabs_and_tries_again_once() {
        let mut theirs = raw();
        theirs.push(
            json!({"id": "pokimane", "twitch": "pokimane"})
                .as_object()
                .unwrap()
                .clone(),
        );
        let mut mine = theirs.clone();
        mine.push(
            json!({"id": "fresh", "twitch": "", "kick": "fresh", "youtube": "", "kickExplicit": true})
                .as_object()
                .unwrap()
                .clone(),
        );
        let f = Fake::new(vec![
            Ok((
                409,
                json!({"error": "stale", "error_code": "rev_conflict", "channels": theirs, "rev": 8}),
            )),
            ok(mine, 9),
        ]);
        let mut a = answered(&f);
        crate::input::open_channel(&mut a, "kick:fresh");
        sync(&mut a);
        put_done_wait(&mut a);
        assert!(
            a.channels.iter().any(|c| c.name == "pokimane"),
            "their tab opened here"
        );
        assert_eq!(a.special.tabs.rev, Some(8.0));
        sync(&mut a);
        put_done_wait(&mut a);
        let s = seen(&f);
        assert_eq!(s.len(), 2);
        assert_eq!(
            s[1].2.as_ref().unwrap()["rev"],
            8,
            "again, on the list it holds now"
        );
        assert_eq!(
            s[1].2.as_ref().unwrap()["channels"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
        assert_eq!(a.special.tabs.rev, Some(9.0));
        assert_ne!(a.status.as_deref(), Some(tr("tabsync.conflict")));
    }

    #[test]
    fn a_second_refusal_in_a_row_stops_and_says_so() {
        let refused = |rev: u64| {
            Ok((
                409,
                json!({"error": "stale", "error_code": "rev_conflict", "channels": raw(), "rev": rev}),
            ))
        };
        let f = Fake::new(vec![refused(8), refused(9)]);
        let mut a = answered(&f);
        crate::input::open_channel(&mut a, "newone");
        sync(&mut a);
        put_done_wait(&mut a);
        sync(&mut a);
        put_done_wait(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("tabsync.conflict")));
        sync(&mut a);
        assert!(!a.special.tabs.saving);
        assert_eq!(seen(&f).len(), 2, "no third try");
    }

    #[test]
    fn a_failed_write_says_why_waits_and_never_ends_the_login() {
        let f = Fake::new(vec![Ok((
            403,
            json!({"error": "log in again to save your tabs", "error_code": "consent_outdated"}),
        ))]);
        let mut a = answered(&f);
        crate::input::open_channel(&mut a, "newone");
        sync(&mut a);
        put_done_wait(&mut a);
        assert_eq!(a.status.as_deref(), Some("log in again to save your tabs"));
        assert!(a.hs.is_some());
        sync(&mut a);
        assert!(!a.special.tabs.saving, "it waits before it tries again");
        assert_eq!(seen(&f).len(), 1);
    }

    #[test]
    fn an_account_with_no_list_is_written_to_once_it_has_said_so_and_with_no_revision() {
        let f = Fake::new(vec![]);
        let mut a = app();
        a.feed = Feed::Live {
            rx: mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(&f));
        a.special.tabs.on = true;
        none(&mut a);
        sync(&mut a);
        assert!(
            seen(&f).is_empty(),
            "the tabs you had are yours until you change them"
        );
        let one: Vec<Raw> = vec![
            json!({"id": "newone", "twitch": "newone", "kick": "", "youtube": ""})
                .as_object()
                .unwrap()
                .clone(),
        ];
        *f.replies.lock().unwrap() = vec![ok(one, 1)];
        crate::input::open_channel(&mut a, "newone");
        sync(&mut a);
        put_done_wait(&mut a);
        let body = seen(&f)[0].2.clone().unwrap();
        assert!(body.get("rev").is_none());
        assert_eq!(body["channels"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn with_no_login_a_change_waits_and_nothing_breaks() {
        let f = Fake::new(vec![]);
        let mut a = answered(&f);
        a.hs = None;
        crate::input::open_channel(&mut a, "newone");
        sync(&mut a);
        assert!(!a.special.tabs.saving);
        assert!(seen(&f).is_empty());
    }
}
