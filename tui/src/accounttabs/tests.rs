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
        tab(&[(Platform::Twitch, "x_7"), (Platform::Kick, "x_7")]),
        tab(&[(Platform::Twitch, "f_one1")]),
        tab(&[(Platform::Youtube, "@SomeName"), (Platform::Kick, "ex_p5")]),
    ]
}

#[test]
fn a_saved_tab_is_its_channels_joined_the_way_open_takes_them() {
    assert_eq!(
        spec(&tab(&[(Platform::Twitch, "x_7"), (Platform::Kick, "x_7")])),
        "x_7+kick:x_7"
    );
    assert_eq!(
        spec(&tab(&[(Platform::Youtube, "@SomeName")])),
        "yt:@SomeName"
    );
}

#[test]
fn a_bare_youtube_name_in_a_saved_tab_opens_as_a_handle_even_at_video_id_length() {
    // `examplename` is 11 characters, the shape of a video id: the account means the channel
    assert_eq!(
        spec(&tab(&[
            (Platform::Twitch, "nl_demo1"),
            (Platform::Youtube, "examplename")
        ])),
        "nl_demo1+yt:@examplename"
    );
    let mut a = app();
    a.special.tabs.on = true;
    arrived(
        &mut a,
        vec![tab(&[(Platform::Youtube, "examplename")])],
        Vec::new(),
        Some(3.0),
    );
    assert!(
        names(&a).contains(&"@examplename".to_string()),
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
    assert!(now.contains(&"f_one1".to_string()), "{now:?}");
    assert_eq!(a.focus, 1, "the tab being read is still the one in view");
    assert!(a.status.as_deref().unwrap().contains("from your account"));
}

#[test]
fn a_socket_that_comes_back_with_the_same_list_does_not_open_a_tab_closed_since() {
    let mut a = app();
    a.special.tabs.on = true;
    arrived(&mut a, list(), Vec::new(), Some(3.0));
    let held = a.channels.len();
    let i = a.channels.iter().position(|c| c.name == "f_one1").unwrap();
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
    assert!(a.channels.iter().any(|c| c.name == "f_one1"));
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
            json!({"id": "x_7", "twitch": "x_7", "kick": "x_7", "kickExplicit": true,
                "sendTargets": {"twitch": true}}),
            json!({"id": "f_one1", "twitch": "f_one1", "theirs": [1]}),
            json!({"id": "odd", "youtube": "{not a channel}"}),
        ]
        .iter()
        .map(|v| v.as_object().unwrap().clone())
        .collect()
    }

    /// a logged-in run with the setting on and the account's list read (revision 3).
    fn answered(f: &Arc<Fake>) -> App {
        answered_with(f, list(), raw())
    }

    fn answered_with(f: &Arc<Fake>, tabs: Vec<Tab>, raw: Vec<Raw>) -> App {
        let mut a = app();
        a.feed = Feed::Live {
            rx: mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        a.special.tabs.on = true;
        arrived(&mut a, tabs, raw, Some(3.0));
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
        let mut back = raw();
        back.iter_mut().for_each(tw::normalize);
        assert_eq!(
            sent[..3],
            back[..],
            "every entry that was there goes back as it came, with the key an app that knows it always writes"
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
        left.retain(|e| e["id"] != "f_one1");
        let f = Fake::new(vec![ok(left.clone(), 4)]);
        let mut a = answered(&f);
        sync(&mut a);
        assert!(
            seen(&f).is_empty(),
            "the tabs the list opened are the account's already"
        );
        let i = a.channels.iter().position(|c| c.name == "f_one1").unwrap();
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
            ["x_7", "odd"],
            "its entry is gone, the one this app cannot read stays"
        );
        assert_eq!(body["channels"][0]["sendTargets"], json!({"twitch": true}));
    }

    #[test]
    fn a_refused_write_takes_the_list_the_server_holds_opens_its_tabs_and_tries_again_once() {
        let mut theirs = raw();
        theirs.push(
            json!({"id": "p_strm_1", "twitch": "p_strm_1"})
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
            a.channels.iter().any(|c| c.name == "p_strm_1"),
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

    // ---- legsOff: a chat taken out of a tab stays out -----------------------------------------------

    fn entry(v: Value) -> Raw {
        v.as_object().unwrap().clone()
    }

    fn pos(a: &App, name: &str) -> usize {
        a.channels.iter().position(|c| c.name == name).unwrap()
    }

    fn sent_list(f: &Arc<Fake>) -> Vec<Raw> {
        let body = seen(f).last().unwrap().2.clone().unwrap();
        serde_json::from_value(body["channels"].clone()).unwrap()
    }

    #[test]
    fn a_chat_taken_out_goes_up_marked_with_what_the_entry_held_and_every_entry_carries_the_key() {
        let f = Fake::new(vec![ok(vec![], 4)]);
        let mut held = raw();
        held[0].insert("legsOff".into(), json!(["tiktok", "youtube"]));
        let mut a = answered_with(&f, list(), held);
        a.manage_cursor = pos(&a, "x_7");
        a.input.clear();
        crate::slots::apply_for_test(&mut a, Platform::Kick);
        sync(&mut a);
        put_done_wait(&mut a);
        let sent = sent_list(&f);
        let x = sent.iter().find(|e| e["id"] == "x_7").unwrap();
        assert_eq!(x["kick"], "");
        assert_eq!(
            x["legsOff"],
            json!(["kick", "youtube", "tiktok"]),
            "kick added; the word this app does not know and the youtube one kept"
        );
        assert!(sent.iter().all(|e| e["legsOff"].is_array()), "{sent:?}");
        let other = sent.iter().find(|e| e["id"] == "f_one1").unwrap();
        assert_eq!(other["legsOff"], json!([]));
        assert_eq!(other["theirs"], json!([1]), "what the entry held goes back");
    }

    #[test]
    fn naming_the_chat_again_takes_it_out_of_the_list() {
        let f = Fake::new(vec![ok(vec![], 4)]);
        let held = vec![entry(
            json!({"id": "x_7", "twitch": "x_7", "kick": "", "youtube": "", "legsOff": ["kick", "tiktok"]}),
        )];
        let mut a = answered_with(&f, vec![tab(&[(Platform::Twitch, "x_7")])], held);
        a.manage_cursor = pos(&a, "x_7");
        a.input = "x_7".into();
        crate::slots::apply_for_test(&mut a, Platform::Kick);
        sync(&mut a);
        put_done_wait(&mut a);
        let sent = sent_list(&f);
        assert_eq!(sent[0]["kick"], "x_7");
        assert_eq!(sent[0]["legsOff"], json!(["tiktok"]));
    }

    #[test]
    fn a_list_without_the_key_keeps_what_we_hold_and_one_with_it_is_taken_as_written() {
        let f = Fake::new(vec![]);
        let held = vec![entry(
            json!({"id": "x_7", "twitch": "x_7", "legsOff": ["kick"]}),
        )];
        let mut a = answered_with(&f, vec![tab(&[(Platform::Twitch, "x_7")])], held);
        // an older app saved: the same entry, no key
        arrived(
            &mut a,
            vec![],
            vec![entry(
                json!({"id": "x_7", "twitch": "x_7", "youtube": "x_7"}),
            )],
            Some(4.0),
        );
        assert_eq!(a.special.tabs.list[0]["legsOff"], json!(["kick"]));
        // an app that knows it sent `[]`: nothing is taken out
        arrived(
            &mut a,
            vec![],
            vec![entry(json!({"id": "x_7", "twitch": "x_7", "legsOff": []}))],
            Some(5.0),
        );
        assert_eq!(a.special.tabs.list[0]["legsOff"], json!([]));
    }

    #[test]
    fn a_streamers_other_chats_are_never_filled_in_over_what_the_account_says_was_taken_out() {
        use heatsync_core::accounts::Accounts;
        fn stub(_: Platform, _: &str) -> Option<Accounts> {
            Some(Accounts {
                twitch: Some("z_strm_01".into()),
                kick: Some("a_strm_01".into()),
                youtube: Some("@a_strm_01".into()),
            })
        }
        let f = Fake::new(vec![]);
        let held = vec![entry(
            json!({"id": "z_strm_01", "twitch": "z_strm_01", "kick": "", "youtube": "", "legsOff": ["kick"]}),
        )];
        let mut a = app();
        a.feed = Feed::Live {
            rx: mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(&f));
        a.special.tabs.on = true;
        a.linked.fetch = Some(stub);
        // a fresh run: the list arrives and opens the tab, then the streamer is picked
        arrived(
            &mut a,
            vec![tab(&[(Platform::Twitch, "z_strm_01")])],
            held,
            Some(3.0),
        );
        crate::openchan::open(&mut a, "z_strm_01");
        let end = Instant::now() + Duration::from_secs(2);
        let legs = |a: &App| -> Vec<String> {
            a.channels
                .iter()
                .find(|c| c.matches(Platform::Twitch, "z_strm_01"))
                .map(|c| c.subs().map(|(p, _)| p.id().to_string()).collect())
                .unwrap_or_default()
        };
        while legs(&a).len() < 2 && Instant::now() < end {
            crate::linkedlegs::drain(&mut a);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            legs(&a),
            ["twitch", "youtube"],
            "youtube filled in, kick stays out"
        );
    }
}
