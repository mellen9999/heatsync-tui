//! the mod log watch (the site's chat/mod-log-watch.js, the desktop's app/modwatch.rs): heatsync names the
//! moderator behind each ban, timeout, unban and delete in a twitch room you moderate (`modlog:action`,
//! the mod log tab) only while something keeps a watch alive for that room. so each open twitch room is asked
//! for once (`POST /api/cli/mod/log-watch`), at once for a room opened since, and renewed every 25 minutes;
//! the server drops a watch nobody renewed for 48 hours, which is how it stops: a room closed, a login gone
//! or the app ended just stops being asked.
//!
//! twitch itself says which rooms you moderate: a room you do not gets `not_moderator`, is not asked again
//! for six hours, and costs nothing else. one ask at a time, a second apart, so a start with many tabs
//! never bursts. everything else is quiet and the feature stays off for the run: a server without the route
//! (404), a login without the mod panel or the modlog permission (403, 409; the site's mod log tab offers
//! that permission), a dead login (401). nothing is said, the tab just keeps naming nobody.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::{Platform, TabKind};
#[cfg(not(test))]
use serde_json::json;
use serde_json::Value;

use crate::app::App;
use crate::hsauth::Client;

#[cfg(not(test))]
const PATH: &str = "/api/cli/mod/log-watch";
/// a room being watched is asked for again after this (the site's: the server keeps a watch 48 hours).
const RENEW: Duration = Duration::from_secs(25 * 60);
/// a room twitch said we do not moderate is asked about again after this.
const NOT_MOD: Duration = Duration::from_secs(6 * 3600);
/// a room whose ask got no answer worth keeping (busy, a server hiccup, no network) is asked again after this.
const RETRY: Duration = Duration::from_secs(5 * 60);
/// the least time between two asks.
const GAP: Duration = Duration::from_secs(1);
/// the most rooms watched.
const MAX_ROOMS: usize = 50;

/// what one ask came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// the watch is on.
    Watching,
    /// twitch says this login does not moderate the room.
    NotMod,
    /// no answer worth keeping: ask again soon.
    Later,
    /// this run cannot use the feature at all.
    Stop,
}

/// the answer to an ask, as a verdict.
pub(crate) fn verdict(status: u16, v: &Value) -> Verdict {
    let err = v.get("error").and_then(Value::as_str).unwrap_or("");
    match status {
        200 => Verdict::Watching,
        403 if err == "not_moderator" => Verdict::NotMod,
        // no mod panel on this login, or older wording
        403 => Verdict::Stop,
        // the router's own 404 is a server without the route; a handler's is a room twitch has no name for
        404 if v.get("path").is_some() || err.is_empty() || err == "not found" => Verdict::Stop,
        404 | 400 => Verdict::NotMod,
        // the login is dead, or the twitch link or the modlog permission is not there (409)
        401 | 409 => Verdict::Stop,
        _ => Verdict::Later,
    }
}

struct Link {
    ask: Sender<(Client, String)>,
    answers: Receiver<(String, Verdict)>,
}

#[derive(Default)]
pub(crate) struct State {
    link: Option<Link>,
    /// room → when it is next due.
    due: HashMap<String, Instant>,
    /// an ask is out.
    busy: bool,
    /// nothing is asked before this.
    next: Option<Instant>,
    /// this run cannot use the feature.
    off: bool,
    /// the rooms twitch said this login does not moderate (the line menu leaves its mod rows out).
    not_mod: std::collections::HashSet<String>,
}

