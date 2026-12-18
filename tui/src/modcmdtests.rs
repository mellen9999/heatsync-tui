//! the mod commands, end to end from the composer path: where a login can do it, the server's
//! answer is shown; where it cannot, one plain line and no request at all. nothing here reaches a
//! real server: the transport is a fake that records what it was asked.

use super::*;
use crate::hsauth::testkit::{client, Fake};
use crate::hsauth::ModAction;
use crate::special::tests::app;
use heatsync_core::Channel;
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const ID: &str = "3b1c2d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d";

fn actions() -> Vec<ModAction> {
    vec![
        ModAction::Ban(None),
        ModAction::Unban,
        ModAction::Timeout(600, None),
        ModAction::Delete,
    ]
}

fn target(a: &ModAction) -> String {
    match a {
        ModAction::Delete => ID.into(),
        _ => "troll".into(),
    }
}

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

#[test]
fn kick_and_youtube_answer_in_one_line_and_send_nothing() {
    for (platform, key) in [
        (Platform::Kick, "input.status_mod_kick"),
        (Platform::Youtube, "input.status_mod_twitch_only"),
    ] {
        for act in actions() {
            // no replies queued: a request would panic the fake
            let f = Fake::new(vec![]);
            let mut a = live(platform, Some(&f));
            run_mod_from(&mut a, modcmd::Parsed::Run(act, "x".into()), true);
            assert_eq!(a.status.as_deref(), Some(tr(key)), "{platform:?}");
            assert!(
                f.seen.lock().unwrap().is_empty(),
                "no request for {platform:?}"
            );
        }
    }
}

#[test]
fn twitch_without_a_login_says_to_log_in_and_sends_nothing() {
    let mut a = live(Platform::Twitch, None);
    run_mod_from(
        &mut a,
        modcmd::Parsed::Run(ModAction::Ban(None), "troll".into()),
        true,
    );
    assert_eq!(a.status.as_deref(), Some(tr("input.status_mod_login")));
}

#[test]
fn twitch_accepted_shows_the_done_line_for_every_command() {
    for act in actions() {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut a = live(Platform::Twitch, Some(&f));
        run_mod_from(&mut a, modcmd::Parsed::Run(act, "x".into()), true);
        let note = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!note.logged_out && !note.text.is_empty(), "{}", note.text);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].1.ends_with("/api/cli/mod"), "{}", seen[0].1);
    }
}

#[test]
fn twitch_refused_says_why_in_plain_words() {
    let cases = [
        (
            403,
            json!({"error_code":"not_mod","error":"x"}),
            "you're not a moderator in this channel",
        ),
        (
            403,
            json!({"error_code":"scope_missing"}),
            "this terminal wasn't given mod permission — run `heatsync-tui login` again and tick mod",
        ),
    ];
    for act in actions() {
        for (st, body, want) in &cases {
            let f = Fake::new(vec![Ok((*st, body.clone()))]);
            let mut a = live(Platform::Twitch, Some(&f));
            run_mod_from(
                &mut a,
                modcmd::Parsed::Run(act_of(&act), target(&act)),
                true,
            );
            let note = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(note.text, *want);
        }
    }
}

fn act_of(a: &ModAction) -> ModAction {
    match a {
        ModAction::Ban(r) => ModAction::Ban(r.clone()),
        ModAction::Unban => ModAction::Unban,
        ModAction::Timeout(s, r) => ModAction::Timeout(*s, r.clone()),
        ModAction::Delete => ModAction::Delete,
    }
}

#[test]
fn the_demo_never_sends_a_mod_action() {
    let mut a = app(); // the mock feed
    run_mod_from(
        &mut a,
        modcmd::Parsed::Run(ModAction::Ban(None), "troll".into()),
        true,
    );
    assert_eq!(a.status.as_deref(), Some(tr("input.status_demo_mod")));
}

/// a live tab `room` on twitch with a second twitch channel and a kick one, a login on `fake`.
fn crowd(fake: &std::sync::Arc<Fake>) -> App {
    let mut a = live(Platform::Twitch, Some(fake));
    let ch = a.focus;
    a.channels[ch].extra = vec![
        (Platform::Twitch, "other".into()),
        (Platform::Kick, "kk".into()),
    ];
    a
}

