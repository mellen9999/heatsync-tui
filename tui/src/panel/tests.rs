use super::*;
use crate::hsauth::testkit::{client, Fake};
use crate::special::tests::app;
use heatsync_core::Channel;
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// a live (not demo) app with a login on `fake`, focused on a tab of `platform`.
fn live(platform: Platform, fake: Option<&std::sync::Arc<Fake>>) -> App {
    let mut a = app();
    let (_tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
    a.hs = fake.map(client);
    a.channels.push(Channel::new("room", platform, 10));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    a.focus = a.channels.len() - 1;
    a
}

/// type a line the way the box sends it, wait for the note it makes.
fn typed(a: &mut App, line: &str) -> String {
    a.line.reset();
    a.line.replace_range(0, 0, line);
    crate::input::send_focused(a);
    a.hs_notes
        .recv_timeout(Duration::from_secs(5))
        .map(|n| n.text)
        .unwrap_or_default()
}

fn seen(f: &Fake) -> Vec<(String, String, Option<serde_json::Value>)> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| (s.0.clone(), s.1.clone(), s.3.clone()))
        .collect()
}

#[test]
fn a_mode_command_posts_helix_names_for_the_room_and_says_what_it_did() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/slow 45"), "slow mode on (45s) in room");
    let s = seen(&f);
    assert_eq!(s[0].0, "POST");
    assert!(s[0].1.ends_with("/api/cli/mod/chat-settings"));
    assert_eq!(
        s[0].2,
        Some(json!({"platform":"twitch","channel":"room",
            "settings":{"slow_mode":true,"slow_mode_wait_time":45}}))
    );
    assert!(
        a.line.is_empty(),
        "a command that went leaves the box empty"
    );
}

#[test]
fn every_mode_command_names_its_helix_switch() {
    for (line, want) in [
        (
            "/followers 10m",
            json!({"follower_mode":true,"follower_mode_duration":10}),
        ),
        ("/followers off", json!({"follower_mode":false})),
        ("/emoteonly", json!({"emote_mode":true})),
        ("/subscribers off", json!({"subscriber_mode":false})),
        ("/unique", json!({"unique_chat_mode":true})),
        ("/slow off", json!({"slow_mode":false})),
    ] {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut a = live(Platform::Twitch, Some(&f));
        typed(&mut a, line);
        assert_eq!(seen(&f)[0].2.as_ref().unwrap()["settings"], want, "{line}");
    }
}

#[test]
fn modes_lists_what_is_on_and_says_when_nothing_is() {
    let on = json!({"slow_mode":true,"slow_mode_wait_time":10,"follower_mode":false,
        "follower_mode_duration":null,"subscriber_mode":false,"emote_mode":true,
        "unique_chat_mode":false});
    let off = json!({"slow_mode":false,"slow_mode_wait_time":null,"follower_mode":false,
        "follower_mode_duration":null,"subscriber_mode":false,"emote_mode":false,
        "unique_chat_mode":false});
    let f = Fake::new(vec![Ok((200, on)), Ok((200, off))]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(
        typed(&mut a, "/modes"),
        "room: slow mode on (10s) · emote-only on"
    );
    assert_eq!(typed(&mut a, "/modes"), "room: no chat modes on");
    let s = seen(&f);
    assert_eq!((s[0].0.as_str(), s[0].2.as_ref()), ("GET", None));
    assert!(
        s[0].1.ends_with("/api/cli/mod/chat-settings?channel=room"),
        "{}",
        s[0].1
    );
}

#[test]
fn a_wrong_argument_sends_nothing_and_keeps_the_draft() {
    let f = Fake::new(vec![]);
    let mut a = live(Platform::Twitch, Some(&f));
    a.line.replace_range(0, 0, "/slow soon");
    crate::input::send_focused(&mut a);
    assert_eq!(a.status.as_deref(), Some("usage: /slow [seconds|off]"));
    assert_eq!(a.line.text(), "/slow soon");
    assert!(seen(&f).is_empty());
}

#[test]
fn a_kick_or_youtube_tab_says_plainly_it_is_twitch_only_and_sends_nothing() {
    for p in [Platform::Kick, Platform::Youtube] {
        let f = Fake::new(vec![]);
        let mut a = live(p, Some(&f));
        a.line.replace_range(0, 0, "/slow 30");
        crate::input::send_focused(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("panel.twitch_only")), "{p:?}");
        assert!(seen(&f).is_empty());
    }
}

#[test]
fn no_login_and_the_demo_say_so_and_send_nothing() {
    let mut a = live(Platform::Twitch, None);
    a.line.replace_range(0, 0, "/modes");
    crate::input::send_focused(&mut a);
    assert_eq!(a.status.as_deref(), Some(tr("input.status_mod_login")));
    let mut d = app(); // the mock feed
    d.line.replace_range(0, 0, "/modes");
    crate::input::send_focused(&mut d);
    assert_eq!(d.status.as_deref(), Some(tr("input.status_demo_mod")));
}

#[test]
fn an_old_consent_is_the_servers_sentence_in_the_panel_and_the_social_calls() {
    let body = json!({
        "error": "log in again to allow this: heatsync-tui login",
        "error_code": "consent_outdated",
        "needs_consent": true
    });
    assert_eq!(
        words::refusal(403, &body, "https://h.test"),
        "log in again to allow this: heatsync-tui login"
    );
    assert_eq!(
        crate::social::fail("https://h.test", 403, &body, false),
        "log in again to allow this: heatsync-tui login"
    );
    // the old terms answer is unchanged
    assert_eq!(
        crate::social::fail("https://h.test", 403, &json!({"needs_consent": true}), true),
        "accept the terms on https://h.test first, then try again"
    );
}

