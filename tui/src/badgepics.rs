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
//! the one exception is a line the frame's picture budget gave nothing (inside tmux, past its cap): it has no
//! picture this frame, so its letters stand one cell each, no blank after them, as the
//! older lines past it (words) already draw them.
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
use crate::emote::render::{badge_key, run_key, EmoteStore};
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
/// a streamer's own mod and vip art (ffz), the one other place a room badge may come from.
pub(crate) const FFZ_ROOM_CDN: &str = "https://cdn.frankerfacez.com/room-badge/";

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

    /// a channel's own ffz mod and vip art (`/api/badges/ffz/<login>`) standing in for twitch's
    /// `moderator/1` and `vip/1` there, as in the extension and the desktop app: 2x first, then 1x
    /// (mod also `moderator_badge`). a room without any answers nulls, and nothing changes.
    pub(crate) fn ffz_room(&mut self, v: &Value) {
        let pick = |k: &str| {
            let o = v.get(k)?;
            o.get("2").or_else(|| o.get("1"))?.as_str()
        };
        let rows = [
            (
                "moderator/1",
                pick("mod_urls").or_else(|| v.get("moderator_badge").and_then(Value::as_str)),
            ),
            ("vip/1", pick("vip_badge")),
        ];
        for (key, url) in rows {
            let Some(url) = url else { continue };
            let url = url
                .strip_prefix("//")
                .map_or_else(|| url.to_string(), |r| format!("https://{r}"));
            if url.len() <= 512 && url.starts_with(FFZ_ROOM_CDN) {
                self.named.insert(key.to_string(), url);
            }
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
        // a member: the art its own line came with (see `learn_member`)
        Platform::Youtube => b.kind == BadgeKind::Member,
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
    /// youtube's member badge art by room, as lines of that room carried it
    member: HashMap<String, String>,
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
            member: HashMap::new(),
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

    /// a youtube line of `room` came with its member badge's picture: kept for the room's member badges. believed
    /// only on youtube's own picture hosts (https, no userinfo), so a relayed line cannot send the terminal anywhere
    /// else; letters mode keeps nothing.
    pub(crate) fn learn_member(&mut self, room: &str, url: &str) {
        let key = room.to_ascii_lowercase();
        if !self.on
            || !valid_room(room)
            || !youtube_art(url)
            || self.member.get(&key).is_some_and(|u| u == url)
            || (!self.member.contains_key(&key) && self.member.len() >= MAX_ROOMS)
        {
            return;
        }
        self.member.insert(key, url.to_string());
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
        if platform == Platform::Youtube {
            return self
                .member
                .get(&room.to_ascii_lowercase())
                .filter(|_| b.kind == BadgeKind::Member)
                .map_or(Pic::Never, |u| Pic::At(u));
        }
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

    /// ask the image loader for the pictures this line's badges wear. `with` is what the chatter's other lookups
    /// hold for the line (the 7tv badge, the id).
    pub(crate) fn request(
        &self,
        store: &mut Option<EmoteStore>,
        fb: &Option<FbEmotes>,
        ch: &Channel,
        m: &Message,
        under: crate::zebra::Under,
        with: Lookups,
    ) {
        if !self.on {
            return;
        }
        let row = slots(
            Some((self, ch)),
            m,
            with.stv,
            with.uid.and_then(|u| u.parse().ok()),
            true,
        );
        // only the store joins runs, and only when it is the backend that draws now
        let join = crate::backends::pick(store, fb) == crate::backends::Pick::Term
            && store.as_ref().is_some_and(|s| s.picture_cap().is_some());
        let mut i = 0;
        while i < row.len() {
            let n = pics_from(&row, i);
            let urls: Vec<&str> = row[i..i + n].iter().filter_map(Slot::url).collect();
            // inside tmux's own sixel a run of badges is one picture, asked for as one; a lone badge, or
            // any other tier, is asked for one by one
            let run = join.then(|| run_key(&urls)).flatten();
            let keys: Vec<String> = match run {
                Some(k) => vec![k],
                None => urls.iter().map(|u| badge_key(u)).collect(),
            };
            for k in keys {
                let key = crate::zebra::picture_key(k, under.for_loader(store, fb));
                crate::backends::request(store, fb, &key);
            }
            i += n.max(1);
        }
    }
}

/// the room of this tab a line from `platform` came from.
fn room_of(ch: &Channel, platform: Platform) -> Option<&str> {
    ch.subs().find(|(p, _)| *p == platform).map(|(_, n)| n)
}

/// the room a line's badges are the pictures of: the room the line itself came from (a mention echoed into the mentions
/// tab, or a followed channel's row in another room's tab, is not from the tab's own room), else the tab's room for its
/// platform. the room's map is asked for by the sweep when any open tab has the room.
fn room_for<'a>(ch: &'a Channel, m: &'a Message) -> Option<&'a str> {
    let own = m.extra.channel.as_str();
    if !own.is_empty() && valid_room(own) {
        return Some(own);
    }
    room_of(ch, m.platform)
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

/// an address youtube's own picture hosts serve: https, `*.ggpht.com` or `*.googleusercontent.com`, no userinfo
fn youtube_art(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= 300
        && url.bytes().all(|c| c.is_ascii_graphic())
        && (host.ends_with(".ggpht.com") || host.ends_with(".googleusercontent.com"))
        && !host.contains(['@', ':'])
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
        Platform::Twitch => {
            let mut map = Map::twitch(&v);
            if valid_ffz_login(channel) {
                let url = format!("{BASE}/api/badges/ffz/{}", channel.to_ascii_lowercase());
                // the streamer's own art is a bonus: no answer leaves twitch's mod and vip
                if let Some(f) = agent()
                    .get(&url)
                    .call()
                    .ok()
                    .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
                {
                    map.ffz_room(&f);
                }
            }
            map
        }
        _ => Map::kick(&v),
    })
}

/// the login shape the ffz route takes: `[a-z0-9_]{1,25}`.
fn valid_ffz_login(name: &str) -> bool {
    (1..=25).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// one place in a name's badge row, in the order they draw.
enum Slot<'a> {
    /// a letter alone: a badge that can never have a picture, or pictures are off
    Letter(Badge),
    /// a badge's slot, the letter holding it until the picture is ready. `None`: the room's map has not landed
    Pic(Badge, Option<&'a str>),
    /// beside the badges: the sub flair, chatterino's or the 7tv badge. blank until its picture is ready
    Extra(&'a str),
}

impl Slot<'_> {
    /// the address of the picture this place shows, when it has one.
    fn url(&self) -> Option<&str> {
        match self {
            Slot::Pic(_, u) => *u,
            Slot::Extra(u) => Some(u),
            Slot::Letter(_) => None,
        }
    }
}

/// a line's badge row: what `lay` draws and `request` asks the loader for, from this one list, so what is
/// asked for is what is drawn. `pictures`: a graphics tier with `badges=pictures`, else every badge is its letter.
fn slots<'a>(
    view: Option<(&'a BadgePics, &'a Channel)>,
    m: &Message,
    stv: Option<&'a str>,
    uid: Option<u64>,
    pictures: bool,
) -> Vec<Slot<'a>> {
    let mut out = Vec::new();
    for &bd in m.badges.iter().take(MAX_BADGES) {
        if !pictures || !can_pic(m.platform, &bd) {
            out.push(Slot::Letter(bd));
            continue;
        }
        let pic = view.map_or(Pic::Never, |(pics, ch)| {
            room_for(ch, m).map_or(Pic::Never, |room| pics.pic(m.platform, room, &bd))
        });
        out.push(match pic {
            Pic::At(u) => Slot::Pic(bd, Some(u)),
            Pic::Coming => Slot::Pic(bd, None),
            Pic::Never => Slot::Letter(bd),
        });
    }
    if let (true, Some((pics, _))) = (pictures, view) {
        out.extend(pics.extra.urls(m, stv, uid).into_iter().map(Slot::Extra));
    }
    out
}

