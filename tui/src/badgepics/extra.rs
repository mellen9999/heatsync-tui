//! what a chatter wears beside their room's badges: the sub flair they picked on heatsync (a twitch sub
//! badge, `/api/users/flair`), chatterino's badges (heatsync's own mirror of the list, `/api/chatterino-badges`,
//! so no third party ever sees this machine) and the 7tv badge the paint lookup already brings.
//!
//! pictures only, like the rest of the badges: a text-only terminal has nothing to show them with and asks for
//! nothing. a picture that is not ready holds its slot blank (a picture landing moves nothing); a chatter who
//! wears none costs no cell. betterttv's art is svg (this terminal draws png, webp
//! and gif) and frankerfacez has no list of its own on heatsync, so neither is asked for.
//!
//! all of it is hostile input: a picture must be https on a host this file names, an id a plain number, and
//! every list is bounded.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::{Message, Platform};
use serde_json::Value;

use crate::http::{agent, BASE};

/// a flair (or "wears none") is asked for again after this.
const FLAIR_TTL: Duration = Duration::from_secs(600);
/// a failed ask is made again after this.
const RETRY: Duration = Duration::from_secs(30);
/// ids in one ask (the route takes 100).
const BATCH: usize = 50;
/// minimum spacing of asks: a busy room is a trickle.
const SPACING: Duration = Duration::from_millis(500);
/// chatters held; the oldest answer goes first.
const MAX_CHATTERS: usize = 500;
/// the chatterino list is read again after this, and after a failure this soon.
const LIST_TTL: Duration = Duration::from_secs(6 * 3600);
const LIST_RETRY: Duration = Duration::from_secs(300);
/// people the chatterino list may name — a hostile reply can't balloon memory.
const LIST_USERS: usize = 50_000;
/// kinds of chatterino badge read.
const LIST_KINDS: usize = 50;
/// pictures one name wears beyond its room's badges.
pub(crate) const MAX_EXTRA: usize = 3;
/// longest picture address kept.
const MAX_URL: usize = 512;

const TWITCH_CDN: &str = "https://static-cdn.jtvnw.net/";

/// a chatterino badge picture: https on the host chatterino serves them from.
fn chatterino_art(u: &str) -> bool {
    u.len() <= MAX_URL
        && ["https://fourtf.com/", "https://chatterino.com/"]
            .iter()
            .any(|p| u.starts_with(p))
}

/// a 7tv badge picture: https on 7tv's badge path, a plain file.
pub(crate) fn stv_art(u: &str) -> bool {
    u.len() <= MAX_URL
        && u.starts_with("https://cdn.7tv.app/badge/")
        && !u.contains("..")
        && u.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'.' | b'-' | b'_' | b':'))
}

/// `/api/users/flair` → each id asked: the twitch sub badge it picked, or none. only the `twitch_sub` kind,
/// only a picture on twitch's own cdn. `None` = not the shape the route answers with (asked again later).
fn parse_flairs(v: &Value, asked: &[u64]) -> Option<HashMap<u64, Option<String>>> {
    let flairs = v.get("flairs")?.as_object()?;
    Some(
        asked
            .iter()
            .map(|id| {
                let url = flairs
                    .get(&id.to_string())
                    .filter(|f| f.get("flair_type").and_then(Value::as_str) == Some("twitch_sub"))
                    .and_then(|f| f.get("badge_url")?.as_str())
                    .filter(|u| u.len() <= MAX_URL && u.starts_with(TWITCH_CDN))
                    .map(str::to_string);
                (*id, url)
            })
            .collect(),
    )
}

/// `/api/chatterino-badges` → the pictures each person (twitch id) wears, in the list's order.
fn parse_chatterino(v: &Value) -> HashMap<u64, Vec<String>> {
    let mut out: HashMap<u64, Vec<String>> = HashMap::new();
    let mut people = 0;
    for b in v
        .get("badges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(LIST_KINDS)
    {
        let Some(url) = ["image2", "image1"]
            .iter()
            .find_map(|k| b.get(*k)?.as_str())
            .filter(|u| chatterino_art(u))
        else {
            continue;
        };
        for u in b
            .get("users")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = u.as_u64().or_else(|| u.as_str()?.parse().ok());
            if let Some(id) = id {
                if people >= LIST_USERS {
                    return out;
                }
                out.entry(id).or_default().push(url.to_string());
                people += 1;
            }
        }
    }
    out
}

struct Entry {
    url: Option<String>,
    at: Instant,
    asked: bool,
}

enum Answer {
    Flairs(Vec<u64>, Option<HashMap<u64, Option<String>>>),
    List(Option<HashMap<u64, Vec<String>>>),
}