#[test]
fn a_refusal_says_whose_it_is_in_plain_words() {
    let said = |st: u16, v: serde_json::Value| {
        let f = Fake::new(vec![Ok((st, v))]);
        let mut a = live(Platform::Twitch, Some(&f));
        typed(&mut a, "/slow 30")
    };
    assert_eq!(
        said(
            403,
            json!({"error_code":"scope_missing","scope":"modpanel"})
        ),
        "log in again and tick moderate: heatsync-tui login"
    );
    assert_eq!(
        said(403, json!({"error":"not a moderator of this channel"})),
        "you're not a moderator in this channel"
    );
    assert_eq!(
        said(403, json!({"error":"only the broadcaster can do this"})),
        "only the broadcaster can do this"
    );
    assert_eq!(
        said(404, json!({"error":"no twitch channel by that name"})),
        "twitch can't find that channel or user"
    );
    assert_eq!(
        said(429, json!({"error_code":"rate_limited"})),
        "too fast — wait a moment"
    );
    // the website's permission: a 409 now, still a link and never a dead login
    let w = said(
        409,
        json!({"relink_required":true,"platform":"twitch","scope_pack":"modsuite"}),
    );
    assert!(
        w.contains("first — open https://h.test/api/auth/login?scopes=modsuite"),
        "{w}"
    );
    assert!(!crate::hsauth::is_logged_out(&w));
    assert!(crate::hsauth::is_logged_out(&said(
        401,
        json!({"error_code":"cli_token_invalid"})
    )));
}

#[test]
fn the_servers_own_mod_panel_403_says_to_log_in_again_and_tick_moderate() {
    let f = Fake::new(vec![Ok((
        403,
        json!({
            "error_code": "scope_missing",
            "scope": "modpanel",
            "error": "this login cannot use the mod panel — log in again and tick moderate"
        }),
    ))]);
    let mut a = live(Platform::Twitch, Some(&f));
    let said = typed(&mut a, "/slow 30");
    assert_eq!(said, "log in again and tick moderate: heatsync-tui login");
    assert!(!crate::hsauth::is_logged_out(&said), "never a log out");
    // never the chat permission's words
    assert_ne!(said, tr("hsauth.scope_chat"));
}

