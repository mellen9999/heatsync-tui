//! the keys that act on the person behind a line (m B w T X), in the `v` cursor and on the user card:
//! each one does what its slash command does, a ban asks before it acts, nothing reaches a real server.

use super::handle_key;
use crate::app::{App, Feed, InputMode};
use crate::hsauth::testkit::{client, Fake};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::tr;
use heatsync_core::{Channel, Platform};
use serde_json::json;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn press(a: &mut App, c: char) {
    let mods = if c.is_uppercase() {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(a, KeyEvent::new(KeyCode::Char(c), mods));
}

/// the demo feed, one line by bob on `platform` in tab 0 (twitch x_7), the cursor on it.
fn on_line(platform: Platform) -> App {
    let mut a = app();
    let mut m = crate::sendmark::stand_in(platform, "x_7", "bob", "hi there", 1);
    m.extra.send = None;
    m.id = Some("m1".into());
    a.channels[0].record(m, 1);
    a.focus = 0;
    a.mode = InputMode::Normal;
    press(&mut a, 'v');
    assert_eq!(a.mode, InputMode::Cursor);
    a
}

/// the same, live, with a login on `fake`: a twitch room `room`, bob's line in it, the cursor on it.
fn live_line(fake: &Arc<Fake>) -> App {
    live_on(fake, Platform::Twitch)
}

/// `live_line`, in a room of `platform`.
fn live_on(fake: &Arc<Fake>, platform: Platform) -> App {
    let mut a = app();
    let (_tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
    a.hs = Some(client(fake));
    a.channels.push(Channel::new("room", platform, 10));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    a.focus = a.channels.len() - 1;
    let mut m = crate::sendmark::stand_in(platform, "room", "Bob", "hi there", 1);
    m.extra.send = None;
    m.id = Some("m1".into());
    a.channels[a.focus].record(m, 1);
    a.mode = InputMode::Normal;
    press(&mut a, 'v');
    a
}

fn bodies(f: &Fake) -> Vec<serde_json::Value> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.1.ends_with("/api/cli/mod"))
        .filter_map(|s| s.3.clone())
        .collect()
}

#[test]
fn m_mutes_whoever_said_the_line_on_the_platform_the_line_is_from() {
    let mut a = on_line(Platform::Kick);
    press(&mut a, 'm');
    // a kick line in a twitch tab is a kick person, never a twitch one of the same name
    assert!(a
        .people
        .is_muted(Platform::Kick, "bob", crate::clock::now_ms()));
    assert!(!a
        .people
        .is_muted(Platform::Twitch, "bob", crate::clock::now_ms()));
    assert!(
        a.status.as_deref().unwrap().contains("bob"),
        "{:?}",
        a.status
    );
    assert_eq!(a.mode, InputMode::Cursor, "the cursor stays");
}

#[test]
fn b_blocks_the_sender_and_a_second_b_takes_it_back_like_the_command() {
    let mut a = on_line(Platform::Twitch);
    press(&mut a, 'B');
    assert!(a.people.blocked("twitch:bob"));
    press(&mut a, 'B');
    assert!(!a.people.blocked("twitch:bob"));
}

#[test]
fn w_opens_the_box_with_the_whisper_started_and_only_for_a_twitch_person() {
    let mut a = on_line(Platform::Twitch);
    press(&mut a, 'w');
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "/w bob ");
    assert!(a.reply.is_none());

    let mut k = on_line(Platform::Kick);
    press(&mut k, 'w');
    assert_eq!(k.mode, InputMode::Cursor, "nothing opened");
    assert_eq!(k.line.text(), "");
    assert_eq!(k.status.as_deref(), Some(tr("input.status_whisper_twitch")));
}

#[test]
fn t_times_the_sender_out_for_ten_minutes_in_the_room_of_the_line() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live_line(&f);
    press(&mut a, 'T');
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let b = bodies(&f);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0]["action"], "timeout");
    assert_eq!(b[0]["duration_seconds"], 600);
    assert_eq!(b[0]["target"], "bob", "the login, lowercase");
    assert_eq!(b[0]["channel"], "room");
}

