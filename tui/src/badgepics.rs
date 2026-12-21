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
//! a badge that can never have one (youtube) is one cell exactly as before.
//!
//! kick's role badges (broadcaster, moderator, vip, og, founder, staff, sub gifter, and a subscriber whose
//! channel has no tier art) are the generic pictures heatsync.org serves at `/badges/kick/<name>.png`. each is
//! asked for ONCE per run; a name that does not answer with a png stays its letter for the session.

mod extra;

pub(crate) use extra::stv_art;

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
/// kick's role badges that have a generic picture: the badge kind and the file's name.
const KICK_ROLES: [(BadgeKind, &str); 8] = [
    (BadgeKind::Broadcaster, "broadcaster"),
    (BadgeKind::Moderator, "moderator"),
    (BadgeKind::Vip, "vip"),
    (BadgeKind::Og, "og"),
    (BadgeKind::Founder, "founder"),
    (BadgeKind::Staff, "staff"),
    (BadgeKind::Gifter, "sub_gifter"),
    (BadgeKind::Subscriber, "subscriber"),
];
/// a png starts with these bytes: a page that answers 200 for a file it does not have is not one.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// the generic picture's file name for a kick badge, None for a kind kick has no art for.
fn kick_role(kind: BadgeKind) -> Option<&'static str> {
    KICK_ROLES.iter().find(|(k, _)| *k == kind).map(|(_, n)| *n)
}

/// where a kick role's generic picture lives.
fn role_url(base: &str, name: &str) -> String {
    format!("{base}/badges/kick/{name}.png")
}

/// does heatsync serve this picture (a png, any 2xx)? asked once per name per run.
fn probe(base: &str, name: &str) -> bool {
    crate::http::image_bytes(&role_url(base, name)).is_some_and(|b| b.starts_with(PNG))
}

/// what is known of one generic picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Known {
    Unasked,
    Asking,
    Yes,
    No,
}

struct Role {
    name: &'static str,
    url: String,
    known: Known,
}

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
        Platform::Kick => kick_role(b.kind).is_some(),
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
    /// kick's generic role pictures, one per [`KICK_ROLES`] entry.
    roles: Vec<Role>,
    role_tx: Sender<(usize, bool)>,
    role_rx: Receiver<(usize, bool)>,
    /// what a chatter wears beside the room's badges: the sub flair, chatterino's, the 7tv badge.
    pub(crate) extra: extra::Extras,
}