#[cfg(not(test))]
fn spawn() -> Option<Link> {
    let (ask, asks) = mpsc::channel::<(Client, String)>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("modwatch".into())
        .spawn(move || {
            for (c, room) in asks {
                let v = match c.call("POST", PATH, Some(json!({ "channel": room }))) {
                    Ok((st, body)) => verdict(st, &body),
                    Err(_) => Verdict::Later,
                };
                if tell.send((room, v)).is_err() {
                    return;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

#[cfg(test)]
fn spawn() -> Option<Link> {
    None
}

/// the twitch rooms the open tabs read, each once, in tab order: a plain login or nothing.
fn open_rooms(app: &App) -> Vec<String> {
    let mut rooms: Vec<String> = Vec::new();
    for c in app.channels.iter().filter(|c| c.kind == TabKind::Channel) {
        for (p, n) in c.subs() {
            let room = n.trim_start_matches('#').to_ascii_lowercase();
            let plain = (1..=25).contains(&room.len())
                && room.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if p == Platform::Twitch && plain && !rooms.contains(&room) && rooms.len() < MAX_ROOMS {
                rooms.push(room);
            }
        }
    }
    rooms
}

/// did twitch say this login does not moderate this room? a room not asked about yet, or asked with no answer, is
/// not known either way (false).
pub(crate) fn known_not_mod(app: &App, room: &str) -> bool {
    app.modwatch.not_mod.contains(&room.to_ascii_lowercase())
}

/// a test says twitch refused this room.
#[cfg(test)]
pub(crate) fn mark_not_mod(app: &mut App, room: &str) {
    app.modwatch.not_mod.insert(room.to_string());
}

/// once a tick.
pub(crate) fn pump(app: &mut App) {
    let c = crate::talk::client(app);
    step(app, c, Instant::now());
}

/// the tick at a given moment, for a given login (a test moves the clock forward, never an Instant back).
fn step(app: &mut App, c: Option<Client>, now: Instant) {
    let Some(c) = c else {
        // signed out, or the demo: nothing is kept, and a login made later starts fresh
        let link = app.modwatch.link.take();
        app.modwatch = State {
            link,
            ..State::default()
        };
        return;
    };
    if let Some(link) = &app.modwatch.link {
        while let Ok((room, v)) = link.answers.try_recv() {
            app.modwatch.busy = false;
            match v {
                Verdict::Watching => {
                    app.modwatch.not_mod.remove(&room);
                    app.modwatch.due.insert(room, now + RENEW)
                }
                Verdict::NotMod => {
                    app.modwatch.not_mod.insert(room.clone());
                    app.modwatch.due.insert(room, now + NOT_MOD)
                }
                Verdict::Later => app.modwatch.due.insert(room, now + RETRY),
                Verdict::Stop => {
                    app.modwatch.off = true;
                    app.modwatch.due.clear();
                    app.modwatch.not_mod.clear();
                    None
                }
            };
        }
    }
    if app.modwatch.off {
        return;
    }
    // a room closed is forgotten, so opening it again asks at once
    let open = open_rooms(app);
    app.modwatch.due.retain(|r, _| open.contains(r));
    app.modwatch.not_mod.retain(|r| open.contains(r));
    if app.modwatch.busy || app.modwatch.next.is_some_and(|t| now < t) {
        return;
    }
    let Some(room) = open
        .into_iter()
        .find(|r| app.modwatch.due.get(r).is_none_or(|t| now >= *t))
    else {
        return;
    };
    if app.modwatch.link.is_none() {
        app.modwatch.link = spawn();
    }
    if let Some(link) = &app.modwatch.link {
        if link.ask.send((c, room.clone())).is_ok() {
            app.modwatch.busy = true;
            app.modwatch.next = Some(now + GAP);
            // never picked again while this ask is out
            app.modwatch.due.insert(room, now + RETRY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use crate::special::tests::app;
    use serde_json::json;

    type Wired = (Receiver<(Client, String)>, Sender<(String, Verdict)>);

    fn wired(a: &mut App) -> Wired {
        let (ask, asked) = mpsc::channel();
        let (tell, answers) = mpsc::channel();
        a.modwatch.link = Some(Link { ask, answers });
        (asked, tell)
    }

    fn rooms_asked(asked: &Receiver<(Client, String)>) -> Vec<String> {
        std::iter::from_fn(|| asked.try_recv().ok())
            .map(|(_, r)| r)
            .collect()
    }

    #[test]
    fn the_answers_are_told_apart() {
        for (st, body, want) in [
            (200, json!({"ok": true}), Verdict::Watching),
            (403, json!({"error": "not_moderator"}), Verdict::NotMod),
            (403, json!({"error_code": "scope_missing"}), Verdict::Stop),
            (
                403,
                json!({"error_code": "consent_outdated"}),
                Verdict::Stop,
            ),
            (
                404,
                json!({"error": "not found", "path": "/api/cli/mod/log-watch"}),
                Verdict::Stop,
            ),
            (404, json!({}), Verdict::Stop),
            (
                404,
                json!({"error": "no twitch channel by that name"}),
                Verdict::NotMod,
            ),
            (400, json!({"error": "invalid body"}), Verdict::NotMod),
            (
                401,
                json!({"error_code": "cli_token_invalid"}),
                Verdict::Stop,
            ),
            (
                409,
                json!({"error": "relink_required", "scope_pack": "modlog"}),
                Verdict::Stop,
            ),
            (429, json!({}), Verdict::Later),
            (502, json!({"error": "subscribe_failed"}), Verdict::Later),
            (500, json!({}), Verdict::Later),
        ] {
            assert_eq!(verdict(st, &body), want, "{st} {body}");
        }
    }

    #[test]
    fn each_open_twitch_room_is_asked_once_a_second_apart_and_renewed_by_the_clock() {
        let mut a = app();
        let (asked, tell) = wired(&mut a);
        let f = Fake::new(vec![]);
        let c = client(&f);
        let t0 = Instant::now();
        let rooms = open_rooms(&a);
        assert!(!rooms.is_empty(), "the test app has a twitch tab");
        step(&mut a, Some(c.clone()), t0);
        assert_eq!(rooms_asked(&asked), vec![rooms[0].clone()]);
        // one at a time: nothing more while it is out
        step(&mut a, Some(c.clone()), t0 + GAP * 2);
        assert!(rooms_asked(&asked).is_empty());
        // answered: kept for the renewal, not asked again before it
        tell.send((rooms[0].clone(), Verdict::Watching)).unwrap();
        step(&mut a, Some(c.clone()), t0 + GAP * 2);
        assert!(!rooms_asked(&asked).contains(&rooms[0]));
        step(&mut a, Some(c.clone()), t0 + RENEW + GAP * 3);
        assert!(
            rooms_asked(&asked).contains(&rooms[0]),
            "renewed after 25 minutes"
        );
    }

    #[test]
    fn a_room_that_is_not_ours_waits_six_hours_and_a_stop_ends_it_for_the_run() {
        let mut a = app();
        let (asked, tell) = wired(&mut a);
        let c = client(&Fake::new(vec![]));
        let t0 = Instant::now();
        let room = open_rooms(&a)[0].clone();
        step(&mut a, Some(c.clone()), t0);
        assert_eq!(rooms_asked(&asked), vec![room.clone()]);
        tell.send((room.clone(), Verdict::NotMod)).unwrap();
        step(&mut a, Some(c.clone()), t0 + GAP * 2);
        step(&mut a, Some(c.clone()), t0 + RENEW + GAP * 4);
        assert!(
            !rooms_asked(&asked).contains(&room),
            "not a mod: not asked after 25 minutes"
        );
        step(&mut a, Some(c.clone()), t0 + NOT_MOD + GAP * 4);
        assert!(
            rooms_asked(&asked).contains(&room),
            "asked again after six hours"
        );
        tell.send((room, Verdict::Stop)).unwrap();
        step(&mut a, Some(c), t0 + NOT_MOD * 3);
        assert!(
            a.modwatch.off && rooms_asked(&asked).is_empty(),
            "off for the run: nothing more is asked"
        );
    }

    #[test]
    fn nothing_is_asked_signed_out_and_a_closed_room_is_forgotten() {
        let mut a = app();
        let (asked, _tell) = wired(&mut a);
        step(&mut a, None, Instant::now());
        assert!(rooms_asked(&asked).is_empty(), "no login, nothing asked");
        let c = client(&Fake::new(vec![]));
        let t0 = Instant::now();
        a.modwatch.due.insert("gone_room".into(), t0 + RENEW);
        step(&mut a, Some(c), t0);
        assert!(
            !a.modwatch.due.contains_key("gone_room"),
            "a room no tab reads is dropped"
        );
    }

    #[test]
    fn only_plain_twitch_logins_are_ever_sent() {
        let mut a = app();
        a.channels[0].name = "bad room!".into();
        assert!(!open_rooms(&a)
            .iter()
            .any(|r| r.contains(' ') || r.contains('!')));
        a.channels[0].name = "#Good_Room".into();
        assert!(open_rooms(&a).contains(&"good_room".to_string()));
    }
}