fn said(platform: Platform, room: &str) -> heatsync_core::Message {
    let mut m = heatsync_core::Message {
        platform,
        user: String::new(),
        text: String::new(),
        color: None,
        badges: Vec::new(),
        reply_to: None,
        id: Some(ID.into()),
        gone: None,
        note: None,
        emotes: None,
        tags: Vec::new(),
        extra: Default::default(),
        uid: None,
        heat: 0.0,
    };
    m.extra.channel = room.into();
    m
}

#[test]
fn a_delete_on_a_row_acts_in_the_room_that_row_was_said_in() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = crowd(&f);
    let ch = &a.channels[a.focus];
    let room = row_room(ch, &said(Platform::Twitch, "other"));
    run_mod_in(
        &mut a,
        modcmd::Parsed::Run(ModAction::Delete, ID.into()),
        false,
        room,
    );
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let seen = f.seen.lock().unwrap();
    assert_eq!(
        seen[0].3.as_ref().unwrap()["channel"],
        "other",
        "not the tab's lead room"
    );
}

#[test]
fn a_row_that_names_no_room_is_its_platforms_first_channel_here() {
    let f = Fake::new(vec![]);
    let a = crowd(&f);
    let ch = &a.channels[a.focus];
    assert_eq!(
        row_room(ch, &said(Platform::Twitch, "")),
        Some((Platform::Twitch, "room".into()))
    );
    assert_eq!(
        row_room(ch, &said(Platform::Kick, "")),
        Some((Platform::Kick, "kk".into()))
    );
    assert_eq!(row_room(ch, &said(Platform::Youtube, "")), None);
}

#[test]
fn a_delete_on_a_kick_row_never_runs_in_the_twitch_room() {
    // no replies queued: a request would panic the fake
    let f = Fake::new(vec![]);
    let mut a = crowd(&f);
    let room = row_room(&a.channels[a.focus], &said(Platform::Kick, "kk"));
    run_mod_in(
        &mut a,
        modcmd::Parsed::Run(ModAction::Delete, ID.into()),
        false,
        room,
    );
    assert_eq!(a.status.as_deref(), Some(tr("input.status_mod_kick")));
    assert!(f.seen.lock().unwrap().is_empty());
}

#[test]
fn a_typed_ban_acts_where_the_line_would_go_and_asks_for_one_when_it_would_go_to_several() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = crowd(&f);
    // an untouched tab sends to its one channel: the ban is there
    run_mod_from(
        &mut a,
        modcmd::Parsed::Run(ModAction::Ban(None), "troll".into()),
        true,
    );
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        f.seen.lock().unwrap()[0].3.as_ref().unwrap()["channel"],
        "room"
    );
    // the line goes to two channels: no request, one plain line
    let ch = a.focus;
    assert!(a.channels[ch].toggle_send("twitch:other", true, &[], &|_, _| false));
    run_mod_from(
        &mut a,
        modcmd::Parsed::Run(ModAction::Ban(None), "troll".into()),
        true,
    );
    assert_eq!(a.status.as_deref(), Some(tr("input.status_mod_many")));
    assert_eq!(f.seen.lock().unwrap().len(), 1, "no second request");
}

#[test]
fn a_typed_delete_by_name_finds_that_users_line_in_the_room_it_acts_in() {
    let f = Fake::new(vec![]);
    let mut a = crowd(&f);
    let ch = a.focus;
    for (room, id) in [("room", "id-room"), ("other", "id-other")] {
        let mut m = said(Platform::Twitch, room);
        m.user = "troll".into();
        m.id = Some(id.into());
        a.channels[ch].record(m, 1);
    }
    let here = (Platform::Twitch, "room".to_string());
    assert_eq!(
        last_id_of(&a, "troll", Some(&here)).as_deref(),
        Some("id-room")
    );
    assert_eq!(last_id_of(&a, "troll", None).as_deref(), Some("id-other"));
}

#[test]
fn a_reason_typed_after_a_ban_or_timeout_reaches_the_server() {
    for (line, action, reason) in [
        ("/ban troll posting links", "ban", "posting links"),
        ("/timeout troll 5m caps lock", "timeout", "caps lock"),
    ] {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut a = live(Platform::Twitch, Some(&f));
        let parsed = modcmd::parse(line, |_| None).unwrap();
        run_mod_from(&mut a, parsed, true);
        let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
        let seen = f.seen.lock().unwrap();
        let body = seen[0].3.as_ref().unwrap();
        assert_eq!(
            (body["action"].clone(), body["reason"].clone()),
            (json!(action), json!(reason))
        );
        assert_eq!(body["target"], "troll");
    }
}