impl BadgePics {
    pub(crate) fn new(on: bool) -> BadgePics {
        let (tx, rx) = channel();
        let (role_tx, role_rx) = channel();
        BadgePics {
            on,
            rooms: HashMap::new(),
            tx,
            rx,
            roles: KICK_ROLES
                .iter()
                .map(|(_, name)| Role {
                    name,
                    url: role_url(BASE, name),
                    known: Known::Unasked,
                })
                .collect(),
            role_tx,
            role_rx,
            extra: extra::Extras::new(),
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
        self.extra.sweep(tier, self.on);
        if channels
            .iter()
            .flat_map(Channel::subs)
            .any(|(p, _)| p == Platform::Kick)
        {
            for (i, name) in self.want_roles() {
                let tx = self.role_tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send((i, probe(BASE, name)));
                });
            }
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

    /// the generic kick pictures not asked for yet, marked as asked: each name once per run, letters
    /// (`badges=letters`) never.
    fn want_roles(&mut self) -> Vec<(usize, &'static str)> {
        if !self.on {
            return Vec::new();
        }
        let mut ask = Vec::new();
        for (i, r) in self.roles.iter_mut().enumerate() {
            if r.known == Known::Unasked {
                r.known = Known::Asking;
                ask.push((i, r.name));
            }
        }
        ask
    }

    /// merge finished fetches. a failure keeps the last good map.
    pub(crate) fn pump(&mut self) {
        self.extra.pump(self.on);
        while let Ok((i, yes)) = self.role_rx.try_recv() {
            if let Some(r) = self.roles.get_mut(i) {
                r.known = if yes { Known::Yes } else { Known::No };
            }
        }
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
        let Some(name) = kick_role(b.kind).filter(|_| platform == Platform::Kick) else {
            return self.own(platform, room, b);
        };
        // a subscriber wears its channel's own tier art when the channel has it
        if b.kind == BadgeKind::Subscriber {
            match self.own(platform, room, b) {
                Pic::Never => {}
                tier => return tier,
            }
        }
        match self.roles.iter().find(|r| r.name == name) {
            Some(Role {
                known: Known::Yes,
                url,
                ..
            }) => Pic::At(url),
            Some(Role {
                known: Known::No, ..
            })
            | None => Pic::Never,
            Some(_) => Pic::Coming,
        }
    }

    /// the picture the room's own map holds for this badge.
    fn own(&self, platform: Platform, room: &str, b: &Badge) -> Pic<'_> {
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

    /// a line is on screen: its chatter's sub flair is asked for (letters ask for nothing).
    pub(crate) fn want_extras(&mut self, m: &Message) {
        if self.on {
            self.extra.want(m);
        }
    }

    /// ask the image loader for the pictures this line's badges wear. `stv` is the 7tv badge the paint
    /// lookup holds for the chatter (none when 7tv's are off).
    pub(crate) fn request(
        &self,
        store: &mut Option<EmoteStore>,
        fb: &Option<FbEmotes>,
        ch: &Channel,
        m: &Message,
        under: crate::zebra::Under,
        stv: Option<&str>,
    ) {
        if !self.on {
            return;
        }
        for url in self.extra.urls(m, stv) {
            let key = crate::zebra::picture_key(badge_key(url), under.for_loader(store, fb));
            if let Some(s) = store {
                s.request(&key);
            } else if let Some(f) = fb {
                f.request(&key);
            }
        }
        let Some(room) = room_of(ch, m.platform) else {
            return;
        };
        for b in m.badges.iter().take(MAX_BADGES) {
            let Pic::At(url) = self.pic(m.platform, room, b) else {
                continue;
            };
            let key = crate::zebra::picture_key(badge_key(url), under.for_loader(store, fb));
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
    /// the picture budget has none left for this line (inside tmux): every badge stays its letter,
    /// in the slot its picture would have, so the line does not move.
    pub(crate) held: bool,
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
pub(crate) fn lay(b: &mut Rows, m: &Message, look: &Look, mode: EmoteMode) -> bool {
    let slot = look.badges.and(mode.badge_cells());
    let held = look.badges.is_some_and(|v| v.held);
    for &bd in m.badges.iter().take(MAX_BADGES) {
        let Some(w) = slot.filter(|_| can_pic(m.platform, &bd)) else {
            b.prefix(badge_span(bd), 1);
            continue;
        };
        let pic = look.badges.map_or(Pic::Never, |v| v.pic(m.platform, &bd));
        let key = match pic {
            Pic::At(u) => Some(crate::zebra::picture_key(badge_key(u), b.under)),
            Pic::Coming => None,
            Pic::Never => {
                b.prefix(badge_span(bd), 1);
                continue;
            }
        };
        match key.filter(|k| !held && mode.cells(k) == Some(w)) {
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
    // beside them, what the chatter picked or earned elsewhere: a picture once it is ready, the same width of
    // blank until then (a picture landing moves nothing); a chatter with none costs no cell. true when any
    // holds a slot, so the name keeps its gap
    let (Some(w), Some(view)) = (slot, look.badges) else {
        return false;
    };
    let stv = look.user.and_then(|u| u.stv_badge.as_deref());
    let mut drew = false;
    for url in view.pics.extra.urls(m, stv) {
        let key = crate::zebra::picture_key(badge_key(url), b.under);
        if !held && mode.cells(&key) == Some(w) {
            b.places.push(Place { col: b.col, w, key });
        }
        b.prefix(Span::raw(" ".repeat(w as usize)), w);
        drew = true;
    }
    drew
}

#[cfg(test)]
impl BadgePics {
    /// every generic kick picture answered: yes (served) or no.
    pub(crate) fn seed_roles(&mut self, yes: bool) {
        for r in &mut self.roles {
            r.known = if yes { Known::Yes } else { Known::No };
        }
    }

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