#[test]
fn the_mod_keys_act_on_a_kick_line_in_its_kick_room() {
    let f = Fake::new(vec![
        Ok((200, json!({"success": true}))),
        Ok((200, json!({"success": true}))),
    ]);
    let mut a = live_on(&f, Platform::Kick);
    press(&mut a, 'T');
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    press(&mut a, 'X');
    press(&mut a, 'X');
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let b = bodies(&f);
    assert_eq!(b.len(), 2);
    assert_eq!(
        (b[0]["action"].clone(), b[0]["platform"].clone()),
        (json!("timeout"), json!("kick"))
    );
    assert_eq!(
        (b[1]["action"].clone(), b[1]["platform"].clone()),
        (json!("ban"), json!("kick"))
    );
    assert_eq!(b[1]["channel"], "room");
}

#[test]
fn x_asks_first_and_the_second_x_bans() {
    // no reply queued for the first press: a request would panic the fake
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live_line(&f);
    press(&mut a, 'X');
    assert!(bodies(&f).is_empty(), "the first X only asks");
    assert!(
        a.status.as_deref().unwrap().starts_with("ban bob?"),
        "{:?}",
        a.status
    );
    press(&mut a, 'X');
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let b = bodies(&f);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0]["action"], "ban");
    assert_eq!(b[0]["target"], "bob");
    assert!(a.ban_ask.is_none());
}

#[test]
fn any_other_key_between_the_two_presses_is_a_no() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live_line(&f);
    press(&mut a, 'X');
    press(&mut a, 'j');
    assert!(a.ban_ask.is_none());
    assert_eq!(a.status.as_deref(), Some(tr("input.ban_not")));
    // the next X asks again, it does not ban
    press(&mut a, 'X');
    assert!(bodies(&f).is_empty());
    assert!(a.ban_ask.is_some());
}

#[test]
fn confirm_ban_off_bans_at_once() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live_line(&f);
    a.confirm_ban = false;
    press(&mut a, 'X');
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(bodies(&f)[0]["action"], "ban");
}

#[test]
fn a_line_with_nobody_behind_it_takes_none_of_them() {
    let mut a = on_line(Platform::Twitch);
    a.channels[0].messages[0].user = String::new();
    for c in ['m', 'B', 'w', 'T', 'X'] {
        press(&mut a, c);
        assert_eq!(a.mode, InputMode::Cursor, "{c}");
        assert!(a.ban_ask.is_none(), "{c}");
    }
    assert_eq!(a.line.text(), "");
}

#[test]
fn the_card_answers_the_same_keys_and_a_whisper_closes_it() {
    let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
    let mut a = live_line(&f);
    press(&mut a, 'c');
    assert_eq!(a.mode, InputMode::Card);
    press(&mut a, 'X');
    assert!(bodies(&f).is_empty());
    press(&mut a, 'X');
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let b = bodies(&f);
    assert_eq!(
        (b[0]["action"].clone(), b[0]["channel"].clone()),
        (json!("ban"), json!("room"))
    );
    assert_eq!(a.mode, InputMode::Card, "the card stays up");
    press(&mut a, 'w');
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "/w Bob ");
    assert!(a.card.is_none());
}

/// every call the fake saw, as (method, path, body).
fn calls(f: &Fake) -> Vec<(String, String, Option<serde_json::Value>)> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
        .collect()
}

/// the answer to a call made on its own thread, through the drain the app uses.
fn answered(a: &mut App) -> String {
    let m = a
        .special
        .social_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("the call answered");
    a.special.social_tx.send(m).unwrap();
    crate::talk::drain(a);
    a.status.clone().unwrap_or_default()
}

#[test]
fn capital_p_pins_the_line_for_the_room_by_its_platform_id_and_says_what_the_server_said() {
    let f = Fake::new(vec![
        Ok((200, json!({"pin": {"id": "p1"}}))),
        Ok((403, json!({"error": "not a moderator of this channel"}))),
    ]);
    let mut a = live_line(&f);
    // one press asks, naming whose line, the room and the platform: nothing is sent yet
    press(&mut a, 'P');
    assert_eq!(
        a.status.as_deref(),
        Some("pin Bob's line in room (twitch) for everyone? press P again · any other key cancels")
    );
    assert!(calls(&f).is_empty());
    press(&mut a, 'P');
    assert_eq!(answered(&mut a), "pinned in room (twitch)");
    assert_eq!(
        calls(&f),
        [(
            "POST".into(),
            "/api/cli/pin".into(),
            Some(json!({"platform": "twitch", "channel": "room", "message_id": "m1"}))
        )]
    );
    assert_eq!(a.mode, InputMode::Cursor, "the cursor stays");
    press(&mut a, 'P');
    press(&mut a, 'P');
    assert_eq!(answered(&mut a), "you're not a moderator in this channel");
}

