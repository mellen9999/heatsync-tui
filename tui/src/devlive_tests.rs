//! against a helix of this test's own, on this machine, and a clock the test moves: nothing here reaches twitch or
//! heatsync, and nothing waits out a real 90 seconds.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Mutex;

use super::*;
use crate::grant::{plain, Net, Refreshed};
use heatsync_core::TabKind;

struct Login(Vec<String>);

impl Net for Login {
    fn refresh(&self, _: Platform, _: &str, _: &str) -> Refreshed {
        Refreshed::Down
    }
    fn validate(&self, _: &str) -> Check {
        Check::Valid {
            login: "amy".into(),
            client_id: "CID".into(),
            user_id: "11".into(),
            scopes: self.0.clone(),
        }
    }
    fn revoke(&self, _: &str, _: &str) -> bool {
        false
    }
    fn revoke_kick(&self, _: &str, _: &str, _: &str) -> bool {
        false
    }
}

fn login(scopes: &[&str]) -> Arc<Source> {
    let scopes = scopes.iter().map(|s| s.to_string()).collect();
    Source::new(
        Platform::Twitch,
        plain("amy", "TOK"),
        Arc::new(Login(scopes)),
        None,
    )
}

const FOLLOWS: &str = "user:read:follows";

type Seen = Arc<Mutex<Vec<String>>>;
/// what live-status was asked about, or will answer, one entry a call: (twitch names, kick names)
type Calls = Arc<Mutex<Vec<picker::Live>>>;

/// a helix that answers each request by its number and its request line, and keeps every request head.
fn helix(answer: impl Fn(usize, &str) -> (u16, String) + Send + 'static) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen: Seen = Default::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        while let Ok((s, _)) = l.accept() {
            let mut r = BufReader::new(s);
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let n = {
                let mut g = log.lock().unwrap();
                g.push(head.clone());
                g.len() - 1
            };
            let (status, body) = answer(n, head.lines().next().unwrap_or(""));
            let _ = write!(
                r.get_mut(),
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, seen)
}

fn stream(login: &str, game: &str) -> serde_json::Value {
    serde_json::json!({"user_id": "77", "user_login": login, "game_name": game, "title": "t", "type": "live"})
}

fn page(rows: &[serde_json::Value], cursor: Option<&str>) -> (u16, String) {
    let p = cursor.map_or(serde_json::json!({}), |c| serde_json::json!({"cursor": c}));
    (
        200,
        serde_json::json!({"data": rows, "pagination": p}).to_string(),
    )
}

/// live-status as it answers when the open tabs are asked about and nobody is live (the helix tests are about the
/// followed list; the tabs of the test app are quiet)
fn no_status() -> Ask {
    Arc::new(|_, _| Some(http::LiveStatus::default()))
}

/// a live run with no heatsync login and a twitch login, and the rows source pointed at `base`.
fn app(src: Option<Arc<Source>>, base: &str, status: Ask) -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.twitch_src = src;
    // the older tests keep the old pace and read no channel pages: the new ones below turn them on
    a.special.live_rows.ends = Ends {
        helix: base.into(),
        status,
        fast: EVERY,
        games: None,
        ..Ends::default()
    };
    a
}

/// one poll at the fake time `t`: the first tick of a run only sets its date (soon), the next one asks. waits for
/// the answer to land.
fn poll(a: &mut App, t: Instant) {
    tick_at(a, t);
    let began = Instant::now();
    while a.special.live_rows.inflight {
        assert!(began.elapsed() < Duration::from_secs(15), "no answer");
        std::thread::sleep(Duration::from_millis(5));
        tick_at(a, t);
    }
}

fn start(a: &mut App, t0: Instant) -> Instant {
    tick_at(a, t0);
    let t = t0 + a.special.live_rows.ends.soon;
    poll(a, t);
    t
}

fn words(a: &App) -> Vec<String> {
    let rooms: Vec<Vec<String>> = a
        .channels
        .iter()
        .filter(|c| c.kind == TabKind::Channel)
        .map(|c| {
            c.messages
                .iter()
                .filter_map(|m| m.note.as_ref().map(|n| format!("{} {}", m.user, n.what)))
                .collect()
        })
        .collect();
    assert!(
        rooms.windows(2).all(|w| w[0] == w[1]),
        "every room tab: {rooms:?}"
    );
    rooms.into_iter().next().unwrap_or_default()
}

/// a heatsync login whose live list answers each round with the next of `rounds` (each a list of (login, game)
/// pairs, twitch), then the last again: a list that is always there, so a round never runs out of answers.
fn signed_in(rounds: &[&[(&str, &str)]]) -> crate::hsauth::Client {
    let reply = |r: &[(&str, &str)]| {
        let streams: Vec<serde_json::Value> = r
            .iter()
            .map(|(n, g)| serde_json::json!({"username": n, "platform": "twitch", "category": g, "viewerCount": 5}))
            .collect();
        Ok((200, serde_json::json!({"streams": streams})))
    };
    let mut replies: Vec<_> = rounds.iter().map(|r| reply(r)).collect();
    let last = rounds.last().copied().unwrap_or(&[]);
    replies.extend((0..40).map(|_| reply(last)));
    crate::hsauth::testkit::client(&crate::hsauth::testkit::Fake::new(replies))
}

/// the usual wait (the tests keep the real one: the clock they move is a made-up one).
fn every(_: &App) -> Duration {
    EVERY
}

