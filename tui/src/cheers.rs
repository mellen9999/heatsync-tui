//! twitch cheer words drawn as their art (`core::cheer`). a twitch line that came with bits asks heatsync.org
//! for its room's art, once (and again after 1m, 2m, 4m … 30m when the answer was empty or failed): the
//! room's login is all that leaves the machine, no login of yours, never in the demo. the pictures are
//! twitch's, from its own image host (named in the readme). when the art lands, the cheer lines already on
//! screen are dressed with it; a cheer line that lands after is dressed as it comes.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use heatsync_core::cheer::{path, Art};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{Channel, Platform};

use crate::app::App;

/// the most rooms kept; the oldest answer leaves first
const MAX_ROOMS: usize = 64;
const RETRY_SECS: u64 = 60;
const RETRY_MAX_SECS: u64 = 30 * 60;
const MAX_RETRY: usize = 200;

type Answer = (String, Option<Art>);

struct Link {
    ask: Sender<String>,
    answers: Receiver<Answer>,
    /// a test's end of the wire: the asks, and where it puts the answers. no test ever calls out.
    #[cfg(test)]
    wire: (Receiver<String>, Sender<Answer>),
}

#[derive(Default)]
pub(crate) struct State {
    link: Option<Link>,
    /// no server to ask (a bad `HEATSYNC_URL`, no thread)
    dead: bool,
    rooms: Vec<(String, Art)>,
    /// room → (misses so far, not before)
    retry: HashMap<String, (u32, u64)>,
    asked: HashSet<String>,
}

#[cfg(test)]
fn spawn() -> Option<Link> {
    let (ask, asks) = mpsc::channel::<String>();
    let (tell, answers) = mpsc::channel();
    Some(Link {
        ask,
        answers,
        wire: (asks, tell),
    })
}

#[cfg(not(test))]
fn spawn() -> Option<Link> {
    let base = crate::hsauth::base_url().ok()?;
    let (ask, asks) = mpsc::channel::<String>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("cheermotes".into())
        .spawn(move || {
            // ends when the app drops its end
            for room in asks {
                let art = path(&room)
                    .and_then(|p| crate::http::cheermotes(&base, &p))
                    .and_then(|v| Art::parse(&v));
                if tell.send((room, art)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

impl State {
    fn art(&self, room: &str) -> Option<&Art> {
        self.rooms.iter().find(|r| r.0 == room).map(|r| &r.1)
    }

    /// should this room be asked for now: not known, not in flight, not backed off.
    fn want(&mut self, room: &str, now: u64) -> bool {
        if self.dead
            || path(room).is_none()
            || self.art(room).is_some()
            || self.asked.contains(room)
            || self.retry.get(room).is_some_and(|r| now < r.1)
        {
            return false;
        }
        self.asked.insert(room.to_string());
        true
    }

    fn send(&mut self, room: &str) {
        if self.link.is_none() {
            self.link = spawn();
        }
        let sent = self
            .link
            .as_ref()
            .is_some_and(|l| l.ask.send(room.into()).is_ok());
        if !sent {
            self.link = None;
            self.dead = true;
            self.asked.remove(room);
        }
    }

    /// the answer: art keeps the room, nothing backs the next ask off. true = something usable landed.
    fn got(&mut self, room: &str, art: Option<Art>, now: u64) -> bool {
        self.asked.remove(room);
        match art {
            Some(a) => {
                self.retry.remove(room);
                self.rooms.retain(|r| r.0 != room);
                self.rooms.push((room.to_string(), a));
                if self.rooms.len() > MAX_ROOMS {
                    self.rooms.remove(0);
                }
                true
            }
            None => {
                let n = self.retry.get(room).map_or(0, |r| r.0) + 1;
                let wait = (RETRY_SECS << (n - 1).min(10)).min(RETRY_MAX_SECS);
                if self.retry.len() >= MAX_RETRY && !self.retry.contains_key(room) {
                    self.retry.clear();
                }
                self.retry.insert(room.to_string(), (n, now + wait));
                false
            }
        }
    }

    /// a line landing: the refs its cheer words take. a twitch line with bits asks for the room's art when
    /// it has none; with no art yet the line stays as it came.
    pub(crate) fn line(
        &mut self,
        platform: Platform,
        channel: &str,
        bits: u32,
        text: &str,
        now: u64,
    ) -> Vec<Emote> {
        if platform != Platform::Twitch || bits == 0 {
            return Vec::new();
        }
        let room = channel.to_ascii_lowercase();
        if self.want(&room, now) {
            self.send(&room);
        }
        self.art(&room).map_or_else(Vec::new, |a| a.dress(text))
    }

    /// the asks since the last look (a test's side of the wire).
    #[cfg(test)]
    pub(crate) fn asked(&self) -> Vec<String> {
        self.link
            .as_ref()
            .map_or(Vec::new(), |l| l.wire.0.try_iter().collect())
    }

    /// the server answers. it lands on the next `pump`.
    #[cfg(test)]
    pub(crate) fn answer(&mut self, room: &str, art: Option<Art>) {
        if self.link.is_none() {
            self.link = spawn();
        }
        let l = self.link.as_ref().expect("a test link");
        l.wire
            .1
            .send((room.into(), art))
            .expect("the app holds its end");
    }
}

/// `refs` with the cheer pictures a line's words take, `refs` itself when there are none.
pub(crate) fn dressed(refs: Option<Arc<EmoteSet>>, art: Vec<Emote>) -> Option<Arc<EmoteSet>> {
    if art.is_empty() {
        return refs;
    }
    let base = refs.as_deref().unwrap_or(EmoteSet::none());
    Some(Arc::new(base.with_refs(art)))
}

/// the cheer lines already in `channels` of `room`, dressed with its art. true = a line changed.
fn redress(channels: &mut [Channel], room: &str, art: &Art) -> bool {
    let mut any = false;
    for ch in channels {
        for m in ch.messages.iter_mut() {
            if m.platform != Platform::Twitch
                || m.extra.bits == 0
                || !m.extra.channel.eq_ignore_ascii_case(room)
            {
                continue;
            }
            let add: Vec<Emote> = art
                .dress(&m.text)
                .into_iter()
                .filter(|e| m.refs().get(&e.name).is_none())
                .collect();
            if add.is_empty() {
                continue;
            }
            m.emotes = Some(Arc::new(m.refs().with_refs(add)));
            any = true;
        }
    }
    any
}

/// once per tick: take what was answered. the focused tab's sweep then fetches the pictures of the lines
/// that changed.
pub(crate) fn pump(app: &mut App) {
    let got: Vec<Answer> = match &app.found.cheers.link {
        Some(l) => l.answers.try_iter().collect(),
        None => return,
    };
    let now = crate::clock::now_secs();
    for (room, art) in got {
        if app.found.cheers.got(&room, art, now) {
            if let Some(a) = app.found.cheers.art(&room) {
                redress(&mut app.channels, &room, a);
            }
        }
    }
}