fn held_p(a: &mut App, kind: crossterm::event::KeyEventKind) {
    let mut k = KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT);
    k.kind = kind;
    handle_key(a, k);
}

#[test]
fn a_held_capital_p_asks_once_and_never_pins_and_another_line_asks_again() {
    use crossterm::event::KeyEventKind::{Press, Repeat};
    // no reply queued: a request would panic the fake
    let f = Fake::new(vec![]);
    let mut a = live_line(&f);
    held_p(&mut a, Press);
    for _ in 0..20 {
        held_p(&mut a, Repeat);
    }
    assert!(calls(&f).is_empty(), "the repeats pinned nothing");
    assert!(a.pin_ask.is_some(), "and did not answer the question");
    // the question is about that line: the same key on another line asks again
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "room", "Amy", "next", 2);
    m.extra.send = None;
    m.id = Some("m2".into());
    a.channels[a.focus].record(m, 2);
    press(&mut a, 'k');
    press(&mut a, 'j');
    held_p(&mut a, Press);
    assert!(calls(&f).is_empty());
    assert!(a.status.as_deref().unwrap().contains("Amy"));
}

#[test]
fn a_pin_refusal_says_not_a_moderator_sign_in_to_kick_or_try_again_and_never_logs_out() {
    for (st, body, want) in [
        (
            403,
            json!({"error": "forbidden"}),
            "you're not a moderator in this channel",
        ),
        (
            409,
            json!({"error": "kick login ended", "relink_required": true, "platform": "kick"}),
            "link your account on kick first",
        ),
        (
            503,
            json!({"error": "kick down", "error_code": "kick_not_asked"}),
            "couldn't reach kick, nothing was changed — try again",
        ),
    ] {
        let f = Fake::new(vec![Ok((st, body))]);
        let mut a = live_line(&f);
        press(&mut a, 'P');
        press(&mut a, 'P');
        let said = answered(&mut a);
        assert!(said.contains(want), "{st}: {said}");
        assert!(!crate::hsauth::is_logged_out(&said), "{st}: {said}");
    }
}

#[test]
fn a_line_with_no_id_or_no_pins_or_no_login_sends_nothing_and_says_why() {
    // no replies queued: a request would panic the fake
    let f = Fake::new(vec![]);
    let mut a = live_line(&f);
    a.channels[a.focus].messages.back_mut().unwrap().id = None;
    press(&mut a, 'P');
    assert_eq!(a.status.as_deref(), Some(tr("pin.no_id")));
    let mut y = on_line(Platform::Youtube);
    press(&mut y, 'P');
    assert_eq!(y.status.as_deref(), Some(tr("pin.platform")));
    // the demo has no login: say how to get one
    let mut d = on_line(Platform::Twitch);
    press(&mut d, 'P');
    assert_eq!(d.status.as_deref(), Some(tr("input.status_mod_login")));
    assert!(calls(&f).is_empty());
}

#[test]
fn unpin_takes_the_rooms_pin_down_and_pin_alone_says_how_to_pin() {
    let f = Fake::new(vec![Ok((200, json!({"pin": null})))]);
    let mut a = live_line(&f);
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "/unpin");
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(answered(&mut a), "unpinned in room (twitch)");
    assert_eq!(
        calls(&f),
        [(
            "DELETE".into(),
            "/api/cli/pin?platform=twitch&channel=room".into(),
            None
        )]
    );
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "/pin");
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(a.status.as_deref(), Some(tr("pin.how")));
    assert_eq!(calls(&f).len(), 1);
}

#[test]
fn pin_and_unpin_in_a_virtual_tab_are_refused_and_send_nothing() {
    use heatsync_core::TabKind;
    // no reply queued: a request would panic the fake
    let f = Fake::new(vec![]);
    for kind in [
        TabKind::Mentions,
        TabKind::Feed,
        TabKind::Whispers,
        TabKind::ModLog,
    ] {
        let mut a = live_line(&f);
        a.channels.push(Channel::special(kind, 100));
        a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
        a.focus = a.channels.len() - 1;
        for line in ["/unpin", "/pin"] {
            a.mode = InputMode::Insert;
            a.status = None;
            a.line.reset();
            a.line.replace_range(0, 0, line);
            handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            assert_eq!(
                a.status.as_deref(),
                Some(tr("pin.room_tab")),
                "{kind:?} {line}"
            );
        }
    }
    assert!(calls(&f).is_empty(), "no request for a tab that is no room");
}

