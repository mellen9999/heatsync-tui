//! the send matrix: what leaves the terminal, and what the box and the rows say, for each
//! platform × login state. the states are the three a person is ever in:
//!   account — a heatsync login (every feed goes through heatsync)
//!   device  — no heatsync login, the platform's own sign-in made here (`login twitch|kick`)
//!   out     — nothing: the line must say how to log in and put nothing on any wire
//! the cells that already have their own tests (whispers, mentions, folds) are named in the matrix
//! report; this file holds the send side, one place, so a new door cannot skip a state.

use crate::app::{App, Feed, InputMode};
use crate::hsauth::testkit::{client, Fake};
use crate::input::send_focused;
use crate::net;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::i18n::tr;
use heatsync_core::Platform;
use serde_json::json;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Login {
    Account,
    Device,
    Out,
}

const PLATFORMS: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];
const LOGINS: [Login; 3] = [Login::Account, Login::Device, Login::Out];

fn tab(p: Platform) -> usize {
    match p {
        Platform::Twitch => 0,
        Platform::Kick => 1,
        Platform::Youtube => 2,
    }
}

struct Rig {
    a: App,
    relay: Receiver<net::Outbound>,
    tw: Receiver<crate::twitch::Ask>,
    kk: Receiver<crate::kick::Send>,
    hs: Arc<Fake>,
}

/// everything that left, by door.
struct Wire {
    hs: Vec<(String, Option<serde_json::Value>)>,
    twitch: Vec<crate::twitch::Ask>,
    kick: Vec<crate::kick::Send>,
    relay: Vec<(Platform, String)>,
}

impl Wire {
    fn total(&self) -> usize {
        self.hs.len() + self.twitch.len() + self.kick.len() + self.relay.len()
    }
}

/// a live app with a twitch, a kick and a youtube tab, in the given login state. the relay is up
/// as in a real run (a run always has its socket), but no HEATSYNC_TOKEN: it takes no chat.
fn rig(p: Platform, login: Login) -> Rig {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.channels
        .push(heatsync_core::Channel::new("vid1", Platform::Youtube, 50));
    a.emotes.push(EmoteSet::new().into());
    let (tx, relay) = channel();
    a.out = Some(tx);
    let hs = Fake::new(
        (0..8)
            .map(|_| Ok((200, json!({"success": true, "message_id": null}))))
            .collect(),
    );
    let (ttx, tw) = channel();
    let (ktx, kk) = channel();
    match login {
        Login::Account => {
            a.hs = Some(client(&hs));
            a.special.web_token = false;
        }
        // the sign-in is the platform under test's own; youtube has none to make, so a youtube tab
        // is tried with a twitch sign-in in hand
        Login::Device => match p {
            Platform::Kick => a.kick_tx = Some(ktx),
            _ => a.twitch_tx = Some(ttx),
        },
        Login::Out => {}
    }
    a.me = vec!["me_tw".into(), "me_kk".into(), "me_yt".into()];
    a.me_twitch = vec!["me_tw".into()];
    a.me_kick = vec!["me_kk".into()];
    a.me_yt = vec!["me_yt".into()];
    a.focus = tab(p);
    a.mode = InputMode::Insert;
    Rig {
        a,
        relay,
        tw,
        kk,
        hs,
    }
}

impl Rig {
    fn say(&mut self, text: &str) {
        self.a
            .line
            .replace_range(0, self.a.line.text().chars().count(), text);
        send_focused(&mut self.a);
    }

    /// what left. a heatsync send is made on its own thread: wait for it, then a moment more so a
    /// second copy would show.
    fn wire(&mut self, login: Login) -> Wire {
        if login == Login::Account {
            let t0 = Instant::now();
            while self.hs.seen.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        std::thread::sleep(Duration::from_millis(60));
        Wire {
            hs: self
                .hs
                .seen
                .lock()
                .unwrap()
                .iter()
                .map(|s| (s.1.clone(), s.3.clone()))
                .collect(),
            twitch: self.tw.try_iter().collect(),
            kick: self.kk.try_iter().collect(),
            relay: self
                .relay
                .try_iter()
                .filter_map(|o| match o {
                    net::Outbound::Chat { platform, text, .. } => Some((platform, text)),
                    _ => None,
                })
                .collect(),
        }
    }

    fn own_rows(&self) -> Vec<&heatsync_core::Message> {
        self.a.channels[self.a.focus]
            .messages
            .iter()
            .filter(|m| m.extra.mine)
            .collect()
    }
}

/// the sentence a refused send of `p` says with no login that can carry it.
fn explains(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => tr("input.status_no_login_twitch"),
        Platform::Kick => tr("input.status_no_login_kick"),
        Platform::Youtube => tr("input.talk_no_login"),
    }
}

