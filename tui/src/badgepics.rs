//! badge pictures: the little role images next to a name, where a badge is
//! otherwise one letter.
//!
//! a channel's badge map is fetched ONCE when its tab is open (and again on a
//! long ttl), never per message: twitch's `set/version → image` map and kick's
//! subscriber tiers. the images themselves ride the emote pipeline (one row
//! tall, always square — see `emote::render::badge_key`).
//!
//! NO REFLOW. while pictures are on (a graphics tier and `badges=pictures`) a
//! badge that CAN have a picture owns a slot of the same width, picture or
//! letter. the letter fills it until the map and the image are both ready, and
//! stays in it if they never are, so the line never moves when a picture lands.
//! a badge that can never have one (youtube, kick's non-subscriber badges) is
//! one cell exactly as before.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::{Badge, BadgeKind, Channel, Message, Platform};
use ratatui::text::Span;
use serde_json::Value;

use crate::emote::fb::FbEmotes;
use crate::emote::render::{badge_key, EmoteStore};
use crate::http::{agent, BASE};
use crate::layout::{badge_span, EmoteMode, Look, Place, Rows};

/// a map is asked for again after this.
const TTL: Duration = Duration::from_secs(6 * 3600);
/// a map that failed is asked for again after this.
const RETRY: Duration = Duration::from_secs(300);
/// rooms kept. the oldest answer goes first.
const MAX_ROOMS: usize = 64;
/// images one map may name — a hostile reply can't balloon memory.
const MAX_ENTRIES: usize = 3000;
/// badges drawn per name.
pub(crate) const MAX_BADGES: usize = 3;
/// the only hosts a badge picture is fetched from: twitch's own, and ours.
const TWITCH_CDN: &str = "https://static-cdn.jtvnw.net/";

/// one room's badge pictures, by what picks them.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Map {
    /// twitch: `set/version` → url.
    named: HashMap<String, String>,
    /// kick: (months, url) for the subscriber tiers.
    tiers: Vec<(u32, String)>,
}

impl Map {
    /// twitch's `{"badges": {"set/ver": url}}` (the 2x, 36px size). urls off twitch's cdn are dropped.
    pub(crate) fn twitch(v: &Value) -> Map {
        let named = v
            .get("badges")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(k, _)| k.len() <= 129)
            .filter_map(|(k, u)| Some((k.to_ascii_lowercase(), u.as_str()?.to_string())))
            .filter(|(_, u)| u.starts_with(TWITCH_CDN))
            .take(MAX_ENTRIES)
            .collect();
        Map {
            named,
            tiers: Vec::new(),
        }
    }

    /// kick's `{"subscriber": [{months, url}]}`; a url is a path on our own mirror.
    pub(crate) fn kick(v: &Value) -> Map {
        let tiers = v
            .get("subscriber")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let months = u32::try_from(t.get("months")?.as_u64()?).ok()?;
                let path = t.get("url")?.as_str()?;
                (months >= 1 && path.starts_with("/b/kick/") && path.len() <= 80)
                    .then(|| (months, format!("{BASE}{path}")))
            })
            .take(64)
            .collect();
        Map {
            named: HashMap::new(),
            tiers,
        }
    }

    /// the picture for this badge: twitch by set + version; kick's subscriber by
    /// the highest tier at or below its months (none sent → none, never a guess).
    fn url(&self, platform: Platform, b: &Badge) -> Option<&str> {
        match platform {
            Platform::Twitch if !b.set.is_empty() => self
                .named
                .get(&format!("{}/{}", b.set, b.wire_ver))
                .map(String::as_str),
            Platform::Kick if b.kind == BadgeKind::Subscriber && b.count >= 1 => self
                .tiers
                .iter()
                .filter(|(m, _)| *m <= u32::from(b.count))
                .max_by_key(|(m, _)| *m)
                .map(|(_, u)| u.as_str()),
            _ => None,
        }
    }
}

