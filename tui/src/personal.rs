//! 7tv personal emotes, the app side: the per-chatter sets 7tv subscribers
//! carry into any channel, drawn on THAT chatter's own twitch lines and
//! nowhere else. the store and its memory bounds are `heatsync_core::personal`
//! (500 chatters, 2500 emotes, memory only); the wire is [`crate::stv`]. a
//! personal emote rides on the line as a pick, so it draws over the room's
//! emote of the same name (the emote law) and only a pick the line shipped
//! itself outranks it. it is drawn like any 7tv channel emote: an image where
//! the terminal can show one, the word where it can't. `E` turns it off, and
//! off holds nothing and asks 7tv about no chatter. the same socket also hears
//! the open rooms' own 7tv sets change live (see [`crate::emotesync::stv_edit`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::emote::EmoteSet;
use heatsync_core::personal::{Ev, Personal};
use heatsync_core::{Channel, Platform};

use crate::app::{App, Feed};
use crate::stv::{self, Job, Link, Note, Want};
use heatsync_core::stvlive::Delta;

/// a login that found no id is asked again after this; one asked and never
/// answered after the shorter wait.
const MISSING: Duration = Duration::from_secs(300);
const LOST: Duration = Duration::from_secs(60);

enum Room {
    Asked(Instant),
    Known(u64),
    Missing(Instant),
}

/// the open twitch rooms and the twitch id of each, found once.
#[derive(Default)]
struct Rooms {
    by: HashMap<String, Room>,
}

impl Rooms {
    /// the logins to look up now; a closed room is forgotten.
    fn wanted(&mut self, logins: &[String], now: Instant) -> Vec<String> {
        self.by.retain(|k, _| logins.contains(k));
        let mut out = Vec::new();
        for l in logins {
            let due = match self.by.get(l) {
                None => true,
                Some(Room::Known(_)) => false,
                Some(Room::Asked(t)) => now.duration_since(*t) > LOST,
                Some(Room::Missing(t)) => now.duration_since(*t) > MISSING,
            };
            if due {
                self.by.insert(l.clone(), Room::Asked(now));
                out.push(l.clone());
            }
        }
        out
    }

    fn learn(&mut self, login: String, id: Option<u64>, now: Instant) {
        // a room closed while we asked is not remembered
        if let Some(r) = self.by.get_mut(&login) {
            *r = id.map_or(Room::Missing(now), Room::Known);
        }
    }