/// how many places from `i` on have a picture to show, side by side: the run a tmux frame draws as one picture.
fn pics_from(row: &[Slot], i: usize) -> usize {
    row[i..].iter().take_while(|s| s.url().is_some()).count()
}

/// a badge's letter in the slot of `w` cells its picture will fill: the rest of the slot blank.
fn letter_in_slot(b: &mut Rows, bd: Badge, w: u16) {
    b.prefix(badge_span(bd), 1);
    if w > 1 {
        b.prefix(Span::raw(" ".repeat(w as usize - 1)), w - 1);
    }
}

fn pic_key(url: &str, under: crate::zebra::Under) -> String {
    crate::zebra::picture_key(badge_key(url), under)
}

/// the platform's logo at the front of the line's first badge run (`layout::marklogo::folds` hands it over): inside tmux's
/// own sixel the logo and the run are ONE picture, so the logo costs the frame nothing more than the badges do. the
/// cells the logo and the slots reserve are filled here, and the number of slots taken is returned. with no run to
/// join (no badge has a picture) or a run that can never be built, the logo is its own picture as it is alone; while
/// the joined picture is made the logo and the badges stand as letters in the slots it will fill, so nothing moves.
fn lay_lead(
    b: &mut Rows,
    m: &Message,
    mode: EmoteMode,
    p: Platform,
    row: &[Slot],
    slot: Option<u16>,
    held: bool,
) -> usize {
    use crate::emote::logo;
    use crate::layout::marklogo;
    let alone = |b: &mut Rows| {
        // only twitch and kick fold (youtube's icon is a click target and stays its own picture): no link to ask
        let link = logo::link_of(m, ("", ""));
        marklogo::lay(b, &mode, &[(p, String::new())], link.as_deref());
        0
    };
    let n = pics_from(row, 0);
    let Some(w) = slot.filter(|_| n > 0 && !held) else {
        return alone(b);
    };
    let urls: Vec<&str> = std::iter::once(logo::url_for(p, b.cut))
        .chain(row[..n].iter().filter_map(Slot::url))
        .collect();
    let Some(rk) = run_key(&urls) else {
        return alone(b);
    };
    let key = crate::zebra::picture_key(rk, b.under);
    let wide = marklogo::width(&mode, p).saturating_add(w.saturating_mul(n as u16));
    if mode.cells(&key) == Some(wide) {
        b.places.push(Place {
            col: b.col,
            w: wide,
            key,
        });
        b.prefix(Span::raw(" ".repeat(usize::from(wide))), wide);
        return n;
    }
    mode.want(&key);
    if mode.failed(&key) {
        return alone(b);
    }
    marklogo::letter(b, p, marklogo::width(&mode, p));
    for s in &row[..n] {
        match s {
            Slot::Pic(bd, _) => letter_in_slot(b, *bd, w),
            _ => b.prefix(Span::raw(" ".repeat(usize::from(w))), w),
        }
    }
    n
}