/// a badge's picture, as far as its room's map knows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pic<'a> {
    /// its address
    At(&'a str),
    /// the map has not landed (or its fetch failed): a picture may still come, so the letter holds
    /// the slot and nothing moves when it does
    Coming,
    /// the map is here and has none for it: the letter alone, for good
    Never,
}

/// can this badge ever have a picture? what decides whether it owns a wide slot.
fn can_pic(platform: Platform, b: &Badge) -> bool {
    match platform {
        Platform::Twitch => !b.set.is_empty(), // every set, until the room's map says otherwise
        Platform::Kick => b.kind == BadgeKind::Subscriber,
        Platform::Youtube => false,
    }
}

struct Room {
    at: Instant,
    map: Option<Map>,
    busy: bool,
}

type Answer = (Platform, String, Option<Map>);

pub(crate) struct BadgePics {
    /// `badges=pictures` (the default); `letters` asks for nothing, ever.
    on: bool,
    rooms: HashMap<(Platform, String), Room>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl BadgePics {
    pub(crate) fn new(on: bool) -> BadgePics {
        let (tx, rx) = channel();
        BadgePics {
            on,
            rooms: HashMap::new(),
            tx,
            rx,
        }
    }

    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// the settings screen's switch: letters ask for nothing from now on, pictures ask again as rooms need them.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// does this room need its map asked for now? marks it in flight when so. no
    /// for letters, for youtube, for a map still fresh, one already coming, one
    /// that failed a moment ago.
    pub(crate) fn want(&mut self, platform: Platform, name: &str) -> bool {
        self.want_at(platform, name, Instant::now())
    }

    /// [`Self::want`] at a given moment. a test asks "six hours from now": moving a
    /// clock back that far is not possible on a machine that booted a minute ago
    /// (windows counts from boot and panics below zero).
    fn want_at(&mut self, platform: Platform, name: &str, now: Instant) -> bool {
        if !self.on || platform == Platform::Youtube || !valid_room(name) {
            return false;
        }
        let key = (platform, name.to_ascii_lowercase());
        if let Some(r) = self.rooms.get(&key) {
            let wait = if r.map.is_some() { TTL } else { RETRY };
            if r.busy || now.saturating_duration_since(r.at) < wait {
                return false;
            }
        }
        if !self.rooms.contains_key(&key) && self.rooms.len() >= MAX_ROOMS {
            let oldest = self
                .rooms
                .iter()
                .filter(|(_, r)| !r.busy)
                .min_by_key(|(_, r)| r.at)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => self.rooms.remove(&k),
                None => return false,
            };
        }
        let room = self.rooms.entry(key).or_insert(Room {
            at: now,
            map: None,
            busy: false,
        });
        room.busy = true;
        true
    }

    /// once per tick: ask for the map of every open room that wants one. only on a
    /// graphics tier — a text-only terminal has nothing to show them with.
    pub(crate) fn sweep(&mut self, tier: bool, channels: &[Channel]) {
        if !tier {
            return;
        }
        for (platform, name) in channels.iter().flat_map(Channel::subs) {
            if self.want(platform, name) {
                let (tx, name) = (self.tx.clone(), name.to_string());
                std::thread::spawn(move || {
                    let map = fetch(platform, &name);
                    let _ = tx.send((platform, name, map));
                });
            }
        }
    }

    /// merge finished fetches. a failure keeps the last good map.
    pub(crate) fn pump(&mut self) {
        while let Ok((platform, name, map)) = self.rx.try_recv() {
            if let Some(r) = self.rooms.get_mut(&(platform, name.to_ascii_lowercase())) {
                r.busy = false;
                r.at = Instant::now();
                if map.is_some() {
                    r.map = map;
                }
            }
        }
    }

