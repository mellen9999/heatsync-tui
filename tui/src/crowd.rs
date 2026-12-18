//! community mutes (the site's, off by default): with `community_mutes` on, each twitch and kick channel in
//! a tab asks heatsync.org which names at least `community_mute_threshold` people muted there, again every
//! ten minutes, and those names' lines are hidden in that tab. only the channel's name leaves the machine,
//! never a login of yours, and never in the demo. turning it off drops every list at once. the lists live
//! in memory only, apart from your own mutes and hides.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::Platform;
use serde_json::Value;

use crate::app::{App, Feed};

/// how often a channel's list is asked again (the site's refresh).
const EVERY: Duration = Duration::from_secs(10 * 60);
/// the most names one channel's list holds (the server's own cap).
const MAX_NAMES: usize = 500;
/// the most channels kept.
const MAX_ROOMS: usize = 64;

type Answer = (String, Option<HashSet<String>>);

struct Link {
    ask: Sender<(String, u32)>,
    answers: Receiver<Answer>,
}

pub(crate) struct State {
    pub(crate) on: bool,
    pub(crate) threshold: u32,
    link: Option<Link>,
    /// channel → its list, and when it was asked.
    rooms: HashMap<String, (HashSet<String>, Instant)>,
    asked: HashMap<String, Instant>,
}

impl Default for State {
    fn default() -> Self {
        State {
            on: false,
            threshold: crate::config::DEFAULT_CROWD,
            link: None,
            rooms: HashMap::new(),
            asked: HashMap::new(),
        }
    }
}

/// one channel's list off the wire: `platform:login`, or the bare login when no platform is named.
pub(crate) fn read(v: &Value) -> Option<HashSet<String>> {
    let rows = v.get("mutes")?.as_array()?;
    Some(
        rows.iter()
            .filter_map(|r| {
                let name = r.get("username")?.as_str()?.trim().to_lowercase();
                let ok = (1..=40).contains(&name.len())
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                if !ok {
                    return None;
                }
                Some(match r.get("platform").and_then(Value::as_str) {
                    Some(p @ ("twitch" | "kick" | "youtube")) => format!("{p}:{name}"),
                    _ => name,
                })
            })
            .take(MAX_NAMES)
            .collect(),
    )
}

/// the channels a tab's lists come from: its twitch and kick legs, by the name the site keys them by.
fn rooms_of(ch: &heatsync_core::Channel) -> Vec<String> {
    ch.subs()
        .filter(|(p, n)| {
            matches!(p, Platform::Twitch | Platform::Kick)
                && (1..=64).contains(&n.len())
                && n.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .map(|(_, n)| n.to_lowercase())
        .collect()
}

#[cfg(not(test))]
fn spawn() -> Option<Link> {
    let base = crate::hsauth::base_url().ok()?;
    let (ask, asks) = mpsc::channel::<(String, u32)>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("crowd".into())
        .spawn(move || {
            for (room, n) in asks {
                let url =
                    format!("{base}/api/community-mutes/{room}?threshold={n}&limit={MAX_NAMES}");
                let got = crate::http::agent()
                    .get(&url)
                    .call()
                    .ok()
                    .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
                    .and_then(|v| read(&v));
                if tell.send((room, got)).is_err() {
                    return;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

/// tests never call out: the asks go nowhere and nothing answers.
#[cfg(test)]
fn spawn() -> Option<Link> {
    let (ask, _asks) = mpsc::channel();
    let (_tell, answers) = mpsc::channel();
    Some(Link { ask, answers })
}

/// the switch moved: off drops every list now.
pub(crate) fn set(app: &mut App, on: bool) {
    app.crowd.on = on;
    if !on {
        app.crowd.rooms.clear();
        app.crowd.asked.clear();
        if apply(app) {
            crate::filters::refilter(app);
        }
    }
}

/// the threshold moved: every list is asked again.
pub(crate) fn set_threshold(app: &mut App, n: u32) {
    if app.crowd.threshold != n {
        app.crowd.threshold = n;
        app.crowd.asked.clear();
    }
}

/// once a tick: take the answers, ask what is due.
pub(crate) fn pump(app: &mut App) {
    if !app.crowd.on || !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let mut got = false;
    if let Some(link) = &app.crowd.link {
        while let Ok((room, list)) = link.answers.try_recv() {
            // a failed ask keeps what the channel had
            if let Some(list) = list {
                app.crowd.rooms.insert(room, (list, Instant::now()));
                got = true;
            }
        }
    }
    let now = Instant::now();
    let due: Vec<String> = app
        .channels
        .iter()
        .flat_map(rooms_of)
        .filter(|r| app.crowd.asked.get(r).is_none_or(|t| now >= *t + EVERY))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if !due.is_empty() {
        if app.crowd.link.is_none() {
            app.crowd.link = spawn();
        }
        let n = app.crowd.threshold;
        if let Some(link) = &app.crowd.link {
            for r in due {
                if link.ask.send((r.clone(), n)).is_ok() {
                    app.crowd.asked.insert(r, now);
                }
            }
        }
    }
    if app.crowd.rooms.len() > MAX_ROOMS {
        let open: HashSet<String> = app.channels.iter().flat_map(rooms_of).collect();
        app.crowd.rooms.retain(|r, _| open.contains(r));
    }
    if got && apply(app) {
        crate::filters::refilter(app);
    }
}

/// each tab's list is the union of its channels'. true = one changed.
fn apply(app: &mut App) -> bool {
    let mut changed = false;
    for ch in app.channels.iter_mut() {
        let want: HashSet<String> = rooms_of(ch)
            .iter()
            .filter_map(|r| app.crowd.rooms.get(r))
            .flat_map(|(l, _)| l.iter().cloned())
            .collect();
        if ch.crowd != want {
            ch.crowd = want;
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;
    use serde_json::json;

    #[test]
    fn a_list_keeps_clean_names_with_their_platform_or_none() {
        let v = json!({"mutes": [
            {"username": "Bob", "platform": "kick"},
            {"username": "amy", "platform": null},
            {"username": "no spaces"},
            {"username": "x".repeat(41)},
            {"platform": "twitch"},
        ]});
        let got = read(&v).unwrap();
        let want: HashSet<String> = ["kick:bob", "amy"].iter().map(|s| s.to_string()).collect();
        assert_eq!(got, want);
        assert!(read(&json!({"error": "x"})).is_none());
    }

    #[test]
    fn an_answer_hides_in_the_tabs_of_that_channel_and_off_drops_it() {
        let mut a = app();
        let room = rooms_of(&a.channels[0])
            .first()
            .cloned()
            .expect("a twitch tab");
        a.crowd.on = true;
        a.crowd.rooms.insert(
            room,
            (["amy".to_string()].into_iter().collect(), Instant::now()),
        );
        assert!(apply(&mut a));
        assert!(a.channels[0].crowd.contains("amy"));
        assert!(!apply(&mut a), "the same list again changes nothing");
        set(&mut a, false);
        assert!(a.channels.iter().all(|c| c.crowd.is_empty()));
    }

    #[test]
    fn nothing_is_asked_in_the_demo_or_while_off() {
        let mut a = app();
        pump(&mut a);
        assert!(a.crowd.asked.is_empty());
        a.crowd.on = true;
        pump(&mut a);
        assert!(a.crowd.asked.is_empty(), "the demo never asks");
    }
}