/// does `login` have a door for `p`? youtube sends only through a heatsync account.
fn goes(p: Platform, login: Login) -> bool {
    matches!(
        (login, p),
        (Login::Account, _) | (Login::Device, Platform::Twitch | Platform::Kick)
    )
}

fn em(name: &str, provider: &str) -> Emote {
    Emote {
        name: name.into(),
        url: format!("https://cdn/{name}.webp"),
        provider: provider.into(),
        id: name.into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

/// a line of someone else's in the focused tab, to answer.
fn parent(r: &mut Rig, p: Platform) {
    let who = if p == Platform::Youtube {
        "@Bob"
    } else {
        "Bob"
    };
    let chan = r.a.channels[r.a.focus].name.clone();
    let mut m = crate::sendmark::stand_in(p, &chan, who, "yo", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m.id = Some("p-1".into());
    r.a.channels[r.a.focus].messages.push_back(m);
    r.a.reply = Some(("p-1".into(), who.into()));
}

#[test]
fn a_plain_line_goes_out_once_and_shows_once_or_says_why_it_did_not() {
    for p in PLATFORMS {
        for login in LOGINS {
            let mut r = rig(p, login);
            r.say("hello there");
            let w = r.wire(login);
            let cell = format!("{p:?} / {login:?}");
            if goes(p, login) {
                assert_eq!(w.total(), 1, "{cell}: one send, {:?}", w.hs);
                assert_eq!(r.own_rows().len(), 1, "{cell}: your own row shows once");
                assert_eq!(r.own_rows()[0].text, "hello there", "{cell}");
                assert!(r.a.line.is_empty(), "{cell}: the box clears");
            } else {
                assert_eq!(w.total(), 0, "{cell}: nothing leaves");
                assert_eq!(r.own_rows().len(), 0, "{cell}: no row pretends it sent");
                assert_eq!(
                    r.a.status.as_deref(),
                    Some(explains(p)),
                    "{cell}: says how to log in"
                );
                assert_eq!(
                    r.a.line.text(),
                    "hello there",
                    "{cell}: the words stay in the box"
                );
            }
        }
    }
}

#[test]
fn a_reply_carries_the_parents_id_and_the_row_you_answered_stays() {
    for p in PLATFORMS {
        for login in LOGINS {
            let mut r = rig(p, login);
            parent(&mut r, p);
            r.say("same");
            let w = r.wire(login);
            let cell = format!("{p:?} / {login:?}");
            if !goes(p, login) {
                assert_eq!(w.total(), 0, "{cell}");
                assert!(
                    r.a.reply.is_some(),
                    "{cell}: the answer stays set while the words are kept"
                );
                continue;
            }
            assert_eq!(w.total(), 1, "{cell}");
            match (login, p) {
                (Login::Account, Platform::Youtube) => {
                    // youtube cannot thread: the answer names whom it answers
                    let body = w.hs[0].1.as_ref().unwrap();
                    assert_eq!(body["text"], "@Bob same", "{cell}");
                    assert!(body.get("reply_to_message_id").is_none(), "{cell}");
                }
                (Login::Account, _) => {
                    let body = w.hs[0].1.as_ref().unwrap();
                    assert_eq!(body["reply_to_message_id"], "p-1", "{cell}");
                    assert_eq!(body["text"], "same", "{cell}");
                }
                (Login::Device, Platform::Twitch) => {
                    assert_eq!(w.twitch[0].2.as_deref(), Some("p-1"), "{cell}")
                }
                (Login::Device, Platform::Kick) => {
                    assert_eq!(w.kick[0].2.as_deref(), Some("p-1"), "{cell}")
                }
                _ => unreachable!(),
            }
            assert!(r.a.reply.is_none(), "{cell}: the answer went with the line");
            assert_eq!(r.own_rows().len(), 1, "{cell}");
        }
    }
}

/// the row of a reply you just sent already shows who it answers and what they said, and the echo that
/// replaces it keeps that line: the row neither gains nor loses a line when it lands.
#[test]
fn a_reply_row_shows_what_it_answers_from_the_moment_it_is_drawn_and_the_echo_keeps_it() {
    for p in [Platform::Twitch, Platform::Kick] {
        for login in [Login::Account, Login::Device] {
            let mut r = rig(p, login);
            parent(&mut r, p);
            r.say("same");
            let _ = r.wire(login);
            let cell = format!("{p:?} / {login:?}");
            let rows = r.own_rows();
            assert_eq!(rows.len(), 1, "{cell}");
            assert_eq!(rows[0].reply_to.as_deref(), Some("Bob"), "{cell}");
            assert_eq!(rows[0].extra.reply_text, "yo", "{cell}: what Bob said");
            let before = r.a.channels[r.a.focus].messages.len();
            // the echo: twitch names who it answers and not always what they said
            let chan = r.a.channels[r.a.focus].name.clone();
            let raw = format!(
                r#"{{"type":"kick-chat-message","data":{{"channel":"{chan}","id":"e-1","username":"{}","content":"@Bob same"}}}}"#,
                me_on(p)
            );
            let heatsync_core::proto::Event::Chat(mut l) = heatsync_core::proto::parse(&raw) else {
                panic!("not a chat line")
            };
            l.platform = p;
            l.reply_to = Some("Bob".into());
            crate::feed::deliver(&mut r.a, l, 2);
            let ch = &r.a.channels[r.a.focus];
            assert_eq!(
                ch.messages.len(),
                before,
                "{cell}: the echo took the row's place"
            );
            let row = ch.messages.iter().find(|m| m.extra.mine).expect("your row");
            assert_eq!(row.id.as_deref(), Some("e-1"), "{cell}: it is the echo now");
            assert_eq!(row.reply_to.as_deref(), Some("Bob"), "{cell}");
            assert_eq!(
                row.extra.reply_text, "yo",
                "{cell}: the line it answers stays"
            );
        }
    }
    // youtube cannot thread: its row answers by name in the words, and has no context line to lose
    let mut r = rig(Platform::Youtube, Login::Account);
    parent(&mut r, Platform::Youtube);
    r.say("same");
    let _ = r.wire(Login::Account);
    assert_eq!(r.own_rows()[0].reply_to, None);
}

#[test]
fn me_is_an_action_only_where_the_door_can_carry_one() {
    for p in PLATFORMS {
        for login in LOGINS {
            let mut r = rig(p, login);
            r.say("/me waves");
            let w = r.wire(login);
            let cell = format!("{p:?} / {login:?}");
            if !goes(p, login) {
                assert_eq!(w.total(), 0, "{cell}");
                continue;
            }
            assert_eq!(w.total(), 1, "{cell}");
            match (login, p) {
                // twitch's own irc takes the action
                (Login::Device, Platform::Twitch) => {
                    assert_eq!(w.twitch[0].1, "\u{1}ACTION waves\u{1}", "{cell}")
                }
                // every other door has none: the words go bare, never a literal /me in the room
                (Login::Device, Platform::Kick) => assert_eq!(w.kick[0].1, "waves", "{cell}"),
                (Login::Account, _) => {
                    assert_eq!(w.hs[0].1.as_ref().unwrap()["text"], "waves", "{cell}")
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn a_line_with_emotes_goes_as_typed_and_its_row_draws_them() {
    for provider in ["7tv", "heatsync"] {
        for p in [Platform::Twitch, Platform::Kick] {
            for login in [Login::Account, Login::Device] {
                let mut r = rig(p, login);
                let i = tab(p);
                r.a.emotes[i] = EmoteSet::from_list([em("PogU", provider)]).into();
                r.say("PogU gg");
                let w = r.wire(login);
                let cell = format!("{provider} / {p:?} / {login:?}");
                assert_eq!(w.total(), 1, "{cell}");
                let rows = r.own_rows();
                assert_eq!(rows.len(), 1, "{cell}: your own row shows once");
                assert_eq!(
                    rows[0].text, "PogU gg",
                    "{cell}: the words are the ones typed"
                );
                assert!(
                    rows[0].emotes.is_some(),
                    "{cell}: the row draws the emote at once"
                );
                match login {
                    Login::Account => {
                        let b = w.hs[0].1.as_ref().unwrap();
                        assert_eq!(b["text"], "PogU gg", "{cell}");
                        // the ticket names the heatsync provider "hs"
                        let want = if provider == "heatsync" {
                            "hs"
                        } else {
                            provider
                        };
                        assert_eq!(b["emote_refs"]["PogU"]["p"], want, "{cell}");
                    }
                    _ => {
                        let sent = w
                            .twitch
                            .first()
                            .map(|t| &t.1)
                            .or(w.kick.first().map(|k| &k.1));
                        assert!(sent.is_some_and(|t| t.contains("PogU")), "{cell}: {sent:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_twitch_global_emote_is_just_its_word_and_draws_on_the_row() {
    for login in [Login::Account, Login::Device] {
        let mut r = rig(Platform::Twitch, login);
        r.a.emotes[0] = EmoteSet::from_global_list([em("Kappa", "twitch")]).into();
        r.say("Kappa ok");
        let w = r.wire(login);
        assert_eq!(w.total(), 1, "{login:?}");
        let sent = match login {
            Login::Account => w.hs[0].1.as_ref().unwrap()["text"]
                .as_str()
                .unwrap()
                .to_string(),
            _ => w.twitch[0].1.clone(),
        };
        assert_eq!(sent, "Kappa ok", "{login:?}");
        assert_eq!(r.own_rows().len(), 1, "{login:?}");
    }
}

/// a send that the platform turned down says the platform's reason, and never tells a signed-in
/// person to log in.
#[test]
fn a_refusal_says_its_reason_and_never_a_false_signed_out() {
    let cases = [
        (
            json!({"error": "your account is in followers-only mode"}),
            403u16,
        ),
        (json!({"error": "slow mode: wait 30 seconds"}), 400),
        (json!({"error": "duplicate message"}), 400),
    ];
    for p in PLATFORMS {
        for (body, st) in &cases {
            let mut r = rig(p, Login::Account);
            *r.hs.replies.lock().unwrap() = vec![Ok((*st, body.clone()))];
            r.say("hello");
            let _ = r.wire(Login::Account);
            crate::feed::drain_hs(&mut r.a);
            let all: Vec<String> = r.a.channels[r.a.focus]
                .messages
                .iter()
                .map(|m| format!("{} {:?}", m.text, m.extra.send))
                .chain(r.a.status.clone())
                .collect();
            let said = all.join(" | ").to_lowercase();
            let reason = body["error"].as_str().unwrap().to_lowercase();
            assert!(
                said.contains(&reason[..reason.len().min(20)]),
                "{p:?}: the platform's own reason shows: {said}"
            );
            for lie in ["log in", "login", "signed out", "not logged in"] {
                assert!(!said.contains(lie), "{p:?}: false '{lie}' in: {said}");
            }
        }
    }
}

/// a line from the room, as its feed delivers it (kick's wire shape, placed on the platform's own tab).
fn heard(r: &mut Rig, p: Platform, user: &str, text: &str, id: &str) {
    let chan = r.a.channels[tab(p)].name.clone();
    let raw = format!(
        r#"{{"type":"kick-chat-message","data":{{"channel":"{chan}","id":"{id}","username":"{user}","content":"{text}"}}}}"#
    );
    let heatsync_core::proto::Event::Chat(mut l) = heatsync_core::proto::parse(&raw) else {
        panic!("not a chat line")
    };
    l.platform = p;
    crate::feed::deliver(&mut r.a, l, 1);
}

/// the name you chat as on `p`.
fn me_on(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "me_tw",
        Platform::Kick => "me_kk",
        Platform::Youtube => "me_yt",
    }
}

/// a line that names you, with an @ or by the bare name, is a ping on every platform and lands in the
/// mentions list; nothing else does: not a line that names nobody, not a near name, and never your own line.
#[test]
fn only_a_line_that_names_you_is_a_ping_and_lands_in_the_mentions_list() {
    for p in PLATFORMS {
        let mut r = rig(p, Login::Account);
        let me = me_on(p);
        heard(&mut r, p, "bob", &format!("@{me} are you there"), "m-1");
        heard(&mut r, p, "bob", &format!("hey {me} look"), "m-2");
        heard(&mut r, p, "bob", "nobody is named in this one", "m-3");
        heard(&mut r, p, "bob", &format!("{me}x is another person"), "m-4");
        heard(&mut r, p, me, &format!("{me} says its own name"), "m-5");
        let pings: Vec<&str> = r.a.channels[tab(p)]
            .messages
            .iter()
            .filter(|m| crate::layout::pings_me(m, r.a.names()) && !m.extra.mine)
            .map(|m| m.text.as_str())
            .collect();
        assert_eq!(pings.len(), 2, "{p:?}: {pings:?}");
        assert!(
            pings[0].contains("are you there") && pings[1].contains("look"),
            "{p:?}: {pings:?}"
        );
        let log: Vec<String> = r.a.special.log.rows().map(|m| m.text.clone()).collect();
        assert_eq!(
            log.len(),
            2,
            "{p:?}: the mentions list holds the pings and only them: {log:?}"
        );
        assert!(
            log.iter()
                .all(|t| t.contains("are you there") || t.contains("look")),
            "{p:?}: {log:?}"
        );
    }
}

/// a whisper is twitch's (kick and youtube have none): through an account it is one lookup and one
/// whisper call, once; with no login of any kind it says how to connect, sends nothing, keeps the words,
/// and a public chat never hears it, whichever tab it was typed in. (a twitch sign-in on this machine
/// carries whispers on its own: devwhispers_tests, against a fake helix and eventsub.)
#[test]
fn a_whisper_goes_out_once_through_an_account_and_never_to_a_room_without_one() {
    for p in PLATFORMS {
        let mut r = rig(p, Login::Account);
        *r.hs.replies.lock().unwrap() = vec![
            Ok((200, json!({"twitch_id": "123", "display_name": "Bob"}))),
            Ok((200, json!({"success": true}))),
        ];
        r.say("/w bob hi there");
        let t0 = Instant::now();
        while r.hs.seen.lock().unwrap().len() < 2 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(60));
        let seen = r.hs.seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "{p:?}: one lookup, one whisper: {seen:?}");
        assert!(seen[1].1.ends_with("/api/cli/twitch/whisper"), "{p:?}");
        let body = seen[1].3.as_ref().unwrap();
        assert_eq!(
            (body["to_user_id"].as_str(), body["message"].as_str()),
            (Some("123"), Some("hi there")),
            "{p:?}"
        );
        drop(seen);
        assert!(
            r.relay
                .try_iter()
                .all(|o| !matches!(o, net::Outbound::Chat { .. })),
            "{p:?}: a whisper is never a public line"
        );
        assert_eq!(
            r.own_rows().len(),
            0,
            "{p:?}: and no room row stands in for it"
        );
    }
    for p in PLATFORMS {
        let mut r = rig(p, Login::Out);
        r.say("/w bob hi there");
        let w = r.wire(Login::Out);
        assert_eq!(w.total(), 0, "{p:?}: nothing leaves");
        assert_eq!(
            r.a.status.as_deref(),
            Some(tr("whispers.need_twitch")),
            "{p:?}"
        );
        assert_eq!(r.a.line.text(), "/w bob hi there", "{p:?}: the words stay");
        assert_eq!(r.own_rows().len(), 0, "{p:?}");
    }
}

/// your name pings on its own platform's lines only: the twitch name on twitch lines, the kick name on kick
/// lines, the youtube handle on youtube lines. a tab that merges platforms follows each line's own platform, and a
/// stranger who happens to share your name on another platform is nobody.
#[test]
fn a_name_of_yours_pings_only_on_lines_of_its_own_platform() {
    let mut a = crate::special::tests::app();
    // three different names, and a fourth word that is one person's name on two platforms
    a.me = vec![
        "tw_me".into(),
        "kk_me".into(),
        "yt_me".into(),
        "both".into(),
    ];
    a.me_twitch = vec!["tw_me".into(), "both".into()];
    a.me_kick = vec!["kk_me".into()];
    a.me_yt = vec!["yt_me".into()];
    let line = |p: Platform, text: &str| {
        let mut m = crate::sendmark::stand_in(p, "room", "amy", text, 1);
        m.extra.send = None;
        m.extra.sent = None;
        m.extra.mine = false;
        m
    };
    let pings = |p: Platform, text: &str| crate::layout::pings_me(&line(p, text), a.names());
    for (name, own) in [
        ("tw_me", Platform::Twitch),
        ("kk_me", Platform::Kick),
        ("yt_me", Platform::Youtube),
    ] {
        for p in PLATFORMS {
            assert_eq!(
                pings(p, &format!("hey @{name} look")),
                p == own,
                "{name} on a {p:?} line"
            );
            assert_eq!(
                pings(p, &format!("hey {name}")),
                p == own,
                "bare {name} on a {p:?} line"
            );
        }
    }
    // a reply to a name answers it on its own platform only too
    let mut reply = line(Platform::Kick, "yes");
    reply.reply_to = Some("tw_me".into());
    assert!(!crate::layout::pings_me(&reply, a.names()));
    reply.reply_to = Some("kk_me".into());
    assert!(crate::layout::pings_me(&reply, a.names()));
    // the same word held on one platform only is not a ping on the others
    assert!(pings(Platform::Twitch, "both are here"));
    assert!(!pings(Platform::Kick, "both are here"));
    assert!(!pings(Platform::Youtube, "both are here"));
}