    fn ids(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .by
            .values()
            .filter_map(|r| match r {
                Room::Known(id) => Some(*id),
                _ => None,
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// the twitch logins open in any tab: lowercase, once, at most what we listen to.
fn open_logins(channels: &[Channel]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ch in channels {
        for (p, n) in ch.subs() {
            let n = n.to_ascii_lowercase();
            if p == Platform::Twitch && out.len() < stv::MAX_ROOMS && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// a line's sender as the store keys them: a twitch numeric id.
fn owner(platform: Platform, uid: Option<&str>) -> Option<u64> {
    if platform != Platform::Twitch {
        return None;
    }
    uid.filter(|u| u.len() <= 20 && u.bytes().all(|b| b.is_ascii_digit()))?
        .parse()
        .ok()
}

pub(crate) struct Hub {
    store: Personal,
    link: Option<Link>,
    rooms: Rooms,
    sent: Want,
}

impl Default for Hub {
    fn default() -> Hub {
        Hub::new(true)
    }
}

impl Hub {
    pub(crate) fn new(on: bool) -> Hub {
        Hub {
            store: Personal::new(on),
            link: None,
            rooms: Rooms::default(),
            sent: Want::default(),
        }
    }

    pub(crate) fn on(&self) -> bool {
        self.store.is_on()
    }

    /// the switch. off drops what was held and ends both threads.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.store.set_on(on);
        if !on {
            // the rooms' own sets are still heard: the next step sends the socket what is left
            self.rooms = Rooms::default();
        }
    }

    /// a fresh line's refs plus the personal emotes its sender owns, if any.
    pub(crate) fn attach(
        &mut self,
        platform: Platform,
        uid: Option<&str>,
        text: &str,
        refs: Option<Arc<EmoteSet>>,
    ) -> Option<Arc<EmoteSet>> {
        let Some(user) = owner(platform, uid) else {
            return refs;
        };
        let extra = self.store.line_refs(user, text, true);
        if extra.is_empty() {
            return refs;
        }
        let base = refs.as_deref().unwrap_or(EmoteSet::none());
        Some(Arc::new(base.with_refs(extra)))
    }

    /// one event from the wire. the owners whose lines may now draw differently.
    fn apply(&mut self, ev: Ev) -> HashSet<u64> {
        self.store.apply(ev).into_iter().collect()
    }

    /// once per tick: take what the wire said, tell it which rooms and room sets to listen to and which
    /// personal sets to read. the owners to repaint, and the rooms' set edits heard.
    fn step(
        &mut self,
        logins: &[String],
        sets: Vec<String>,
        now: Instant,
    ) -> (HashSet<u64>, Vec<(String, Delta)>) {
        let mut touched = HashSet::new();
        let mut edits = Vec::new();
        let on = self.on();
        let logins = if on { logins } else { &[] };
        if self.link.is_none() {
            if logins.is_empty() && sets.is_empty() {
                return (touched, edits);
            }
            self.link = Some(stv::spawn());
        }
        let Some(link) = &self.link else {
            return (touched, edits);
        };
        let mut got: Vec<Note> = Vec::new();
        while let Ok(n) = link.notes.try_recv() {
            got.push(n);
        }
        for n in got {
            match n {
                Note::Ev(ev) if on => touched.extend(self.apply(ev)),
                Note::Room(login, id) if on => self.rooms.learn(login, id, now),
                Note::Edit(set, d) => edits.push((set, d)),
                Note::Ev(_) | Note::Room(..) => {}
            }
        }
        let Some(link) = &self.link else {
            return (touched, edits);
        };
        for login in self.rooms.wanted(logins, now) {
            link.job(Job::Room(login));
        }
        let want = Want {
            rooms: self.rooms.ids(),
            sets,
        };
        if want != self.sent {
            link.want(want.clone());
            self.sent = want;
        }
        if on {
            for set in self.store.take_wanted() {
                link.job(Job::Set(set));
            }
        }
        (touched, edits)
    }

    /// lines already on screen from `owners`: add what they own now.
    fn rescan(&mut self, channels: &mut [Channel], owners: &HashSet<u64>) -> bool {
        let mut any = false;
        for ch in channels {
            for m in ch.messages.iter_mut() {
                let Some(user) = owner(m.platform, m.uid.as_deref()).filter(|u| owners.contains(u))
                else {
                    continue;
                };
                let extra: Vec<_> = self
                    .store
                    .line_refs(user, &m.text, false)
                    .into_iter()
                    .filter(|e| m.refs().get(&e.name).is_none_or(|have| have.url != e.url))
                    .collect();
                if extra.is_empty() {
                    continue;
                }
                m.emotes = Some(Arc::new(m.refs().with_refs(extra)));
                any = true;
            }
        }
        any
    }
}

/// once per tick, next to the emote sets. a mock feed never calls out.
pub(crate) fn pump(app: &mut App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let logins = open_logins(&app.channels);
    let sets = app.refresh.stv_sets();
    let (touched, edits) = app.personal.step(&logins, sets, Instant::now());
    // the focused tab's tick sweep fetches the pictures of what changed
    if !touched.is_empty() {
        app.personal.rescan(&mut app.channels, &touched);
    }
    for (set, d) in edits {
        crate::emotesync::stv_edit(app, &set, &d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::{msg_ref, Emote, RefKind};

    fn pick(name: &str) -> Emote {
        let url = format!("https://cdn.7tv.app/emote/id{name}/1x.webp");
        let mut e = msg_ref(name, &url, "7tv", false).unwrap();
        e.kind = RefKind::Pick;
        e
    }

    fn owned(hub: &mut Hub, user: u64, names: &[&str]) {
        let set = format!("SET{user}");
        hub.apply(Ev::Grant {
            users: vec![user],
            set: set.as_str().into(),
        });
        hub.apply(Ev::Set(
            set.as_str().into(),
            names.iter().map(|n| pick(n)).collect(),
        ));
    }

    fn line(uid: &str, text: &str) -> heatsync_core::Message {
        heatsync_core::Message {
            platform: Platform::Twitch,
            user: "someone".into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            reply_to: None,
            id: None,
            gone: None,
            note: None,
            uid: Some(uid.into()),
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
        }
    }

    fn has(refs: &Option<Arc<EmoteSet>>, name: &str) -> bool {
        refs.as_deref().is_some_and(|r| r.get(name).is_some())
    }

    #[test]
    fn a_personal_emote_is_on_its_owners_twitch_lines_only() {
        let mut hub = Hub::new(true);
        owned(&mut hub, 5, &["Kek"]);
        let t = Platform::Twitch;
        assert!(has(&hub.attach(t, Some("5"), "hi Kek", None), "Kek"));
        assert!(
            !has(&hub.attach(t, Some("6"), "hi Kek", None), "Kek"),
            "another sender"
        );
        assert!(
            !has(&hub.attach(t, None, "hi Kek", None), "Kek"),
            "no sender id"
        );
        assert!(!has(
            &hub.attach(Platform::Kick, Some("5"), "hi Kek", None),
            "Kek"
        ));
        assert!(!has(
            &hub.attach(Platform::Youtube, Some("5"), "hi Kek", None),
            "Kek"
        ));
        assert!(
            !has(&hub.attach(t, Some("5x"), "hi Kek", None), "Kek"),
            "not a number"
        );
        assert!(
            !has(&hub.attach(t, Some("5"), "hi there", None), "Kek"),
            "the word is not there"
        );
    }

    #[test]
    fn the_lines_own_pick_keeps_its_word_and_the_rest_ride_along() {
        let mut hub = Hub::new(true);
        owned(&mut hub, 5, &["Kek", "Pog"]);
        let mut shipped = pick("Kek");
        shipped.url = "https://shipped/Kek.webp".into();
        let line = Some(Arc::new(heatsync_core::emote::ref_set(&[shipped])));
        let got = hub.attach(Platform::Twitch, Some("5"), "Kek Pog", line);
        assert_eq!(
            got.as_deref().unwrap().get("Kek").unwrap().url,
            "https://shipped/Kek.webp"
        );
        assert!(has(&got, "Pog"));
    }

    #[test]
    fn off_shows_nothing_and_holds_nothing() {
        let mut hub = Hub::new(true);
        owned(&mut hub, 5, &["Kek"]);
        hub.set_on(false);
        assert!(!has(
            &hub.attach(Platform::Twitch, Some("5"), "Kek", None),
            "Kek"
        ));
        assert!(
            hub.step(&["x_7".into()], Vec::new(), Instant::now())
                .0
                .is_empty(),
            "off never starts a thread"
        );
        assert!(hub.link.is_none());
        // a hub that starts off is the same
        let mut hub = Hub::new(false);
        owned(&mut hub, 5, &["Kek"]);
        assert!(!has(
            &hub.attach(Platform::Twitch, Some("5"), "Kek", None),
            "Kek"
        ));
        // on again starts empty
        hub.set_on(true);
        assert!(!has(
            &hub.attach(Platform::Twitch, Some("5"), "Kek", None),
            "Kek"
        ));
    }

    #[test]
    fn a_line_already_on_screen_gains_the_emote_when_the_set_lands() {
        let mut app = crate::special::tests::app();
        let mut hub = Hub::new(true);
        app.channels[0].messages.push_back(line("5", "Kek"));
        // the grant is heard first, the set comes after: nothing yet
        hub.apply(Ev::Grant {
            users: vec![5],
            set: "S5".into(),
        });
        let none: HashSet<u64> = HashSet::new();
        assert!(!hub.rescan(&mut app.channels, &none));
        let touched = hub.apply(Ev::Set("S5".into(), vec![pick("Kek")]));
        assert_eq!(touched, HashSet::from([5]));
        assert!(hub.rescan(&mut app.channels, &touched));
        let last = app.channels[0].messages.back().unwrap();
        assert!(last.refs().get("Kek").is_some());
        // asking again changes nothing
        assert!(!hub.rescan(&mut app.channels, &touched));
        // a line from someone else is left alone
        app.channels[0].messages.push_back(line("6", "Kek"));
        assert!(!hub.rescan(&mut app.channels, &touched));
        assert!(app.channels[0]
            .messages
            .back()
            .unwrap()
            .refs()
            .get("Kek")
            .is_none());
    }

    #[test]
    fn rooms_are_looked_up_once_and_forgotten_when_closed() {
        let mut r = Rooms::default();
        let t0 = Instant::now();
        let a = vec!["x_7".to_string(), "p_strm_1".to_string()];
        assert_eq!(r.wanted(&a, t0), a);
        assert!(r.wanted(&a, t0).is_empty(), "asked once");
        r.learn("x_7".into(), Some(10000001), t0);
        r.learn("p_strm_1".into(), None, t0);
        assert_eq!(r.ids(), [10000001]);
        assert!(
            r.wanted(&a, t0 + Duration::from_secs(100)).is_empty(),
            "a miss waits"
        );
        assert_eq!(
            r.wanted(&a, t0 + MISSING + Duration::from_secs(1)),
            ["p_strm_1"]
        );
        // an answer nobody is waiting for is dropped, and a closed room is forgotten
        r.learn("closed".into(), Some(9), t0);
        assert_eq!(r.ids(), [10000001]);
        r.wanted(&["x_7".to_string()], t0);
        assert_eq!(r.ids(), [10000001]);
        r.wanted(&[], t0);
        assert!(r.ids().is_empty());
        // an ask that never came back is asked again
        let mut r = Rooms::default();
        r.wanted(&["a".to_string()], t0);
        assert_eq!(
            r.wanted(&["a".to_string()], t0 + LOST + Duration::from_secs(1)),
            ["a"]
        );
    }

    #[test]
    fn only_open_twitch_rooms_are_listened_in_once_each() {
        let mut a = Channel::new("X_7", Platform::Twitch, 50);
        a.extra.push((Platform::Kick, "x_7".into()));
        let b = Channel::new("x_7", Platform::Twitch, 50);
        let c = Channel::new("VIDEOID", Platform::Youtube, 50);
        let d = Channel::new("p_strm_1", Platform::Twitch, 50);
        assert_eq!(open_logins(&[a, b, c, d]), ["x_7", "p_strm_1"]);
        let many: Vec<Channel> = (0..100)
            .map(|i| Channel::new(&format!("c{i}"), Platform::Twitch, 50))
            .collect();
        assert_eq!(open_logins(&many).len(), stv::MAX_ROOMS);
    }
}