#[test]
fn alert_reads_your_alerts_from_the_account_and_the_demo_says_to_log_in() {
    let f = Fake::new(vec![Ok((
        200,
        json!({"limit": 5, "rules": [{"pattern": "gg", "enabled": true, "dormant": false}]}),
    ))]);
    let mut a = live_line(&f);
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "/alert");
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(answered(&mut a), "alerts 1/5: #1 gg");
    assert_eq!(
        calls(&f),
        [("GET".into(), "/api/cli/mention-rules".into(), None)]
    );
    let mut d = on_line(Platform::Twitch);
    d.mode = InputMode::Insert;
    d.line.replace_range(0, 0, "/alert");
    handle_key(&mut d, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(d.status.as_deref(), Some(tr("input.talk_no_login")));
}

#[test]
fn alert_add_and_pause_typed_in_the_box_write_to_the_account_and_a_bad_shape_says_the_usage() {
    let f = Fake::new(vec![
        Ok((200, json!({"rule": {"id": 7, "pattern": "gg"}}))),
        Ok((
            200,
            json!({"limit": 5, "rules": [{"id": 7, "pattern": "gg", "enabled": true}]}),
        )),
        Ok((
            200,
            json!({"limit": 5, "rules": [{"id": 7, "pattern": "gg", "enabled": true}]}),
        )),
        Ok((200, json!({"rule": {"id": 7}}))),
        Ok((
            200,
            json!({"limit": 5, "rules": [{"id": 7, "pattern": "gg", "enabled": false}]}),
        )),
    ]);
    let mut a = live_line(&f);
    enter(&mut a, "/alert add gg");
    assert_eq!(answered(&mut a), "armed: gg — alerts 1/5: #1 gg");
    enter(&mut a, "/alert pause 1");
    assert_eq!(answered(&mut a), "paused: gg — alerts 0/5: #1 gg (off)");
    assert_eq!(
        calls(&f)
            .iter()
            .map(|c| (c.0.as_str(), c.1.as_str()))
            .collect::<Vec<_>>(),
        [
            ("POST", "/api/cli/mention-rules"),
            ("GET", "/api/cli/mention-rules"),
            ("GET", "/api/cli/mention-rules"),
            ("PUT", "/api/cli/mention-rules/7"),
            ("GET", "/api/cli/mention-rules")
        ]
    );
    enter(&mut a, "/alert pause x");
    assert_eq!(a.status.as_deref(), Some(tr("alert.usage")));
    assert_eq!(calls(&f).len(), 5, "nothing went out");
}

#[test]
fn me_through_heatsyncs_twitch_send_goes_as_bare_words_never_a_literal_slash_me() {
    let f = Fake::new(vec![Ok((200, json!({"success": true, "message_id": "x"})))]);
    let mut a = live_line(&f);
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "/me waves");
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let c = calls(&f);
    assert_eq!(c[0].1, "/api/cli/twitch/send");
    assert_eq!(c[0].2.as_ref().unwrap()["text"], "waves");
}

