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
        ModAction::Ban,
        ModAction::Unban,
        ModAction::Timeout(600),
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
        modcmd::Parsed::Run(ModAction::Ban, "troll".into()),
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
        ModAction::Ban => ModAction::Ban,
        ModAction::Unban => ModAction::Unban,
        ModAction::Timeout(s) => ModAction::Timeout(*s),
        ModAction::Delete => ModAction::Delete,
    }
}

#[test]
fn the_demo_never_sends_a_mod_action() {
    let mut a = app(); // the mock feed
    run_mod_from(
        &mut a,
        modcmd::Parsed::Run(ModAction::Ban, "troll".into()),
        true,
    );
    assert_eq!(a.status.as_deref(), Some(tr("input.status_demo_mod")));
}