#[test]
fn a_twitch_login_that_may_read_follows_gets_went_live_and_switched_to_rows_in_the_open_tabs() {
    let (base, seen) = helix(|n, _| match n {
        // the first read: two pages
        0 => page(&[stream("amy_7", "Doom")], Some("abc123")),
        1 => page(&[stream("old_7", "Quake")], None),
        2 => page(&[stream("amy_7", "Doom"), stream("old_7", "Quake")], None),
        // then amy changes game and a new channel goes live
        _ => page(
            &[
                stream("amy_7", "Heretic"),
                stream("old_7", "Quake"),
                stream("new_7", "Myst"),
            ],
            None,
        ),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    let t0 = Instant::now();
    let t = start(&mut a, t0);
    assert!(words(&a).is_empty(), "the first read only starts the book");
    {
        let asked = seen.lock().unwrap();
        assert_eq!(asked.len(), 2, "two pages");
        for want in [
            "get /streams/followed?",
            "user_id=11",
            "first=100",
            "bearer tok",
            "client-id: cid",
        ] {
            assert!(
                asked[0].to_lowercase().contains(want),
                "{want}: {}",
                asked[0]
            );
        }
        assert!(asked[1].contains("after=abc123"), "{}", asked[1]);
    }
    // not due yet: nothing is asked
    poll(&mut a, t + EVERY - Duration::from_secs(1));
    assert_eq!(seen.lock().unwrap().len(), 2);
    let t = t + every(&a);
    poll(&mut a, t);
    assert!(words(&a).is_empty(), "same list, no rows");
    poll(&mut a, t + EVERY);
    assert_eq!(
        words(&a),
        ["amy_7 switched to Heretic", "new_7 went live — Myst"]
    );
    assert!(
        !a.status
            .as_deref()
            .unwrap_or_default()
            .contains("went live"),
        "the rows are the news: the line by the box does not say it too"
    );
    // the streamer's id rides along, for the name's paint
    let m = &a.channels[0].messages[0];
    assert_eq!(m.uid.as_deref(), Some("77"));
}

#[test]
fn polled_rows_stay_in_chat_and_never_land_in_the_mentions_tab() {
    let (base, _) = helix(|n, _| match n {
        0 | 1 => page(&[stream("amy_7", "Doom")], None),
        _ => page(&[stream("amy_7", "Heretic"), stream("new_7", "Myst")], None),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    crate::special::add(&mut a, TabKind::Mentions);
    let tab = crate::special::find(&a, TabKind::Mentions).unwrap();
    let t = start(&mut a, Instant::now());
    poll(&mut a, t + EVERY);
    poll(&mut a, t + EVERY + EVERY);
    assert_eq!(
        words(&a),
        ["amy_7 switched to Heretic", "new_7 went live — Myst"],
        "the rows are in chat"
    );
    assert!(
        a.channels[tab].messages.is_empty(),
        "none in the mentions tab"
    );
}

#[test]
fn a_first_game_waits_for_the_go_live_it_rides_with_then_lands() {
    let (base, _) = helix(|n, _| match n {
        0 => page(&[], None),
        1 => page(&[stream("new_7", "")], None),
        _ => page(&[stream("new_7", "Doom")], None),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    let mut t = start(&mut a, Instant::now());
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["new_7 went live"]);
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        ["new_7 went live"],
        "held, as the server's first game is"
    );
    assert!(crate::feed::release_held(&mut a, 3_600_000));
    assert_eq!(words(&a), ["new_7 went live", "new_7 switched to Doom"]);
}

#[test]
fn a_switched_off_row_is_not_drawn_and_nothing_is_polled_when_all_are_off() {
    let (base, seen) = helix(|n, _| match n {
        0 => page(&[stream("amy_7", "Doom")], None),
        _ => page(&[stream("amy_7", "Quake"), stream("new_7", "Doom")], None),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    a.events.set(Switch::Online, false);
    let mut t = start(&mut a, Instant::now());
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["amy_7 switched to Quake"]);
    a.events.set(Switch::Game, false);
    a.events.set(Switch::Offline, false);
    for k in 1..4 {
        poll(&mut a, t + EVERY * k);
    }
    assert_eq!(
        seen.lock().unwrap().len(),
        2,
        "no row kind shows, so nothing is asked"
    );
}

#[test]
fn with_a_heatsync_login_the_server_sends_the_follows_rows_and_only_the_open_tabs_are_polled() {
    let (base, seen) = helix(|_, _| page(&[], None));
    let (status, asked) = script(vec![said(r#"{"live":[]}"#)]);
    let mut a = app(Some(login(&[FOLLOWS])), &base, status);
    a.special.local_follows.add("123", "amy_7");
    a.hs = Some(signed_in(&[]));
    let t = Instant::now();
    for k in 0..4 {
        poll(&mut a, t + EVERY * k);
    }
    assert!(seen.lock().unwrap().is_empty(), "twitch is not asked");
    let asked = asked.lock().unwrap();
    assert!(!asked.is_empty());
    assert!(
        asked
            .iter()
            .all(|c| c.0 == ["x_7".to_string()] && c.1 == ["ex_p5".to_string()]),
        "the tabs only, not amy_7: {asked:?}"
    );
}

/// a heatsync login: the follows' rows are the server's, but a tab's room may never speak, so the open tabs get the
/// read's rows too, in every room tab; the room's own frame for the same switch, before or after, is the same row
#[test]
fn with_a_login_open_tabs_get_rows_from_the_read_and_one_event_is_one_row() {
    let (status, _) = script(vec![
        said(r#"{"live":["x_7"],"games":{"x_7":"Doom"}}"#),
        said(r#"{"live":["x_7"],"games":{"x_7":"Heretic"}}"#),
        said(r#"{"live":["x_7"],"games":{"x_7":"Quake"}}"#),
    ]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.hs = Some(signed_in(&[]));
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first read only starts the book");
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        ["x_7 switched to Heretic"],
        "the read's row, in every room tab"
    );
    // the room says the next switch first; the read minutes later says the same game: not a second row
    let room = heatsync_core::proto::parse(
        r#"{"type":"stream:update","platform":"twitch","channel":"x_7","game":"Quake","prevGame":"Heretic"}"#,
    );
    let heatsync_core::proto::Event::Chat(l) = room else {
        panic!("not a line")
    };
    crate::feed::take_line(&mut a, l, 400_000);
    assert_eq!(room_rows(&a, 0).len(), 2);
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(room_rows(&a, 0).len(), 2, "{:?}", room_rows(&a, 0));
}

/// the room signs a channel off; the read's two misses later say nothing more. and a tab closed while its channel is
/// live is not "offline"
#[test]
fn a_sign_off_the_room_said_and_a_closed_tab_are_no_second_row() {
    let (status, _) = script(vec![
        said(r#"{"live":["x_7"],"games":{"x_7":"Doom"}}"#),
        said(r#"{"live":[]}"#),
    ]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.events.set(heatsync_core::events::Switch::Offline, true);
    let mut t = start(&mut a, Instant::now());
    let room = heatsync_core::proto::parse(
        r#"{"type":"stream:offline","platform":"twitch","channel":"x_7"}"#,
    );
    let heatsync_core::proto::Event::Chat(l) = room else {
        panic!("not a line")
    };
    crate::feed::take_line(&mut a, l, 1_000);
    for _ in 0..3 {
        t += every(&a);
        poll(&mut a, t);
    }
    assert_eq!(room_rows(&a, 0), ["x_7 went offline"]);
    // a tab closed while its channel is live: the next reads do not call it offline
    let (status, _) = script(vec![said(
        r#"{"live":["x_7","ex_p5"],"kickLive":["ex_p5"],"games":{"x_7":"Doom"}}"#,
    )]);
    let mut b = app(None, "http://127.0.0.1:1", status);
    b.events.set(heatsync_core::events::Switch::Offline, true);
    let mut t = start(&mut b, Instant::now());
    b.channels.remove(1);
    b.emotes.remove(1);
    for _ in 0..4 {
        t += every(&b);
        poll(&mut b, t);
    }
    assert!(
        b.channels
            .iter()
            .all(|c| c.messages.iter().all(|m| m.note.is_none())),
        "no row at all"
    );
}

#[test]
fn a_login_without_the_follows_permission_says_one_quiet_line_and_asks_twitch_nothing() {
    let (base, seen) = helix(|_, _| panic!("helix was asked"));
    let mut a = app(Some(login(&["chat:read"])), &base, no_status());
    let mut t = start(&mut a, Instant::now());
    assert_eq!(
        a.status.as_deref(),
        Some(crate::union::older_text().as_str()),
        "the one line, naming the command"
    );
    // said once a run: cleared, it is not said again on any round
    a.status = None;
    for _ in 0..5 {
        t += every(&a);
        poll(&mut a, t);
    }
    assert_eq!(a.status, None, "not on any round");
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_login_with_everything_and_a_person_with_no_twitch_login_hear_nothing() {
    let all: Vec<&str> = crate::union::twitch();
    let (base, _seen) = helix(|_, _| page(&[], None));
    let mut a = app(Some(login(&all)), &base, no_status());
    start(&mut a, Instant::now());
    assert_eq!(a.status, None, "a full login is never told anything");
    // kick only, or youtube only: no twitch login, nothing about twitch
    let mut k = app(None, &base, no_status());
    start(&mut k, Instant::now());
    assert_eq!(k.status, None);
}

#[test]
fn follows_kept_here_with_no_login_say_went_live_for_twitch_and_kick_but_never_switched_to() {
    let answers: Calls = Default::default();
    let asked: Calls = Default::default();
    {
        let mut v = answers.lock().unwrap();
        v.push((vec![], vec![]));
        v.push((vec!["amy_7".into()], vec!["kim".into()]));
        v.push((vec!["amy_7".into()], vec!["kim".into()]));
    }
    let (ans, log) = (answers.clone(), asked.clone());
    let status: Ask = Arc::new(move |t, k| {
        log.lock().unwrap().push((t.to_vec(), k.to_vec()));
        let (live, kick_live) = ans.lock().unwrap().remove(0);
        Some(http::LiveStatus {
            live,
            kick_live,
            ..Default::default()
        })
    });
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.special.local_follows.add("123", "Amy_7");
    a.special.local_follows.add("kick_9", "Kim");
    // a heatsync account's own id names no platform: not asked about
    a.special.local_follows.add("u-5", "ghost");
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty());
    // the follows are asked about (with the open tabs, which this app has too), the account's own id is not
    let first = asked.lock().unwrap()[0].clone();
    assert!(first.0.contains(&"amy_7".to_string()) && first.1.contains(&"kim".to_string()));
    assert!(!first.0.iter().chain(&first.1).any(|n| n == "ghost"));
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["kim went live", "amy_7 went live"]);
    assert_eq!(a.channels[0].messages[1].uid.as_deref(), Some("123"));
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a).len(), 2, "no game, so nothing says switched to");
}

// a kick channel put on the list by the pasted /kickfollows line is a follow kept here like any other: the rows ask
// live-status about its name, and its go-live is told (the rows asmongold and sukasblood were missing)
#[test]
fn kick_channels_from_the_pasted_line_are_asked_about_and_say_went_live() {
    let answers: Calls = Default::default();
    let asked: Calls = Default::default();
    {
        let mut v = answers.lock().unwrap();
        v.push((vec![], vec![]));
        v.push((vec![], vec!["sukasblood".into()]));
        v.push((vec![], vec!["sukasblood".into()]));
    }
    let (ans, log) = (answers.clone(), asked.clone());
    let status: Ask = Arc::new(move |t, k| {
        log.lock().unwrap().push((t.to_vec(), k.to_vec()));
        let (live, kick_live) = ans.lock().unwrap().remove(0);
        Some(http::LiveStatus {
            live,
            kick_live,
            ..Default::default()
        })
    });
    let mut a = app(None, "http://127.0.0.1:1", status);
    crate::kickfollows::landed(
        &mut a,
        Box::new(crate::kickfollows::Got {
            found: vec![
                ("kick_11".into(), "asmongold".into()),
                ("kick_12".into(), "sukasblood".into()),
            ],
            ..Default::default()
        }),
    );
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first answer is the baseline");
    let first = asked.lock().unwrap()[0].clone();
    assert!(
        first.1.contains(&"asmongold".to_string()) && first.1.contains(&"sukasblood".to_string()),
        "both kick names are asked about: {first:?}"
    );
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["sukasblood went live"]);
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a).len(), 1, "told once");
}

#[test]
fn a_server_that_names_the_game_puts_it_on_the_went_live_row_and_a_change_of_it_says_switched_to() {
    let answered: Arc<Mutex<Vec<http::LiveStatus>>> = Default::default();
    {
        let on = |live: &[&str], kick: &[&str], g: &[(&str, &str)], kg: &[(&str, &str)]| {
            let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
            let m = |a: &[(&str, &str)]| {
                a.iter()
                    .map(|(l, g)| (l.to_string(), g.to_string()))
                    .collect()
            };
            http::LiveStatus {
                live: v(live),
                kick_live: v(kick),
                games: m(g),
                kick_games: m(kg),
                ..Default::default()
            }
        };
        let mut v = answered.lock().unwrap();
        v.push(on(&[], &[], &[], &[]));
        v.push(on(
            &["amy_7"],
            &["kim"],
            &[("amy_7", "Doom")],
            &[("kim", "Just Chatting")],
        ));
        v.push(on(
            &["amy_7"],
            &["kim"],
            &[("amy_7", "Heretic")],
            &[("kim", "Just Chatting")],
        ));
    }
    let ans = answered.clone();
    let status: Ask = Arc::new(move |_, _| Some(ans.lock().unwrap().remove(0)));
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.special.local_follows.add("123", "Amy_7");
    a.special.local_follows.add("kick_9", "Kim");
    let mut t = start(&mut a, Instant::now());
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        ["kim went live — Just Chatting", "amy_7 went live — Doom"]
    );
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a)[2..],
        ["amy_7 switched to Heretic"],
        "a change of game says it; a game that did not change says nothing"
    );
}

/// a cold lookup lists a channel live with no game, and the game comes on a later read: absent is unknown, never a
/// switch. the go-live row is filled in only while it is still the latest line; a game that then truly changes is
/// a switch.
#[test]
fn a_game_that_arrives_after_the_go_live_is_filled_in_never_a_switch() {
    let on = |live: &[&str], kick: &[&str], g: &[(&str, &str)], kg: &[(&str, &str)]| {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        let m = |a: &[(&str, &str)]| {
            a.iter()
                .map(|(l, g)| (l.to_string(), g.to_string()))
                .collect()
        };
        http::LiveStatus {
            live: v(live),
            kick_live: v(kick),
            games: m(g),
            kick_games: m(kg),
            ..Default::default()
        }
    };
    let answered: Arc<Mutex<Vec<http::LiveStatus>>> = Arc::new(Mutex::new(vec![
        on(&[], &[], &[], &[]),
        // both go live, neither game known yet
        on(&["amy_7"], &["kim"], &[], &[]),
        // kim's game arrives, but amy's row is the latest line: kim's stays as it was said
        on(&["amy_7"], &["kim"], &[], &[("kim", "Just Chatting")]),
        // amy's arrives and hers is the latest: filled in
        on(
            &["amy_7"],
            &["kim"],
            &[("amy_7", "Doom")],
            &[("kim", "Just Chatting")],
        ),
        // a read that names no game again changes nothing
        on(&["amy_7"], &["kim"], &[], &[]),
        // a game that truly changed
        on(
            &["amy_7"],
            &["kim"],
            &[("amy_7", "Heretic")],
            &[("kim", "Just Chatting")],
        ),
    ]));
    let ans = answered.clone();
    let status: Ask = Arc::new(move |_, _| Some(ans.lock().unwrap().remove(0)));
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.special.local_follows.add("123", "Amy_7");
    a.special.local_follows.add("kick_9", "Kim");
    let mut t = start(&mut a, Instant::now());
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["kim went live", "amy_7 went live"]);
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        ["kim went live", "amy_7 went live"],
        "kim's game is known now, but her row is not the latest: nothing said, no switch"
    );
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        ["kim went live", "amy_7 went live — Doom"],
        "the latest go-live row takes its game; nothing is added"
    );
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a).len(), 2, "a read with no game says nothing");
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a)[2..],
        ["amy_7 switched to Heretic"],
        "a change from one known game to another is a switch"
    );
}