fn enter(a: &mut App, text: &str) {
    a.mode = InputMode::Insert;
    let n = a.line.text().chars().count();
    a.line.replace_range(0, n, text);
    handle_key(a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
}

#[test]
fn cmd_adds_lists_removes_and_keeps_them_in_the_commands_file() {
    let dir = crate::config::own_test_dir();
    let f = Fake::new(vec![]);
    let mut a = live_line(&f);
    enter(&mut a, "/cmd");
    assert_eq!(a.status.as_deref(), Some(tr("usercmd.none")));
    enter(&mut a, "/cmd add gg good game {1}");
    assert_eq!(a.status.as_deref(), Some("/gg added"));
    enter(&mut a, "/cmd add Hi hello");
    enter(&mut a, "/cmd list");
    assert_eq!(a.status.as_deref(), Some("commands: /gg · /hi"));
    assert_eq!(
        std::fs::read_to_string(dir.join("commands")).unwrap(),
        "gg good game {1}\nhi hello\n"
    );
    // a fresh start reads them back
    assert_eq!(crate::usercmd::load().len(), 2);
    enter(&mut a, "/cmd del gg");
    assert_eq!(a.status.as_deref(), Some("/gg removed"));
    assert_eq!(
        std::fs::read_to_string(dir.join("commands")).unwrap(),
        "hi hello\n"
    );
    enter(&mut a, "/cmd add bad name x");
    assert_eq!(a.status.as_deref(), Some("/bad added"));
    enter(&mut a, "/cmd add");
    assert_eq!(a.status.as_deref(), Some(tr("usercmd.usage")));
}

#[test]
fn a_commands_file_of_the_apps_own_limits_is_read_whole_and_a_refused_one_is_never_written_over() {
    let dir = crate::config::own_test_dir();
    let file = dir.join("commands");
    // 200 full commands of two-byte characters: past the old ~108 KB cap
    let big: String = (0..200)
        .map(|i| format!("c{i} {}\n", "é".repeat(500)))
        .collect();
    assert!(big.len() > 108 * 1024);
    std::fs::write(&file, &big).unwrap();
    let f = Fake::new(vec![]);
    let mut a = live_line(&f);
    a.usercmds = crate::usercmd::load();
    assert_eq!(a.usercmds.len(), 200, "read whole");
    enter(&mut a, "/cmd del c7");
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(!after.contains("c7 ") && after.contains("c199 "));
    // the other app adds one while this one is open: this one's next save keeps it
    std::fs::write(&file, format!("{after}zz from the desktop\n")).unwrap();
    enter(&mut a, "/cmd del c8");
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(after.contains("zz from the desktop") && !after.contains("c8 "));
    // a file past the real worst case is left alone, and the status says so
    std::fs::File::create(&file)
        .unwrap()
        .set_len(heatsync_core::usercmd::MAX_FILE + 1)
        .unwrap();
    let mut b = live_line(&f);
    b.usercmds = crate::usercmd::load();
    assert!(b.usercmds.is_refused());
    enter(&mut b, "/cmd add gg good game");
    assert_eq!(b.status.as_deref(), Some(tr("usercmd.file_refused")));
    assert_eq!(
        std::fs::metadata(&file).unwrap().len(),
        heatsync_core::usercmd::MAX_FILE + 1
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_demo_keeps_no_commands_file() {
    let dir = crate::config::own_test_dir();
    let mut a = on_line(Platform::Twitch);
    enter(&mut a, "/cmd add gg good game");
    assert_eq!(a.status.as_deref(), Some("/gg added"));
    assert!(!dir.join("commands").exists());
}

#[test]
fn a_command_of_yours_is_sent_as_the_line_it_becomes_and_what_you_typed_is_not_lost_on_refusal() {
    let _ = crate::config::own_test_dir();
    let f = Fake::new(vec![Ok((200, json!({"success": true, "message_id": "x"})))]);
    let mut a = live_line(&f);
    enter(&mut a, "/cmd add gg good game {1} in {channel}");
    enter(&mut a, "/gg bob");
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    let c = calls(&f);
    assert_eq!(c[0].1, "/api/cli/twitch/send");
    assert_eq!(c[0].2.as_ref().unwrap()["text"], "good game bob in room");
    assert!(a.line.is_empty());
    // no first word: refused, the typed line stays for you to fix
    enter(&mut a, "/gg");
    assert_eq!(
        a.status.as_deref(),
        Some("/gg needs more words than you typed")
    );
    assert_eq!(a.line.text(), "/gg");
    assert_eq!(calls(&f).len(), 1);
}

#[test]
fn a_built_in_keeps_its_name_and_one_of_yours_cannot_run_another() {
    let _ = crate::config::own_test_dir();
    let f = Fake::new(vec![Ok((200, json!({"success": true, "message_id": "x"})))]);
    let mut a = live_line(&f);
    enter(&mut a, "/cmd add me nope");
    assert_eq!(
        a.status.as_deref(),
        Some("/me added — the built-in /me wins the name")
    );
    enter(&mut a, "/me waves");
    let _ = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(calls(&f)[0].2.as_ref().unwrap()["text"], "waves");
    enter(&mut a, "/cmd add one hi");
    enter(&mut a, "/cmd add two /one there");
    enter(&mut a, "/two");
    assert_eq!(
        a.status.as_deref(),
        Some("/two runs /one: a command can't run another of yours")
    );
    assert_eq!(a.line.text(), "/two");
    assert_eq!(calls(&f).len(), 1);
}