#[test]
fn shield_warn_announce_and_shoutout_hit_their_routes_with_the_room() {
    let ok = || Ok((200, json!({"success": true})));
    let f = Fake::new(vec![ok(), ok(), ok(), ok()]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/shield on"), "shield mode on in room");
    assert_eq!(typed(&mut a, "/warn @Bob be nice"), "warned bob in room");
    assert_eq!(
        typed(&mut a, "/announce blue raid at 8"),
        "announced in room"
    );
    assert_eq!(typed(&mut a, "/so Forsen"), "shouted out forsen in room");
    let s = seen(&f);
    let at = |i: usize| {
        (
            s[i].0.as_str(),
            s[i].1.rsplit("/api/cli/mod/").next().unwrap(),
        )
    };
    assert_eq!(at(0), ("POST", "shield"));
    assert_eq!(s[0].2, Some(json!({"channel":"room","is_active":true})));
    assert_eq!(at(1), ("POST", "warn"));
    assert_eq!(
        s[1].2,
        Some(json!({"channel":"room","user":"bob","reason":"be nice"}))
    );
    assert_eq!(at(2), ("POST", "announce"));
    assert_eq!(
        s[2].2,
        Some(json!({"channel":"room","message":"raid at 8","color":"blue"}))
    );
    assert_eq!(at(3), ("POST", "shoutout"));
    assert_eq!(s[3].2, Some(json!({"channel":"room","to_user":"forsen"})));
}

#[test]
fn a_bare_shield_asks_what_it_is_and_flips_it() {
    let f = Fake::new(vec![
        Ok((200, json!({"is_active": true}))),
        Ok((200, json!({"success": true, "is_active": false}))),
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"success": true, "is_active": true}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/shield"), "shield mode off in room");
    assert_eq!(typed(&mut a, "/shield"), "shield mode on in room");
    let s = seen(&f);
    assert_eq!(s[0].0, "GET");
    assert!(
        s[0].1.ends_with("/api/cli/mod/shield?channel=room"),
        "{}",
        s[0].1
    );
    assert_eq!(s[1].2, Some(json!({"channel":"room","is_active":false})));
    assert_eq!(s[3].2, Some(json!({"channel":"room","is_active":true})));
}

#[test]
fn a_shield_answer_that_does_not_say_is_never_flipped_blind() {
    let f = Fake::new(vec![Ok((200, json!({"hello": 1})))]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/shield"), tr("hsauth.err_odd_answer"));
    assert_eq!(seen(&f).len(), 1, "no write after a read that said nothing");
}

#[test]
fn the_roles_post_and_delete_with_a_json_body_and_say_who_got_what() {
    let ok = || Ok((200, json!({"success": true})));
    let f = Fake::new(vec![ok(), ok(), ok(), ok()]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/vip @Bob"), "bob is now a vip in room");
    assert_eq!(
        typed(&mut a, "/unvip bob"),
        "bob is no longer a vip in room"
    );
    assert_eq!(typed(&mut a, "/mod bob"), "bob is now a moderator in room");
    assert_eq!(
        typed(&mut a, "/unmod bob"),
        "bob is no longer a moderator in room"
    );
    let s = seen(&f);
    let tail = |i: usize| s[i].1.rsplit("/api/cli/mod/").next().unwrap().to_string();
    assert_eq!((s[0].0.as_str(), tail(0)), ("POST", "vip".to_string()));
    assert_eq!((s[1].0.as_str(), tail(1)), ("DELETE", "vip".to_string()));
    assert_eq!(
        (s[2].0.as_str(), tail(2)),
        ("POST", "moderator".to_string())
    );
    assert_eq!(
        (s[3].0.as_str(), tail(3)),
        ("DELETE", "moderator".to_string())
    );
    for x in &s {
        assert_eq!(x.2, Some(json!({"channel":"room","user":"bob"})));
    }
}

#[test]
fn a_role_on_a_channel_that_is_not_yours_shows_the_servers_line_in_your_language() {
    let f = Fake::new(vec![Ok((
        403,
        json!({"error":"only the broadcaster can do this"}),
    ))]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(
        typed(&mut a, "/vip bob"),
        "only the broadcaster can do this"
    );
}

fn preds() -> serde_json::Value {
    json!({"predictions":[
        {"id":"p-open","title":"win?","status":"ACTIVE","outcomes":[{"id":"o1","title":"yes"},{"id":"o2","title":"no"}]},
        {"id":"p-old","title":"old one","status":"RESOLVED","outcomes":[]}]})
}

#[test]
fn a_poll_and_a_prediction_post_their_pieces_and_say_what_started() {
    let ok = || Ok((200, json!({"success": true})));
    let f = Fake::new(vec![ok(), ok()]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(
        typed(&mut a, "/poll best | a | b | 60"),
        "poll started: best in room"
    );
    assert_eq!(
        typed(&mut a, "/prediction win? | yes | no"),
        "prediction started: win? in room"
    );
    let s = seen(&f);
    assert!(s[0].1.ends_with("/api/cli/mod/polls"));
    assert_eq!(
        s[0].2,
        Some(json!({"channel":"room","title":"best","choices":["a","b"],"duration":60}))
    );
    assert!(s[1].1.ends_with("/api/cli/mod/predictions"));
    assert_eq!(
        s[1].2,
        Some(json!({"channel":"room","title":"win?","outcomes":["yes","no"],"window":120}))
    );
}

#[test]
fn ending_a_poll_finds_the_running_one_and_patches_it_by_its_id() {
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"polls":[{"id":"x1","status":"COMPLETED"},{"id":"x2","status":"ACTIVE"}]}),
        )),
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"polls":[{"id":"x1","status":"COMPLETED"}]}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/endpoll"), "poll ended in room");
    assert_eq!(typed(&mut a, "/endpoll"), "no poll is running");
    let s = seen(&f);
    assert_eq!((s[0].0.as_str(), s[1].0.as_str()), ("GET", "PATCH"));
    assert!(s[0].1.ends_with("/api/cli/mod/polls?channel=room"));
    assert_eq!(
        s[1].2,
        Some(json!({"channel":"room","id":"x2","status":"TERMINATED"}))
    );
    assert_eq!(s.len(), 3, "nothing running: nothing patched");
}

/// send what is in the box again and wait for the note it makes.
fn sent_again(a: &mut App) -> String {
    crate::input::send_focused(a);
    a.hs_notes
        .recv_timeout(Duration::from_secs(5))
        .map(|n| n.text)
        .unwrap_or_default()
}

#[test]
fn a_prediction_is_locked_then_paid_to_the_numbered_outcome_or_called_off() {
    let locked = json!({"predictions":[{"id":"p-lock","title":"win?","status":"LOCKED",
        "outcomes":[{"id":"o1","title":"yes"},{"id":"o2","title":"no"}]}]});
    let done = || Ok((200, json!({"success": true})));
    let f = Fake::new(vec![
        Ok((200, preds())),
        done(),
        Ok((200, locked.clone())), // /resolveprediction 2: the question
        Ok((200, locked.clone())), // …and the same line again
        done(),
        Ok((200, locked.clone())), // /resolveprediction 3: no such outcome
        Ok((200, locked)),
        done(),
        Ok((200, preds())),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(
        typed(&mut a, "/lockprediction"),
        "prediction locked: win? in room"
    );
    assert_eq!(
        typed(&mut a, "/resolveprediction 2"),
        "pay out “no” (outcome 2) in room? send /resolveprediction 2 again to confirm"
    );
    assert_eq!(
        a.line.text(),
        "/resolveprediction 2",
        "the line waits in the box"
    );
    assert_eq!(
        seen(&f).iter().filter(|x| x.0 == "PATCH").count(),
        1,
        "the question paid nothing out"
    );
    assert_eq!(sent_again(&mut a), "prediction paid out: win? → no in room");
    assert!(a.line.is_empty());
    assert_eq!(
        typed(&mut a, "/resolveprediction 3"),
        "that prediction has 2 outcomes"
    );
    assert_eq!(
        typed(&mut a, "/cancelprediction"),
        "prediction called off: win? in room"
    );
    assert_eq!(
        typed(&mut a, "/resolveprediction 1"),
        "no locked prediction — /lockprediction first"
    );
    let s = seen(&f);
    let patches: Vec<_> = s.iter().filter(|x| x.0 == "PATCH").collect();
    assert_eq!(
        patches[0].2,
        Some(json!({"channel":"room","id":"p-open","status":"LOCKED"}))
    );
    assert_eq!(
        patches[1].2,
        Some(json!({"channel":"room","id":"p-lock","status":"RESOLVED","winning_outcome_id":"o2"}))
    );
    assert_eq!(
        patches[2].2,
        Some(json!({"channel":"room","id":"p-lock","status":"CANCELED"}))
    );
    assert_eq!(patches.len(), 3, "a refusal patches nothing");
}

#[test]
fn a_payout_asked_about_for_one_outcome_or_one_room_is_not_paid_by_another_line() {
    let locked = || {
        Ok((
            200,
            json!({"predictions":[{"id":"p1","title":"win?","status":"LOCKED",
            "outcomes":[{"id":"o1","title":"yes"},{"id":"o2","title":"no"}]}]}),
        ))
    };
    let f = Fake::new(vec![locked(), locked(), locked(), locked()]);
    let mut a = live(Platform::Twitch, Some(&f));
    typed(&mut a, "/resolveprediction 1");
    // the other number is a new question, not a yes
    assert!(typed(&mut a, "/resolveprediction 2").starts_with("pay out “no”"));
    // another panel command between forgets the question
    typed(&mut a, "/predictions");
    assert!(typed(&mut a, "/resolveprediction 2").starts_with("pay out “no”"));
    assert!(
        seen(&f).iter().all(|x| x.0 == "GET"),
        "nothing was paid out"
    );
}

#[test]
fn predictions_lists_the_last_few_and_a_hostile_id_is_never_sent_back() {
    let f = Fake::new(vec![
        Ok((200, preds())),
        Ok((200, json!({"predictions": []}))),
        Ok((
            200,
            json!({"predictions":[{"id":"../../x","title":"t","status":"ACTIVE"}]}),
        )),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(
        typed(&mut a, "/predictions"),
        "predictions in room: win? (open) · old one (paid out)"
    );
    assert_eq!(typed(&mut a, "/predictions"), "no predictions in room");
    assert_eq!(
        typed(&mut a, "/lockprediction"),
        "no open prediction to lock"
    );
    assert!(seen(&f).iter().all(|x| x.0 == "GET"));
}

#[test]
fn polls_are_twitch_only_and_a_kick_tab_says_so() {
    let f = Fake::new(vec![]);
    let mut a = live(Platform::Kick, Some(&f));
    a.line.replace_range(0, 0, "/poll t | a | b");
    crate::input::send_focused(&mut a);
    assert_eq!(
        a.status.as_deref(),
        Some("this works in twitch rooms only (kick has ban, timeout and delete)")
    );
    assert!(seen(&f).is_empty());
}

fn press(a: &mut App, code: crossterm::event::KeyCode) {
    use crossterm::event::{KeyEvent, KeyModifiers};
    crate::panel::key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_in(a: &mut App, s: &str) {
    for c in s.chars() {
        press(a, crossterm::event::KeyCode::Char(c));
    }
}

/// wait for the open list to finish what its threads were doing, then what it shows.
fn shown(a: &mut App) -> String {
    let t0 = Instant::now();
    loop {
        a.panel.drain();
        if !a.panel.open.as_ref().unwrap().loading() || t0.elapsed() > Duration::from_secs(5) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    a.panel
        .open
        .as_ref()
        .unwrap()
        .lines(80, 80)
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn open_list(a: &mut App, cmd: &str) {
    a.line.replace_range(0, 0, cmd);
    crate::input::send_focused(a);
}

#[test]
fn blocked_opens_a_list_adds_a_term_and_removes_one_only_after_a_y() {
    use crossterm::event::KeyCode::{Char, Enter, Esc};
    let two = json!({"terms":[{"id":"t1","text":"spam"},{"id":"t2","text":"scam"}]});
    let f = Fake::new(vec![
        Ok((200, two.clone())),
        Ok((200, json!({"success": true}))),
        Ok((200, two.clone())),
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"terms":[{"id":"t1","text":"spam"}]}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/blocked");
    assert_eq!(a.mode, crate::app::InputMode::Panel);
    let t = shown(&mut a);
    assert!(
        t.contains("room · 2") && t.contains("spam") && t.contains("scam"),
        "{t}"
    );
    // a new term: a, type, enter
    press(&mut a, Char('a'));
    type_in(&mut a, "new word");
    press(&mut a, Enter);
    let t = shown(&mut a);
    assert!(t.contains("added"), "{t}");
    // x asks first; n (or anything but y) changes nothing
    press(&mut a, Char('j'));
    press(&mut a, Char('x'));
    assert!(shown(&mut a).contains("remove “scam”? y/n"));
    press(&mut a, Char('n'));
    assert_eq!(seen(&f).len(), 3, "no for an answer: nothing sent");
    press(&mut a, Char('x'));
    press(&mut a, Esc);
    assert_eq!(seen(&f).len(), 3);
    press(&mut a, Char('x'));
    press(&mut a, Char('y'));
    let t = shown(&mut a);
    assert!(t.contains("removed") && !t.contains("scam"), "{t}");
    let s = seen(&f);
    assert_eq!((s[0].0.as_str(), s[1].0.as_str()), ("GET", "POST"));
    assert!(s[0].1.ends_with("/api/cli/mod/blocked-terms?channel=room"));
    assert_eq!(s[1].2, Some(json!({"channel":"room","text":"new word"})));
    assert_eq!(
        (s[3].0.as_str(), s[3].2.clone()),
        ("DELETE", Some(json!({"channel":"room","id":"t2"})))
    );
    // esc closes
    press(&mut a, Esc);
    assert!(a.panel.open.is_none());
    assert_eq!(a.mode, crate::app::InputMode::Normal);
}

#[test]
fn a_term_under_two_characters_is_refused_before_it_is_sent() {
    use crossterm::event::KeyCode::{Char, Enter};
    let f = Fake::new(vec![Ok((200, json!({"terms": []})))]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/blocked");
    assert!(shown(&mut a).contains("nothing here"));
    press(&mut a, Char('a'));
    type_in(&mut a, "x");
    press(&mut a, Enter);
    assert!(shown(&mut a).contains("a term is 2 characters at least"));
    assert_eq!(seen(&f).len(), 1, "only the read went out");
}

#[test]
fn unban_requests_approve_after_a_y_and_deny_with_a_note() {
    use crossterm::event::KeyCode::{Char, Enter};
    let two = json!({"requests":[
        {"id":"r1","user_login":"bob","user_name":"Bob","text":"sorry","created_at":"2026-12-16T01:00:00Z"},
        {"id":"r2","user_login":"amy","text":"please"}]});
    let one = json!({"requests":[{"id":"r2","user_login":"amy","text":"please"}]});
    let f = Fake::new(vec![
        Ok((200, two)),
        Ok((200, json!({"success": true}))),
        Ok((200, one)),
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"requests": []}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/unbanrequests");
    let t = shown(&mut a);
    assert!(t.contains("Bob: sorry") && t.contains("2026-12-16"), "{t}");
    press(&mut a, Char('y'));
    assert!(shown(&mut a).contains("let Bob back in? y/n"));
    press(&mut a, Char('y'));
    let t = shown(&mut a);
    assert!(t.contains("approved") && !t.contains("Bob: sorry"), "{t}");
    press(&mut a, Char('x'));
    type_in(&mut a, "not yet");
    press(&mut a, Enter);
    shown(&mut a);
    let s = seen(&f);
    assert!(s[0]
        .1
        .ends_with("/api/cli/mod/unban-requests?channel=room&status=pending"));
    assert!(s[1].1.ends_with("/api/cli/mod/unban-requests/resolve"));
    assert_eq!(
        s[1].2,
        Some(json!({"channel":"room","id":"r1","status":"approved"}))
    );
    assert_eq!(
        s[3].2,
        Some(json!({"channel":"room","id":"r2","status":"denied","resolution_text":"not yet"}))
    );
}

#[test]
fn chatters_list_the_room_and_say_when_it_is_cut() {
    let f = Fake::new(vec![Ok((
        200,
        json!({"total":3,"chatters":[{"user_id":"1","user_login":"amy"},{"user_id":"2","user_login":"bob"}]}),
    ))]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/chatters");
    let t = shown(&mut a);
    assert!(
        t.contains("room · 3") && t.contains("amy") && t.contains("bob"),
        "{t}"
    );
}

#[test]
fn a_list_that_cannot_be_read_says_why_and_a_kick_tab_opens_none() {
    let f = Fake::new(vec![Ok((
        403,
        json!({"error_code":"scope_missing","scope":"modpanel"}),
    ))]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/chatters");
    let t = shown(&mut a);
    assert!(t.contains("log in again"), "{t}");
    let mut k = live(Platform::Kick, Some(&f));
    open_list(&mut k, "/blocked");
    assert!(k.panel.open.is_none());
}

#[test]
fn automod_says_its_level_and_sets_one_from_zero_to_four() {
    let f = Fake::new(vec![
        Ok((200, json!({"overall_level": 2}))),
        Ok((200, json!({"overall_level": null, "swearing": 3}))),
        Ok((200, json!({"overall_level": 4}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    assert_eq!(typed(&mut a, "/automod"), "automod level 2 of 4 in room");
    assert_eq!(
        typed(&mut a, "/automod"),
        "automod in room is set by category, not one level"
    );
    assert_eq!(typed(&mut a, "/automod 4"), "automod level 4 of 4 in room");
    let s = seen(&f);
    assert!(s[0]
        .1
        .ends_with("/api/cli/mod/automod-settings?channel=room"));
    assert_eq!(
        (s[2].0.as_str(), s[2].2.clone()),
        ("PUT", Some(json!({"channel":"room","overall_level":4})))
    );
}

fn held(id: &str, who: &str) -> serde_json::Value {
    json!({"broadcasterLogin":"room","msgId":id,"senderLogin":who,"text":"naughty",
        "category":"swearing","level":3})
}

fn seen_n(f: &Fake, n: usize) -> Vec<(String, String, Option<serde_json::Value>)> {
    let t0 = Instant::now();
    while seen(f).len() < n && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    seen(f)
}

#[test]
fn held_asks_the_channels_number_then_watches_and_allow_and_deny_name_the_message() {
    use crossterm::event::KeyCode::{Char, Esc};
    let room = || Ok((200, json!({"broadcaster_id":"42","overall_level":2})));
    let f = Fake::new(vec![
        room(),
        Ok((
            200,
            json!({"ok":true,"pending":[held("m1","bob"),held("m2","amy")]}),
        )),
        Ok((200, json!({"success":true}))),
        room(),
        Ok((200, json!({"ok":true,"pending":[held("m2","amy")]}))),
        Ok((200, json!({"success":true}))),
        room(),
        Ok((200, json!({"ok":true,"pending":[]}))),
        Ok((200, json!({"ok":true}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/held");
    let t = shown(&mut a);
    assert!(
        t.contains("bob: naughty") && t.contains("swearing 3") && t.contains("room · 2"),
        "{t}"
    );
    press(&mut a, Char('a'));
    let t = shown(&mut a);
    assert!(
        t.contains("allowed") && !t.contains("bob: naughty") && t.contains("amy: naughty"),
        "{t}"
    );
    press(&mut a, Char('x'));
    let t = shown(&mut a);
    assert!(t.contains("denied") && t.contains("nothing here"), "{t}");
    press(&mut a, Esc);
    let s = seen_n(&f, 9);
    assert!(s[0]
        .1
        .ends_with("/api/cli/mod/automod-settings?channel=room"));
    assert!(s[1].1.ends_with("/api/cli/mod/automod-watch"));
    assert_eq!(s[1].2, Some(json!({"broadcaster_id":"42"})));
    assert_eq!(s[2].2, Some(json!({"msg_id":"m1","action":"allow"})));
    assert!(s[2].1.ends_with("/api/cli/mod/automod-action"));
    assert_eq!(s[5].2, Some(json!({"msg_id":"m2","action":"deny"})));
    // closing the list stops the watch
    assert_eq!(
        (s[8].0.as_str(), s[8].2.clone()),
        ("DELETE", Some(json!({"broadcaster_id":"42"})))
    );
}

#[test]
fn a_held_message_someone_else_settled_says_already_handled_and_pushed_frames_move_the_list() {
    use crossterm::event::KeyCode::Char;
    let room = || Ok((200, json!({"broadcaster_id":"42"})));
    let f = Fake::new(vec![
        room(),
        Ok((200, json!({"ok":true,"pending":[held("m1","bob")]}))),
        Ok((404, json!({"error":"gone"}))),
        room(),
        Ok((200, json!({"ok":true,"pending":[]}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/held");
    shown(&mut a);
    press(&mut a, Char('a'));
    let t = shown(&mut a);
    assert!(t.contains("already handled"), "{t}");
    // frames, if the socket sends them: a new hold appears on top once, a settling removes it
    let row = |id: &str| heatsync_core::modpanel::lists::Row {
        id: id.into(),
        text: "zed: hi".into(),
        meta: String::new(),
    };
    a.panel.held("room", row("m9"));
    a.panel.held("room", row("m9"));
    a.panel.held("elsewhere", row("m8"));
    let t = shown(&mut a);
    assert_eq!(t.matches("zed: hi").count(), 1, "{t}");
    a.panel.settled("room", "m9");
    assert!(!shown(&mut a).contains("zed: hi"));
}

#[test]
fn modtools_lists_shield_and_automod_live_and_every_mod_command_and_acts_on_enter_and_h_l() {
    use crossterm::event::KeyCode::{Char, Enter};
    let shield = |on: bool| Ok((200, json!({"is_active": on})));
    let level = |n: u8| Ok((200, json!({"overall_level": n})));
    let f = Fake::new(vec![
        shield(false),
        level(2),
        Ok((200, json!({"success": true, "is_active": true}))),
        shield(true),
        level(2),
        Ok((200, json!({"success": true}))),
        shield(true),
        level(3),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/modtools");
    let t = shown(&mut a);
    for want in [
        "shield mode",
        "off · enter flips it",
        "2/4",
        "/ban <user>",
        "/slow [seconds|off]",
        "/held",
        "/modtools",
    ] {
        assert!(t.contains(want), "{want}: {t}");
    }
    // enter on the shield row asks first: nothing is sent until a y
    press(&mut a, Enter);
    assert!(shown(&mut a).contains("turn shield mode on in room? y/n"));
    assert_eq!(seen(&f).len(), 2, "only the two reads so far");
    press(&mut a, Char('y'));
    let t = shown(&mut a);
    assert!(
        t.contains("shield mode on") && t.contains("on · enter flips it"),
        "{t}"
    );
    press(&mut a, Char('j'));
    press(&mut a, Char('l'));
    let t = shown(&mut a);
    assert!(
        t.contains("automod level 3 of 4") && t.contains("3/4"),
        "{t}"
    );
    let s = seen_n(&f, 8);
    assert!(s[0].1.ends_with("/api/cli/mod/shield?channel=room"));
    assert!(s[1]
        .1
        .ends_with("/api/cli/mod/automod-settings?channel=room"));
    assert_eq!(s[2].2, Some(json!({"channel":"room","is_active":true})));
    assert_eq!(
        (s[5].0.as_str(), s[5].2.clone()),
        ("PUT", Some(json!({"channel":"room","overall_level":3})))
    );
}

#[test]
fn a_tool_that_cannot_be_read_says_why_and_the_commands_still_list() {
    let f = Fake::new(vec![
        Ok((403, json!({"error":"not a moderator of this channel"}))),
        Ok((200, json!({"overall_level": null}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/modtools");
    let t = shown(&mut a);
    assert!(t.contains("you're not a moderator in this channel"), "{t}");
    assert!(
        t.contains("unknown") && t.contains("set by category") && t.contains("/ban <user>"),
        "{t}"
    );
}

#[test]
fn enter_on_a_command_takes_it_to_the_box_and_a_list_opens_in_the_same_room() {
    use crossterm::event::KeyCode::Enter;
    let f = Fake::new(vec![
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
        Ok((200, json!({"terms": []}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/modtools");
    shown(&mut a);
    // /slow wants an argument: it waits in the box
    type_filter(&mut a, "slow [");
    press(&mut a, Enter);
    press(&mut a, Enter);
    assert!(a.panel.open.is_none());
    assert_eq!(a.mode, crate::app::InputMode::Insert);
    assert_eq!(a.line.text(), "/slow ");
    a.line.reset();
    // /blocked is a read: it opens at once
    a.mode = crate::app::InputMode::Normal;
    open_list(&mut a, "/modtools");
    shown(&mut a);
    type_filter(&mut a, "/blocked");
    press(&mut a, Enter);
    press(&mut a, Enter);
    let t = shown(&mut a);
    assert!(t.contains("blocked terms"), "{t}");
}

fn type_filter(a: &mut App, s: &str) {
    press(a, crossterm::event::KeyCode::Char('/'));
    type_in(a, s);
}

#[test]
fn m_opens_the_tools_from_the_chat_view() {
    let f = Fake::new(vec![
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 0}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    crate::input::handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('M'),
            crossterm::event::KeyModifiers::SHIFT,
        ),
    );
    assert_eq!(a.mode, crate::app::InputMode::Panel);
    assert!(shown(&mut a).contains("shield mode"));
}

/// wait for a clip's answer to land the way the main loop lands it.
fn clipped(a: &mut App) -> String {
    let t0 = Instant::now();
    while !crate::panel::drain(a) && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    a.status.clone().unwrap_or_default()
}

#[test]
fn color_puts_the_name_or_hex_for_the_account_on_any_tab() {
    let f = Fake::new(vec![
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"success": true}))),
    ]);
    let mut a = live(Platform::Kick, Some(&f));
    assert_eq!(
        typed(&mut a, "/color Orange Red"),
        "chat colour is now orange_red"
    );
    assert_eq!(typed(&mut a, "/colour f80"), "chat colour is now #ff8800");
    let s = seen(&f);
    assert_eq!(s[0].0, "PUT");
    assert!(s[0].1.ends_with("/api/cli/chat/color"));
    assert_eq!(s[0].2, Some(json!({"color":"orange_red"})));
    assert_eq!(s[1].2, Some(json!({"color":"#ff8800"})));
}

#[test]
fn color_and_clip_word_their_refusals_in_plain_terms() {
    let f = Fake::new(vec![
        Ok((
            409,
            json!({"error":"x","relink_required":true,"platform":"twitch","scope_pack":"chatcolor"}),
        )),
        Ok((429, json!({"error":"rate limited"}))),
        Ok((403, json!({"error_code":"scope_missing","scope":"chat"}))),
        Ok((
            400,
            json!({"error":"turbo or prime needed for custom colours"}),
        )),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    let t = typed(&mut a, "/color red");
    assert!(
        t.starts_with("allow chat colour on twitch first — open "),
        "{t}"
    );
    assert_eq!(typed(&mut a, "/color red"), "too fast — wait a moment");
    assert!(typed(&mut a, "/color red").contains("run `heatsync-tui login` again"));
    assert_eq!(
        typed(&mut a, "/color #123456"),
        "turbo or prime needed for custom colours"
    );
}

#[test]
fn clip_posts_the_tabs_twitch_channel_and_says_where_the_link_went() {
    let f = Fake::new(vec![Ok((
        200,
        json!({"success":true,"clip_id":"c1","edit_url":"https://clips.twitch.tv/c1/edit",
            "clip_url":"https://clips.twitch.tv/c1"}),
    ))]);
    let mut a = live(Platform::Twitch, Some(&f));
    a.line.replace_range(0, 0, "/clip");
    crate::input::send_focused(&mut a);
    let said = clipped(&mut a);
    assert_eq!(said, "clip made — link copied: https://clips.twitch.tv/c1");
    let s = seen(&f);
    assert_eq!(s[0].0, "POST");
    assert!(s[0].1.ends_with("/api/cli/twitch/clip"));
    assert_eq!(s[0].2, Some(json!({"channel":"room"})));
    assert!(a.line.is_empty());
}

#[test]
fn clip_is_twitch_only_and_never_trusts_a_link_that_is_not_https() {
    let f = Fake::new(vec![Ok((
        200,
        json!({"success":true,"clip_url":"javascript:alert(1)"}),
    ))]);
    let mut k = live(Platform::Kick, Some(&f));
    k.line.replace_range(0, 0, "/clip");
    crate::input::send_focused(&mut k);
    assert_eq!(k.status.as_deref(), Some("clips are twitch only"));
    assert!(seen(&f).is_empty());
    let mut a = live(Platform::Twitch, Some(&f));
    a.line.replace_range(0, 0, "/clip");
    crate::input::send_focused(&mut a);
    assert_eq!(clipped(&mut a), "heatsync sent an odd answer — try again");
}

/// a second tab, focused: what a tab switch while the list is open leaves behind.
fn focus_another_tab(a: &mut App) {
    a.channels.push(Channel::new("other", Platform::Twitch, 10));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    a.focus = a.channels.len() - 1;
}

#[test]
fn enter_on_a_change_asks_first_and_runs_in_the_room_the_list_was_opened_for() {
    use crossterm::event::KeyCode::{Char, Enter, Esc};
    let polls = json!({"polls":[{"id":"p1","status":"ACTIVE"}]});
    let f = Fake::new(vec![
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
        Ok((200, polls.clone())),
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/modtools");
    shown(&mut a);
    type_filter(&mut a, "/endpoll");
    press(&mut a, Enter);
    press(&mut a, Enter);
    let t = shown(&mut a);
    assert!(t.contains("end the poll in room? y/n"), "{t}");
    assert_eq!(seen(&f).len(), 2, "one enter changed nothing");
    // esc is a no
    press(&mut a, Esc);
    assert_eq!(seen(&f).len(), 2);
    assert!(a.panel.open.is_some());
    // the person's tab moved while the list stayed open: the answer still lands in "room"
    press(&mut a, Enter);
    focus_another_tab(&mut a);
    press(&mut a, Char('y'));
    let t = shown(&mut a);
    assert!(t.contains("poll ended in room"), "{t}");
    let s = seen_n(&f, 6);
    assert!(
        s[2].1.ends_with("/api/cli/mod/polls?channel=room"),
        "{:?}",
        s[2]
    );
    assert_eq!(
        (s[3].0.as_str(), s[3].2.clone()),
        (
            "PATCH",
            Some(json!({"channel":"room","id":"p1","status":"TERMINATED"}))
        )
    );
}

#[test]
fn lock_and_cancel_rows_ask_with_the_room_named_and_a_read_runs_at_once() {
    use crossterm::event::KeyCode::{Char, Enter};
    let f = Fake::new(vec![
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
        Ok((
            200,
            json!({"slow_mode":false,"follower_mode":false,"subscriber_mode":false,
            "emote_mode":true,"unique_chat_mode":false}),
        )),
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/modtools");
    shown(&mut a);
    for (row, ask) in [
        (
            "/lockprediction",
            "stop bets on the prediction in room? y/n",
        ),
        (
            "/cancelprediction",
            "call off the prediction in room and return every bet? y/n",
        ),
    ] {
        type_filter(&mut a, row);
        press(&mut a, Enter);
        press(&mut a, Enter);
        let t = shown(&mut a);
        assert!(t.contains(ask), "{row}: {t}");
        press(&mut a, Char('n'));
        press(&mut a, Char('/'));
        press(&mut a, crossterm::event::KeyCode::Esc);
    }
    assert_eq!(seen(&f).len(), 2, "no enter sent a change");
    // /modes only reads: it runs at once, in the list's room, and the list stays open
    type_filter(&mut a, "/modes");
    press(&mut a, Enter);
    press(&mut a, Enter);
    let t = shown(&mut a);
    assert!(t.contains("room: emote-only on"), "{t}");
    assert!(a.panel.open.is_some());
    assert!(seen_n(&f, 3)[2]
        .1
        .ends_with("/api/cli/mod/chat-settings?channel=room"));
}

#[test]
fn the_footer_says_what_enter_does_on_each_kind_of_row() {
    let f = Fake::new(vec![
        Ok((200, json!({"is_active": false}))),
        Ok((200, json!({"overall_level": 1}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/modtools");
    shown(&mut a);
    let enter = |a: &mut App, filter: &str| {
        type_filter(a, filter);
        press(a, crossterm::event::KeyCode::Enter);
        let hints = a.panel.open.as_ref().unwrap().hints();
        let h = hints.iter().find(|h| h.0 == "enter").map(|h| h.1);
        press(a, crossterm::event::KeyCode::Char('/'));
        press(a, crossterm::event::KeyCode::Esc);
        h
    };
    assert_eq!(enter(&mut a, "/endpoll"), Some("panel.h_ask"));
    assert_eq!(enter(&mut a, "shield mode"), Some("panel.h_ask"));
    assert_eq!(enter(&mut a, "/modes"), Some("panel.h_run"));
    assert_eq!(enter(&mut a, "/blocked"), Some("panel.h_run"));
    assert_eq!(enter(&mut a, "/slow ["), Some("panel.h_box"));
}

fn held_row(id: &str, who: &str) -> heatsync_core::modpanel::lists::Row {
    heatsync_core::modpanel::lists::Row {
        id: id.into(),
        text: format!("{who}: hello"),
        meta: String::new(),
    }
}

/// a held list on `room` already holding `rows`, the cursor on the row with id `on`.
fn held_screen(rows: &[(&str, &str)], on: &str) -> screen::Screen {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::modpanel::lists::Listing;
    let mut s = screen::Screen::new(heatsync_core::modpanel::Screen::Held, "room".into());
    s.set(Ok(Listing {
        rows: rows.iter().map(|(id, who)| held_row(id, who)).collect(),
        ..Listing::default()
    }));
    while s.cursor_id().as_deref() != Some(on) {
        s.key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE), 5);
    }
    s
}

fn type_into_filter(s: &mut screen::Screen, text: &str) {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    for c in std::iter::once('/').chain(text.chars()) {
        s.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 5);
    }
    s.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 5);
}

#[test]
fn the_cursor_stays_on_its_message_when_another_mod_settles_a_row_above_it() {
    let mut s = held_screen(&[("m1", "ann"), ("m2", "bob"), ("m3", "cat")], "m2");
    s.settle("m1");
    assert_eq!(s.cursor_id().as_deref(), Some("m2"));
    // the row under the cursor itself is settled: the cursor stays in place on what is next
    s.settle("m2");
    assert_eq!(s.cursor_id().as_deref(), Some("m3"));
}

#[test]
fn a_hold_that_lands_keeps_the_cursor_on_its_message_with_a_filter_typed_or_not() {
    let mut s = held_screen(&[("m1", "ann"), ("m2", "bob")], "m2");
    s.hold(held_row("m0", "dan"));
    assert_eq!(s.cursor_id().as_deref(), Some("m2"), "no filter");
    // a filter that hides the new row: the visible list did not change, the cursor must not move
    let mut s = held_screen(&[("m1", "ann"), ("m2", "bob"), ("m3", "bob")], "m3");
    type_into_filter(&mut s, "bob");
    s.key(
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('j'),
            crossterm::event::KeyModifiers::NONE,
        ),
        5,
    );
    assert_eq!(s.cursor_id().as_deref(), Some("m3"));
    s.hold(held_row("m0", "dan"));
    assert_eq!(
        s.cursor_id().as_deref(),
        Some("m3"),
        "a hold the filter hides"
    );
    s.hold(held_row("m9", "bob"));
    assert_eq!(
        s.cursor_id().as_deref(),
        Some("m3"),
        "a hold the filter shows"
    );
    s.settle("m2");
    assert_eq!(
        s.cursor_id().as_deref(),
        Some("m3"),
        "a settle above, filtered"
    );
}

#[test]
fn a_refresh_keeps_the_cursor_on_its_message_too() {
    use heatsync_core::modpanel::lists::Listing;
    let mut s = held_screen(&[("m1", "ann"), ("m2", "bob"), ("m3", "cat")], "m2");
    s.set(Ok(Listing {
        rows: vec![
            held_row("m0", "dan"),
            held_row("m1", "ann"),
            held_row("m2", "bob"),
        ],
        ..Listing::default()
    }));
    assert_eq!(s.cursor_id().as_deref(), Some("m2"));
}

#[test]
fn the_held_list_keeps_the_newest_five_hundred_and_works_out_what_shows_once_a_draw() {
    use heatsync_core::modpanel::lists::Listing;
    let mut s = held_screen(&[("seed", "ann")], "seed");
    for i in 0..650 {
        s.hold(held_row(&format!("m{i}"), "bob"));
    }
    assert_eq!(
        s.rows_kept(),
        500,
        "a raid does not grow the list without end"
    );
    // the newest is on top; the oldest went
    let top = s.lines(80, 4)[1]
        .spans
        .iter()
        .map(|x| x.content.as_ref())
        .collect::<String>();
    assert!(top.contains("bob"), "{top}");
    s.key(
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('G'),
            crossterm::event::KeyModifiers::NONE,
        ),
        5,
    );
    assert_ne!(
        s.cursor_id().as_deref(),
        Some("seed"),
        "the first one was dropped"
    );
    assert_eq!(s.cursor_id().as_deref(), Some("m150"));
    // a read that brings more than the cap is cut the same way
    s.set(Ok(Listing {
        rows: (0..700)
            .map(|i| held_row(&format!("r{i}"), "cat"))
            .collect(),
        ..Listing::default()
    }));
    assert_eq!(s.rows_kept(), 500);
    let before = s.filtered();
    s.lines(80, 30);
    assert_eq!(s.filtered() - before, 1, "one draw filters the rows once");
}

#[test]
fn a_prediction_title_and_state_from_twitch_reach_the_screen_through_the_sanitiser() {
    let evil = "a\u{202e}b\u{2066}c\u{200b}d\u{1b}e";
    let f = Fake::new(vec![Ok((
        200,
        json!({"predictions":[
            {"id":"p1","title":evil,"status":"X\u{202e}Y\u{200b}Z"},
            {"id":"p2","title":format!("z{}", "\u{301}".repeat(40)),"status":"ACTIVE"}]}),
    ))]);
    let mut a = live(Platform::Twitch, Some(&f));
    let said = typed(&mut a, "/predictions");
    assert!(said.contains("abcd e (xyz)"), "{said}");
    assert!(!said.contains(['\u{202e}', '\u{2066}', '\u{200b}', '\u{1b}']));
    assert_eq!(said.matches('\u{301}').count(), 4, "{said}");
}

#[test]
fn a_held_message_and_a_term_from_outside_reach_the_list_through_the_sanitiser() {
    use heatsync_core::modpanel::lists;
    let held = lists::held(&json!({"pending":[{
        "msgId":"m1","senderLogin":"bob","text":"ok\u{202e}gnorw\u{200b}x\u{2066}",
        "category":"swear\u{202e}ing","level":3}]}))
    .unwrap();
    assert_eq!(held.rows[0].text, "bob: okgnorwx");
    assert_eq!(held.rows[0].meta, "swearing 3");
    let blocked = lists::blocked(&json!({"terms":[{"id":"t1",
        "text":format!("sp\u{200b}am{}", "\u{300}".repeat(50)),
        "created_at":"2026-12-17\u{202e}"}]}))
    .unwrap();
    assert_eq!(blocked.rows[0].text.matches('\u{300}').count(), 4);
    assert!(blocked.rows[0].text.starts_with("spam"));
    assert_eq!(blocked.rows[0].meta, "2026-12-17");
    let unban = lists::unban(&json!({"requests":[{"id":"r1","user_login":"amy",
        "user_name":"A\u{202e}my","text":"pl\u{200b}ease"}]}))
    .unwrap();
    assert_eq!(unban.rows[0].text, "Amy: please");
}

#[test]
fn a_held_r_or_a_second_key_does_not_start_a_second_call_while_one_is_out() {
    use crossterm::event::KeyCode::{Char, Enter};
    let f = Fake::new(vec![
        Ok((200, json!({"terms":[{"id":"t1","text":"spam"}]}))),
        Ok((200, json!({"terms":[{"id":"t1","text":"spam"}]}))),
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"terms":[]}))),
    ]);
    let mut a = live(Platform::Twitch, Some(&f));
    open_list(&mut a, "/blocked");
    // the first read is still out: thirty r's (key repeat) ask for nothing more
    for _ in 0..30 {
        press(&mut a, Char('r'));
    }
    shown(&mut a);
    assert_eq!(
        seen(&f).len(),
        1,
        "one read for the open, none for the repeats"
    );
    // loaded: r asks once, and the repeats on it wait
    for _ in 0..30 {
        press(&mut a, Char('r'));
    }
    shown(&mut a);
    assert_eq!(seen(&f).len(), 2);
    // a change goes out once: a add typed twice quickly is one POST and one re-read
    press(&mut a, Char('a'));
    type_in(&mut a, "word");
    press(&mut a, Enter);
    press(&mut a, Char('a'));
    type_in(&mut a, "other");
    press(&mut a, Enter);
    shown(&mut a);
    let s = seen_n(&f, 4);
    assert_eq!(s.iter().filter(|x| x.0 == "POST").count(), 1, "{s:?}");
    assert_eq!(s.len(), 4);
}
