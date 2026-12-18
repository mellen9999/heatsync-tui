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
        "log in again to use the mod panel: heatsync-tui login"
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