pub(crate) struct Extras {
    /// `sub_flair`.
    flair_on: bool,
    /// `third_party_badges`.
    third_on: bool,
    flairs: HashMap<u64, Entry>,
    wanted: Vec<u64>,
    inflight: bool,
    next_at: Instant,
    chatterino: Option<HashMap<u64, Vec<String>>>,
    list_at: Option<Instant>,
    list_busy: bool,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl Extras {
    pub(crate) fn new() -> Extras {
        let (tx, rx) = channel();
        Extras {
            flair_on: true,
            third_on: true,
            flairs: HashMap::new(),
            wanted: Vec::new(),
            inflight: false,
            next_at: Instant::now(),
            chatterino: None,
            list_at: None,
            list_busy: false,
            tx,
            rx,
        }
    }

    pub(crate) fn flair_on(&self) -> bool {
        self.flair_on
    }

    pub(crate) fn third_on(&self) -> bool {
        self.third_on
    }

    pub(crate) fn set_flair(&mut self, on: bool) {
        self.flair_on = on;
    }

    pub(crate) fn set_third(&mut self, on: bool) {
        self.third_on = on;
    }

    /// the twitch id a line's chatter has, when it is a twitch line with a plain one.
    fn id_of(m: &Message) -> Option<u64> {
        (m.platform == Platform::Twitch)
            .then(|| m.uid.as_deref()?.parse().ok())
            .flatten()
    }

    /// a line is on screen: ask for its chatter's flair unless it is held fresh or already asked.
    pub(crate) fn want(&mut self, m: &Message) {
        let Some(id) = Self::id_of(m).filter(|_| self.flair_on) else {
            return;
        };
        let now = Instant::now();
        if let Some(e) = self.flairs.get(&id) {
            if e.asked || now.saturating_duration_since(e.at) < FLAIR_TTL {
                return;
            }
        } else if self.flairs.len() >= MAX_CHATTERS {
            let oldest = self
                .flairs
                .iter()
                .filter(|(_, e)| !e.asked)
                .min_by_key(|(_, e)| e.at)
                .map(|(k, _)| *k);
            match oldest {
                Some(k) => self.flairs.remove(&k),
                None => return,
            };
        }
        let held = self.flairs.remove(&id).and_then(|e| e.url);
        self.flairs.insert(
            id,
            Entry {
                url: held,
                at: now,
                asked: true,
            },
        );
        self.wanted.push(id);
    }

    /// merge finished asks; start the next one when due.
    pub(crate) fn pump(&mut self, on: bool) {
        while let Ok(a) = self.rx.try_recv() {
            match a {
                Answer::Flairs(ids, got) => {
                    self.inflight = false;
                    match got {
                        Some(mut got) => {
                            for id in ids {
                                if let Some(e) = self.flairs.get_mut(&id) {
                                    e.url = got.remove(&id).flatten();
                                    e.at = Instant::now();
                                    e.asked = false;
                                }
                            }
                        }
                        // trouble: let them be asked again, after a pause
                        None => {
                            self.next_at = Instant::now() + RETRY;
                            for id in ids {
                                if let Some(e) = self.flairs.get_mut(&id) {
                                    e.asked = false;
                                }
                            }
                        }
                    }
                }
                Answer::List(got) => {
                    self.list_busy = false;
                    self.list_at = Some(Instant::now());
                    if got.is_some() {
                        self.chatterino = got;
                    }
                }
            }
        }
        if !on || !self.flair_on || self.inflight || self.wanted.is_empty() {
            return;
        }
        if Instant::now() < self.next_at {
            return;
        }
        // newest chatters first: they are at the bottom of the screen
        let from = self.wanted.len().saturating_sub(BATCH);
        let ids: Vec<u64> = self.wanted.drain(from..).collect();
        self.inflight = true;
        self.next_at = Instant::now() + SPACING;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let list: Vec<String> = ids.iter().map(u64::to_string).collect();
            let got = agent()
                .get(&format!("{BASE}/api/users/flair?ids={}", list.join(",")))
                .call()
                .ok()
                .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
                .and_then(|v| parse_flairs(&v, &ids));
            let _ = tx.send(Answer::Flairs(ids, got));
        });
    }

    /// once per tick: read the chatterino list when it is wanted and not held fresh. graphics tiers only.
    pub(crate) fn sweep(&mut self, tier: bool, on: bool) {
        if !tier || !on || !self.third_on || self.list_busy {
            return;
        }
        let wait = if self.chatterino.is_some() {
            LIST_TTL
        } else {
            LIST_RETRY
        };
        if self
            .list_at
            .is_some_and(|at| Instant::now().saturating_duration_since(at) < wait)
        {
            return;
        }
        self.list_busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let got = agent()
                .get(&format!("{BASE}/api/chatterino-badges"))
                .call()
                .ok()
                .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
                .filter(|v| v.get("badges").is_some_and(Value::is_array))
                .map(|v| parse_chatterino(&v));
            let _ = tx.send(Answer::List(got));
        });
    }

    /// the pictures this line's chatter wears beside the room's badges, in the order they draw: the 7tv badge
    /// (`stv`, as the paint lookup holds it, already gated by the 7tv switch), chatterino's, then the sub flair.
    pub(crate) fn urls<'a>(&'a self, m: &Message, stv: Option<&'a str>) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::new();
        out.extend(stv.filter(|u| stv_art(u)));
        let id = Self::id_of(m);
        if let (true, Some(id), Some(list)) = (self.third_on, id, &self.chatterino) {
            out.extend(list.get(&id).into_iter().flatten().map(String::as_str));
        }
        if let (true, Some(id)) = (self.flair_on, id) {
            out.extend(self.flairs.get(&id).and_then(|e| e.url.as_deref()));
        }
        out.truncate(MAX_EXTRA);
        out
    }

    #[cfg(test)]
    pub(crate) fn seed_flair(&mut self, id: u64, url: Option<&str>) {
        self.flairs.insert(
            id,
            Entry {
                url: url.map(str::to_string),
                at: Instant::now(),
                asked: false,
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn seed_chatterino(&mut self, v: &Value) {
        self.chatterino = Some(parse_chatterino(v));
        self.list_at = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests;