#[test]
fn live_status_games_are_read_by_login_and_a_shape_that_is_not_that_is_no_games() {
    let st: http::LiveStatus = serde_json::from_str(
        r#"{"live":["a"],"kickLive":["k"],"games":{"A":"Doom","b":"","c":null,"d":7},"kickGames":{"k":" Just Chatting "}}"#,
    )
    .unwrap();
    assert_eq!(st.games.len(), 1);
    assert_eq!(st.games.get("a").map(String::as_str), Some("Doom"));
    assert_eq!(
        st.kick_games.get("k").map(String::as_str),
        Some("Just Chatting")
    );
    // an older server has neither; a newer shape this does not know must not fail the whole answer
    let old: http::LiveStatus = serde_json::from_str(r#"{"live":["a"]}"#).unwrap();
    assert!(old.games.is_empty() && old.kick_games.is_empty());
    let odd: http::LiveStatus =
        serde_json::from_str(r#"{"live":["a"],"games":["Doom"],"kickGames":"x"}"#).unwrap();
    assert_eq!(odd.live, ["a"]);
    assert!(odd.games.is_empty() && odd.kick_games.is_empty());
}

#[test]
fn a_busy_twitch_waits_longer_each_time_and_a_failed_read_changes_nothing() {
    let (base, seen) = helix(|n, _| match n {
        0 => page(&[stream("amy_7", "Doom")], None),
        // 429, then a good first page followed by a 500 on the second: neither may read as a change
        1 => (429, "{}".into()),
        2 => page(&[stream("new_7", "Doom")], Some("c2")),
        3 => (500, "{}".into()),
        _ => page(&[stream("amy_7", "Doom"), stream("new_7", "Doom")], None),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    let e = every(&a);
    let mut t = start(&mut a, Instant::now());
    t += e;
    poll(&mut a, t);
    assert_eq!(seen.lock().unwrap().len(), 2, "the 429");
    // twice as long before the next ask
    poll(&mut a, t + e);
    assert_eq!(
        seen.lock().unwrap().len(),
        2,
        "one wait is not enough after a 429"
    );
    t += e * 2;
    poll(&mut a, t);
    assert_eq!(seen.lock().unwrap().len(), 4, "the half list and its 500");
    assert!(words(&a).is_empty(), "a half list is no news");
    // and four times after the second failure
    poll(&mut a, t + e * 3);
    assert_eq!(seen.lock().unwrap().len(), 4);
    t += e * 4;
    poll(&mut a, t);
    assert_eq!(seen.lock().unwrap().len(), 5);
    assert_eq!(
        words(&a),
        ["new_7 went live — Doom"],
        "the good read, against the last good one"
    );
    // a good read goes back to the usual wait
    poll(&mut a, t + e);
    assert_eq!(seen.lock().unwrap().len(), 6);
}

#[test]
fn the_wait_stops_growing_at_its_cap() {
    let (base, _) = helix(|_, _| (503, "{}".into()));
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    let mut t = start(&mut a, Instant::now());
    for _ in 0..12 {
        t += a.special.live_rows.ends.cap;
        poll(&mut a, t);
    }
    assert_eq!(a.special.live_rows.wait, a.special.live_rows.ends.cap);
}

#[test]
fn a_channel_hidden_on_this_machine_says_nothing() {
    let (base, _) = helix(|n, _| match n {
        0 => page(&[], None),
        _ => page(&[stream("new_7", "Doom")], None),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    a.special.local_hidden.add(Platform::Twitch, "new_7");
    let mut t = start(&mut a, Instant::now());
    t += every(&a);
    poll(&mut a, t);
    assert!(words(&a).is_empty());
}

#[test]
fn a_login_without_the_permission_still_reads_the_follows_kept_here_with_no_ask() {
    let live: Ask = Arc::new(|t, _| {
        Some(http::LiveStatus {
            live: t.to_vec(),
            ..Default::default()
        })
    });
    let (base, seen) = helix(|_, _| panic!("helix was asked"));
    let mut a = app(Some(login(&["chat:read"])), &base, live);
    a.special.local_follows.add("123", "amy_7");
    // the first read is the book: nobody is news, and nothing is asked (only the one quiet line about the older login)
    let mut t = start(&mut a, Instant::now());
    assert_eq!(
        a.status.as_deref(),
        Some(crate::union::older_text().as_str())
    );
    assert!(words(&a).is_empty());
    a.special.local_follows.add("124", "bob_7");
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["bob_7 went live"]);
    assert!(seen.lock().unwrap().is_empty());
}

/// live-status as it answers: who is live on each platform and the game each is playing (the shape the server
/// sends, `{"live":[..],"kickLive":[..],"games":{..},"kickGames":{..}}`)
fn said(raw: &str) -> http::LiveStatus {
    serde_json::from_str(raw).unwrap()
}

/// an Ask that answers each call with the next scripted answer and keeps what it was asked.
fn script(answers: Vec<http::LiveStatus>) -> (Ask, Calls) {
    let asked: Calls = Default::default();
    let (log, left) = (asked.clone(), Arc::new(Mutex::new(answers)));
    let ask: Ask = Arc::new(move |t, k| {
        log.lock().unwrap().push((t.to_vec(), k.to_vec()));
        let mut v = left.lock().unwrap();
        Some(if v.len() > 1 {
            v.remove(0)
        } else {
            v[0].clone()
        })
    });
    (ask, asked)
}

fn room_rows(a: &App, tab: usize) -> Vec<String> {
    a.channels[tab]
        .messages
        .iter()
        .filter_map(|m| m.note.as_ref().map(|n| format!("{} {}", m.user, n.what)))
        .collect()
}

/// no heatsync login, no follows kept: the channels open as tabs are still read, their games come with live-status,
/// and a go-live and a switch land as rows (what a signed-out twitch-only app saw nothing of)
#[test]
fn open_tabs_that_nobody_follows_get_went_live_and_switched_to_rows() {
    let (status, asked) = script(vec![
        said(r#"{"live":["x_7"],"kickLive":[],"games":{"x_7":"Diablo II"}}"#),
        said(
            r#"{"live":["x_7"],"kickLive":["ex_p5"],"games":{"x_7":"Diablo II: Resurrected"},"kickGames":{"ex_p5":"Just Chatting"}}"#,
        ),
    ]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first read only starts the book");
    assert_eq!(
        asked.lock().unwrap()[0],
        (vec!["x_7".to_string()], vec!["ex_p5".to_string()]),
        "the two tabs, twitch and kick"
    );
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        [
            "ex_p5 went live — Just Chatting",
            "x_7 switched to Diablo II: Resurrected"
        ]
    );
}

/// a twitch login that reads follows names twitch channels only: a kick channel kept as a follow here is asked about on
/// its own (live-status), so its go-live is a row too (asmongold on kick, 12-29: heard by the extension alone)
#[test]
fn a_kick_follow_kept_here_says_went_live_with_a_twitch_login_that_reads_follows() {
    let (base, _) = helix(|_, _| page(&[stream("amy_7", "Doom")], None));
    let (status, asked) = script(vec![
        said(r#"{"live":[],"kickLive":[]}"#),
        said(r#"{"live":[],"kickLive":["kim"],"kickGames":{"kim":"Slots"}}"#),
    ]);
    let mut a = app(Some(login(&[FOLLOWS])), &base, status);
    a.special.local_follows.add("kick_9", "Kim");
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty());
    // the test app's own two tabs are asked too; the followed twitch channel is not (helix names it)
    let first = asked.lock().unwrap()[0].clone();
    assert!(first.1.contains(&"kim".to_string()) && !first.0.contains(&"amy_7".to_string()));
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["kim went live — Slots"]);
}

/// the room told the switch first (a frame at once), then the read an hour-ish later sees the same game: one row
#[test]
fn a_switch_the_room_already_told_is_not_told_again_by_the_read() {
    let (status, _) = script(vec![
        said(r#"{"live":["x_7"],"games":{"x_7":"Doom"}}"#),
        said(r#"{"live":["x_7"],"games":{"x_7":"Heretic"}}"#),
    ]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    let mut t = start(&mut a, Instant::now());
    let room = heatsync_core::proto::parse(
        r#"{"type":"stream:update","platform":"twitch","channel":"x_7","game":"Heretic","prevGame":"Doom"}"#,
    );
    let heatsync_core::proto::Event::Chat(l) = room else {
        panic!("not a line")
    };
    crate::feed::take_line(&mut a, l, 1_000);
    assert_eq!(
        room_rows(&a, 0),
        ["x_7 switched to Heretic"],
        "the room's own row"
    );
    t += every(&a);
    poll(&mut a, t);
    // 90 seconds on: past the 60s text dedupe, so only the game memory can stop the repeat
    let held: Vec<_> = (0..a.channels.len()).map(|i| room_rows(&a, i)).collect();
    assert_eq!(held[0], ["x_7 switched to Heretic"], "{held:?}");
    assert_eq!(
        held[1], held[0],
        "the news is in every room tab, once: {held:?}"
    );
}

/// a twitch login that reads follows: helix names the followed channels, and a tab it does not name is asked on its
/// own through live-status (only that tab, not the followed ones)
#[test]
fn a_followed_list_from_twitch_also_reads_the_tabs_it_does_not_name() {
    let (base, _) = helix(|_, _| page(&[stream("amy_7", "Doom")], None));
    let (status, asked) = script(vec![
        said(r#"{"live":["x_7"],"games":{"x_7":"Doom"}}"#),
        said(r#"{"live":["x_7"],"games":{"x_7":"Heretic"}}"#),
    ]);
    let mut a = app(Some(login(&[FOLLOWS])), &base, status);
    let mut t = start(&mut a, Instant::now());
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["x_7 switched to Heretic"]);
    assert_eq!(
        asked.lock().unwrap()[0],
        (vec!["x_7".to_string()], vec!["ex_p5".to_string()]),
        "the tabs, not amy_7"
    );
}

/// a channel the account follows with no tab open: its switch and go-live reach the room tabs by the account's live
/// list alone (the server's frame for it never arrives), and are told once when the frame comes too, in either order;
/// a switch back is news again
#[test]
fn a_followed_channel_with_no_tab_is_heard_by_the_accounts_list_alone_and_once_when_the_frame_comes_too(
) {
    let (status, _) = script(vec![said(r#"{"live":[]}"#)]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.hs = Some(signed_in(&[
        &[("burke_7", "Doom")],
        &[("burke_7", "Heretic")],
        &[("burke_7", "Heretic"), ("new_7", "Myst")],
        &[("burke_7", "Quake"), ("new_7", "Myst")],
        &[("burke_7", "Quake"), ("new_7", "Myst")],
        &[("burke_7", "Heretic"), ("new_7", "Myst")],
    ]));
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first read starts the book");
    // list only: the switch and the go-live
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["burke_7 switched to Heretic"]);
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(
        words(&a),
        ["burke_7 switched to Heretic", "new_7 went live — Myst"]
    );
    // the frame first, then the list says the same: still one row
    let frame = |g: &str, prev: &str| {
        let raw = format!(
            r#"{{"type":"follow:stream:update","platform":"twitch","channel":"burke_7","game":"{g}","prevGame":"{prev}"}}"#
        );
        match heatsync_core::proto::parse(&raw) {
            heatsync_core::proto::Event::Chat(l) => l,
            _ => panic!("not a line"),
        }
    };
    crate::feed::take_line(&mut a, frame("Quake", "Heretic"), 500_000);
    assert_eq!(words(&a).len(), 3);
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a).len(), 3, "{:?}", words(&a));
    // the list first, then the frame: one row, and back to the game it left is news again
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a).len(), 3, "the same game again is nothing");
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a).len(), 4, "{:?}", words(&a));
    crate::feed::take_line(&mut a, frame("Heretic", "Quake"), 900_000);
    assert_eq!(words(&a).len(), 4, "{:?}", words(&a));
}

/// a heatsync login whose live list cannot be read (the server turns the token down, or does not answer): the rows still
/// come, from the follows kept on this machine
#[test]
fn a_login_whose_list_cannot_be_read_falls_to_this_machines_own_follows() {
    let (status, asked) = script(vec![
        said(r#"{"live":["amy_7"],"games":{"amy_7":"Doom"}}"#),
        said(r#"{"live":["amy_7"],"games":{"amy_7":"Heretic"}}"#),
    ]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    a.special.local_follows.add("123", "amy_7");
    let refused: Vec<_> = (0..20)
        .map(|_| Ok((401, serde_json::json!({"error": "no"}))))
        .collect();
    a.hs = Some(crate::hsauth::testkit::client(
        &crate::hsauth::testkit::Fake::new(refused),
    ));
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first read starts the book");
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["amy_7 switched to Heretic"]);
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.0.contains(&"amy_7".to_string())),
        "the kept follow was asked about"
    );
}

/// a helix whose list of live follows is `live`, whose followed channels are `dansgaming` (id 31), and whose channel
/// pages say the category in `game` right now.
fn channel_pages(live: Vec<serde_json::Value>, game: Arc<Mutex<String>>) -> (String, Seen) {
    helix(move |_, line| {
        if line.contains("/streams/followed") {
            page(&live, None)
        } else if line.contains("/channels/followed") {
            (
                200,
                serde_json::json!({"data": [{"broadcaster_id": "31", "broadcaster_login": "dansgaming"}], "pagination": {}})
                    .to_string(),
            )
        } else {
            let g = game.lock().unwrap().clone();
            (
                200,
                serde_json::json!({"data": [{"broadcaster_id": "31", "broadcaster_login": "dansgaming", "game_name": g, "title": "t"}]})
                    .to_string(),
            )
        }
    })
}

fn calls(seen: &Seen, path: &str) -> usize {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|h| h.to_lowercase().starts_with(&format!("get {path}")))
        .count()
}

/// twitch's list of live follows never names a category set before the stream starts: the channel's own page does,
/// so the switch is a row, in every room tab, though the channel is not live and was never in the list
#[test]
fn a_category_set_before_going_live_is_a_switched_to_row_read_from_the_channels_page() {
    let game = Arc::new(Mutex::new("Just Chatting".to_string()));
    let (base, seen) = channel_pages(vec![], game.clone());
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    a.special.live_rows.ends.games = Some(GAMES);
    a.special.live_rows.ends.fast = FAST;
    let t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first read only starts the book");
    assert_eq!(
        (
            calls(&seen, "/channels/followed"),
            calls(&seen, "/channels?")
        ),
        (1, 1)
    );
    let q = seen
        .lock()
        .unwrap()
        .iter()
        .find(|h| h.to_lowercase().contains("get /channels?"))
        .cloned()
        .unwrap();
    assert!(
        q.contains("broadcaster_id=31")
            && q.to_lowercase().contains("bearer tok")
            && q.to_lowercase().contains("client-id: cid"),
        "{q}"
    );
    *game.lock().unwrap() = "Elden Ring".into();
    // the stream list and the channel pages are both read every 30s, not before
    poll(&mut a, t + GAMES - Duration::from_secs(1));
    assert!(words(&a).is_empty());
    assert_eq!(calls(&seen, "/channels?"), 1);
    poll(&mut a, t + GAMES);
    assert_eq!(words(&a), ["dansgaming switched to Elden Ring"]);
    assert_eq!(
        (
            calls(&seen, "/channels/followed"),
            calls(&seen, "/channels?")
        ),
        (1, 2),
        "who is followed is read once, not every round"
    );
    // told once
    poll(&mut a, t + GAMES + FAST);
    poll(&mut a, t + GAMES + GAMES);
    assert_eq!(words(&a), ["dansgaming switched to Elden Ring"]);
}

/// the same switch heard from the list of live streams and from the channel's page in one round is one row
#[test]
fn a_switch_both_the_live_list_and_the_channels_page_say_is_one_row() {
    let game = Arc::new(Mutex::new("Just Chatting".to_string()));
    let (base, _) = {
        let g = game.clone();
        helix(move |_, line| {
            let now = g.lock().unwrap().clone();
            if line.contains("/streams/followed") {
                page(&[stream("dansgaming", &now)], None)
            } else if line.contains("/channels/followed") {
                (
                    200,
                    serde_json::json!({"data": [{"broadcaster_id": "31"}], "pagination": {}})
                        .to_string(),
                )
            } else {
                (
                    200,
                    serde_json::json!({"data": [{"broadcaster_id": "31", "broadcaster_login": "dansgaming", "game_name": now}]})
                        .to_string(),
                )
            }
        })
    };
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    a.special.live_rows.ends.games = Some(GAMES);
    let t = start(&mut a, Instant::now());
    *game.lock().unwrap() = "Elden Ring".into();
    poll(&mut a, t + EVERY);
    assert_eq!(words(&a), ["dansgaming switched to Elden Ring"]);
}

/// heller, 12-29: Dune -> Stonewards while not live, live on Stonewards 22s later. both are found on one round: the
/// switch is told first, then the go-live, as the extension tells them
#[test]
fn a_switch_set_before_going_live_is_told_ahead_of_the_go_live_it_led_into() {
    let game = Arc::new(Mutex::new("Dune".to_string()));
    let live = Arc::new(Mutex::new(false));
    let (base, _) = {
        let (g, l) = (game.clone(), live.clone());
        helix(move |_, line| {
            let now = g.lock().unwrap().clone();
            if line.contains("/streams/followed") {
                if *l.lock().unwrap() {
                    page(&[stream("dansgaming", &now)], None)
                } else {
                    page(&[], None)
                }
            } else if line.contains("/channels/followed") {
                (
                    200,
                    serde_json::json!({"data": [{"broadcaster_id": "31"}], "pagination": {}})
                        .to_string(),
                )
            } else {
                (
                    200,
                    serde_json::json!({"data": [{"broadcaster_id": "31", "broadcaster_login": "dansgaming", "game_name": now}]})
                        .to_string(),
                )
            }
        })
    };
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    a.special.live_rows.ends.games = Some(GAMES);
    a.special.live_rows.ends.fast = FAST;
    let t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty());
    *game.lock().unwrap() = "Stonewards".into();
    *live.lock().unwrap() = true;
    poll(&mut a, t + FAST);
    assert_eq!(
        words(&a),
        [
            "dansgaming switched to Stonewards",
            "dansgaming went live — Stonewards"
        ]
    );
    // and a switch after the go-live is one row after it
    *game.lock().unwrap() = "WARDOGS".into();
    poll(&mut a, t + FAST + FAST);
    assert_eq!(
        words(&a),
        [
            "dansgaming switched to Stonewards",
            "dansgaming went live — Stonewards",
            "dansgaming switched to WARDOGS"
        ]
    );
}

/// a go-live is heard within 30s of twitch's list showing it, not 90
#[test]
fn twitchs_own_list_is_read_every_thirty_seconds() {
    let (base, _) = helix(|n, _| match n {
        0 => page(&[], None),
        _ => page(&[stream("new_7", "Myst")], None),
    });
    let mut a = app(Some(login(&[FOLLOWS])), &base, no_status());
    a.special.live_rows.ends.fast = FAST;
    let t = start(&mut a, Instant::now());
    poll(&mut a, t + FAST - Duration::from_secs(1));
    assert!(words(&a).is_empty(), "not due yet");
    poll(&mut a, t + FAST);
    assert_eq!(words(&a), ["new_7 went live — Myst"]);
}

/// channels followed by name only (no heatsync id, no twitch follow): with no login at all they are asked of live-status
/// and a go-live lands as a row, the game on it when the server names it
#[test]
fn channels_followed_by_name_only_say_went_live_with_no_login_at_all() {
    let (status, asked) = script(vec![
        said(r#"{"live":[],"kickLive":[]}"#),
        said(r#"{"live":["amy_7"],"kickLive":["kim"],"games":{"amy_7":"Doom"}}"#),
    ]);
    let mut a = app(None, "http://127.0.0.1:1", status);
    assert!(a.special.local_follows.is_empty());
    a.special
        .local_watch
        .add(heatsync_core::Platform::Twitch, "Amy_7");
    a.special
        .local_watch
        .add(heatsync_core::Platform::Kick, "kim");
    let mut t = start(&mut a, Instant::now());
    assert!(words(&a).is_empty(), "the first read is the book, not news");
    let first = asked.lock().unwrap()[0].clone();
    assert!(first.0.contains(&"amy_7".to_string()) && first.1.contains(&"kim".to_string()));
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["kim went live", "amy_7 went live — Doom"]);
}

/// a twitch login that reads follows does not list a channel the person never followed on twitch: the name-only
/// ones are asked on their own beside it, so they are not lost to the better source
#[test]
fn a_twitch_login_does_not_take_the_name_only_channels_away() {
    let (base, _) = helix(|_, _| page(&[stream("amy_7", "Doom")], None));
    let (status, asked) = script(vec![
        said(r#"{"live":[],"kickLive":[]}"#),
        said(r#"{"live":[],"kickLive":["kim"]}"#),
    ]);
    let mut a = app(Some(login(&[FOLLOWS])), &base, status);
    a.special
        .local_watch
        .add(heatsync_core::Platform::Kick, "kim");
    let mut t = start(&mut a, Instant::now());
    assert!(asked.lock().unwrap()[0].1.contains(&"kim".to_string()));
    t += every(&a);
    poll(&mut a, t);
    assert_eq!(words(&a), ["kim went live"]);
}