/// what the lookups of the chatter hold for a line, beside the line itself: the 7tv badge the paint lookup has for
/// them (none when 7tv's are off) and their twitch id when the line carried none of its own.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lookups<'a> {
    pub(crate) stv: Option<&'a str>,
    pub(crate) uid: Option<&'a str>,
}

/// a name's badges, in the row: a letter as before, or (pictures on, a graphics
/// tier) a slot of one fixed width holding the picture once it is ready, else the
/// letter. a badge whose room has no picture for it is its letter alone. at most [`MAX_BADGES`].
///
/// inside tmux's own sixel (the only place pictures are counted) a run of two or more picture slots is
/// ONE picture, built once from the run's addresses (`run_key`): the same cells the slots reserve, so the
/// line never moves when it lands, and it is one picture of the frame's budget instead of one per badge.
/// until it is ready its slots hold their letters; if it can never be built each slot shows its own
/// picture, asked for then. a line the budget gave no picture (`held`) holds nothing: its letters one cell
/// each, no blank after them (the cells would stay empty for as long as the line is on screen).
pub(crate) fn lay(
    b: &mut Rows,
    m: &Message,
    look: &Look,
    mode: EmoteMode,
    lead: Option<Platform>,
) -> bool {
    let slot = look.badges.and(mode.badge_cells());
    let held = look.badges.is_some_and(|v| v.held);
    let stv = look.user.and_then(|u| u.stv_badge.as_deref());
    let uid = look.user.and_then(|u| u.uid);
    let row = slots(
        look.badges.map(|v| (v.pics, v.ch)),
        m,
        stv,
        uid,
        slot.is_some(),
    );
    let join = mode.joins_badges();
    let mut i = lead.map_or(0, |p| lay_lead(b, m, mode, p, &row, slot, held));
    while i < row.len() {
        let n = pics_from(&row, i);
        let Some(w) = slot.filter(|_| n > 0) else {
            match &row[i] {
                Slot::Letter(bd) => b.prefix(badge_span(*bd), 1),
                // the room's map has not landed: the letter holds the slot its picture will fill
                // (a line the picture budget has none for keeps no slot, see `held` below)
                Slot::Pic(bd, _) => {
                    letter_in_slot(b, *bd, if held { 1 } else { slot.unwrap_or(1) })
                }
                Slot::Extra(_) => {}
            }
            i += 1;
            continue;
        };
        let run = &row[i..i + n];
        // a lone badge has its own picture; so has each of a run that could not be built. a run still on its
        // way is its letters (a badge's own picture, held from elsewhere, would spend one picture per badge)
        let mut own = join;
        if join && n >= 2 {
            let urls: Vec<&str> = run.iter().filter_map(Slot::url).collect();
            if let Some(rk) = run_key(&urls) {
                let key = crate::zebra::picture_key(rk, b.under);
                let wide = w.saturating_mul(n as u16);
                if !held && mode.cells(&key) == Some(wide) {
                    b.places.push(Place {
                        col: b.col,
                        w: wide,
                        key,
                    });
                    b.prefix(Span::raw(" ".repeat(wide as usize)), wide);
                    i += n;
                    continue;
                }
                if !held {
                    mode.want(&key);
                }
                own = mode.failed(&key);
            }
        }
        for s in run {
            let key = s.url().map(|u| pic_key(u, b.under));
            let ready = key.filter(|k| !held && (own || !join) && mode.cells(k) == Some(w));
            if own && !held && ready.is_none() {
                if let Some(u) = s.url() {
                    mode.want(&pic_key(u, b.under));
                }
            }
            match (s, ready) {
                (_, Some(key)) => {
                    b.places.push(Place { col: b.col, w, key });
                    b.prefix(Span::raw(" ".repeat(w as usize)), w);
                }
                // a line the budget has no picture for stands its letters one cell each, as the older lines
                // that show words do, and a flair or third-party badge (no letter to show) takes no cell:
                // no empty cell is kept for art that is not coming
                (Slot::Pic(bd, _), None) => letter_in_slot(b, *bd, if held { 1 } else { w }),
                _ if held => {}
                _ => b.prefix(Span::raw(" ".repeat(w as usize)), w),
            }
        }
        i += n;
    }
    row.iter().any(|s| matches!(s, Slot::Extra(_)))
}

#[cfg(test)]
impl BadgePics {
    /// every generic kick picture answered: yes (served) or no.
    pub(crate) fn seed_roles(&mut self, yes: bool) {
        for r in &mut self.roles {
            r.known = if yes { Known::Yes } else { Known::No };
        }
    }

    /// the member art a room has learned.
    pub(crate) fn member_art(&self, room: &str) -> Option<&str> {
        self.member
            .get(&room.to_ascii_lowercase())
            .map(String::as_str)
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