    /// a room never asked yet is asked on the next tick: its picture is coming. one that is never
    /// asked (a name no url may carry) has none.
    fn pic(&self, platform: Platform, room: &str, b: &Badge) -> Pic<'_> {
        if !valid_room(room) {
            return Pic::Never;
        }
        let map = self
            .rooms
            .get(&(platform, room.to_ascii_lowercase()))
            .map(|r| r.map.as_ref());
        match map {
            Some(Some(m)) => m.url(platform, b).map_or(Pic::Never, Pic::At),
            _ => Pic::Coming,
        }
    }

    /// ask the image loader for the pictures this line's badges wear.
    pub(crate) fn request(
        &self,
        store: &mut Option<EmoteStore>,
        fb: &Option<FbEmotes>,
        ch: &Channel,
        m: &Message,
        striped: bool,
    ) {
        if !self.on {
            return;
        }
        let Some(room) = room_of(ch, m.platform) else {
            return;
        };
        for b in m.badges.iter().take(MAX_BADGES) {
            let Pic::At(url) = self.pic(m.platform, room, b) else {
                continue;
            };
            let on = striped && store.is_none() && fb.is_some();
            let key = crate::zebra::picture_key(badge_key(url), on);
            if let Some(s) = store {
                s.request(&key);
            } else if let Some(f) = fb {
                f.request(&key);
            }
        }
    }
}

/// the room of this tab a line from `platform` came from.
fn room_of(ch: &Channel, platform: Platform) -> Option<&str> {
    ch.subs().find(|(p, _)| *p == platform).map(|(_, n)| n)
}

/// what a layout needs to draw a tab's badges: the pictures, and which tab.
#[derive(Clone, Copy)]
pub(crate) struct BadgeView<'a> {
    pub(crate) pics: &'a BadgePics,
    pub(crate) ch: &'a Channel,
}

impl<'a> BadgeView<'a> {
    fn pic(self, platform: Platform, b: &Badge) -> Pic<'a> {
        room_of(self.ch, platform).map_or(Pic::Never, |room| self.pics.pic(platform, room, b))
    }
}

/// a room name that may go into a url: `[a-z0-9_-]{1,64}` once lowercased.
fn valid_room(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn fetch(platform: Platform, channel: &str) -> Option<Map> {
    if !valid_room(channel) {
        return None;
    }
    let path = match platform {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => return None,
    };
    let url = format!("{BASE}/api/badges/{path}/{}", channel.to_ascii_lowercase());
    let v: Value = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some(match platform {
        Platform::Twitch => Map::twitch(&v),
        _ => Map::kick(&v),
    })
}

/// a name's badges, in the row: a letter as before, or (pictures on, a graphics
/// tier) a slot of one fixed width holding the picture once it is ready, else the
/// letter. a badge whose room has no picture for it is its letter alone. at most [`MAX_BADGES`].
pub(crate) fn lay(b: &mut Rows, m: &Message, look: &Look, mode: EmoteMode) {
    let slot = look.badges.and(mode.badge_cells());
    for &bd in m.badges.iter().take(MAX_BADGES) {
        let Some(w) = slot.filter(|_| can_pic(m.platform, &bd)) else {
            b.prefix(badge_span(bd), 1);
            continue;
        };
        let pic = look.badges.map_or(Pic::Never, |v| v.pic(m.platform, &bd));
        let key = match pic {
            Pic::At(u) => Some(crate::zebra::picture_key(badge_key(u), b.zebra)),
            Pic::Coming => None,
            Pic::Never => {
                b.prefix(badge_span(bd), 1);
                continue;
            }
        };
        match key.filter(|k| mode.cells(k) == Some(w)) {
            Some(key) => {
                b.places.push(Place { col: b.col, w, key });
                b.prefix(Span::raw(" ".repeat(w as usize)), w);
            }
            None => {
                b.prefix(badge_span(bd), 1);
                if w > 1 {
                    b.prefix(Span::raw(" ".repeat(w as usize - 1)), w - 1);
                }
            }
        }
    }
}

#[cfg(test)]
impl BadgePics {
    /// a room whose map has already landed.
    pub(crate) fn seed(&mut self, platform: Platform, room: &str, map: Map) {
        self.rooms.insert(
            (platform, room.to_ascii_lowercase()),
            Room {
                at: Instant::now(),
                map: Some(map),
                busy: false,
            },
        );
    }
}

#[cfg(test)]
mod tests;
