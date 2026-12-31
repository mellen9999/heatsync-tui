//! your sub and follower emotes in a twitch room's offer. when a room opens, the emotes twitch itself lets
//! you use there are asked for once and kept for the run (the law's native list): by twitch directly when this
//! terminal holds a twitch login (the token goes to twitch and nowhere else), else by your heatsync account.
//! nothing is asked with neither login, nor in the demo. a twitch login without the emote permission (one made
//! before it existed, or through the no-account door) still gets the sets twitch names at chat login
//! (`subemotes_sets`): your subs everywhere, not a room's follower emotes. a failed ask is tried again after
//! 1m, 2m, 4m … 30m; a missing permission is never tried again in this run.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use heatsync_core::emote::Emote;
use heatsync_core::i18n::tr;
use heatsync_core::subemotes::{from_account, from_helix, joined, MAX_PAGES};
use heatsync_core::Platform;
use serde_json::Value;

use crate::app::{App, Feed};
use crate::grant::Source;

/// the most rooms kept; the oldest leaves first
const MAX_ROOMS: usize = 64;
const RETRY_SECS: u64 = 60;
const RETRY_MAX_SECS: u64 = 30 * 60;
const MAX_RETRY: usize = 200;

/// what a door answered.
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Said<T> {
    Ok(T),
    /// the login lacks the permission for it
    NoScope,
    /// the account has not allowed it on the website
    Relink,
    /// no answer, or one that says nothing: ask again later
    Down,
}

/// the twitch login as twitch itself reads it.
#[derive(PartialEq, Clone)]
pub(crate) struct Me {
    pub token: String,
    pub client_id: String,
    pub user_id: String,
}

/// the token is a bearer secret: a `{:?}` (a failed `assert_eq!`, a log line) never prints it.
impl std::fmt::Debug for Me {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Me")
            .field("token", &"[REDACTED]")
            .field("client_id", &self.client_id)
            .field("user_id", &self.user_id)
            .finish()
    }
}

/// the outside world, so the whole ask can be tested without any of it.
pub(crate) trait Wire: Send + Sync {
    /// a twitch login's number (the room id).
    fn room_id(&self, login: &str) -> Option<u64>;
    /// the terminal's twitch login; None = there is none (or it ended).
    fn me(&self) -> Option<Said<Me>>;
    /// one page of twitch's own answer for you in a room.
    fn helix(&self, me: &Me, room: u64, after: Option<&str>) -> Said<Value>;
    /// the heatsync account's answer for a room; None = no heatsync login.
    fn account(&self, room: u64) -> Option<Said<Value>>;
    /// the emotes of the sets twitch names for the twitch login, any room; None = no twitch login.
    fn sets(&self) -> Option<Said<Vec<Emote>>>;
}

/// the one thing said when a door needs the person to do something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hint {
    Twitch,
    Account,
    Relink,
}

impl Hint {
    fn words(self) -> &'static str {
        match self {
            Hint::Twitch => tr("subemotes.relogin_twitch"),
            Hint::Account => tr("subemotes.relogin_account"),
            Hint::Relink => tr("subemotes.relink"),
        }
    }
}

/// what one room's ask came to.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Fetched {
    pub list: Option<Vec<Emote>>,
    pub hint: Option<Hint>,
    /// twitch said the login lacks the permission: it is not asked again this run.
    pub twitch_closed: bool,
    pub down: bool,
}

/// all pages of twitch's answer for a room.
fn pages(w: &dyn Wire, me: &Me, room: u64) -> Said<Vec<Emote>> {
    let (mut got, mut after) = (Vec::new(), None::<String>);
    for _ in 0..MAX_PAGES {
        match w.helix(me, room, after.as_deref()) {
            Said::Ok(v) => {
                let (list, next) = from_helix(&v);
                got.push(list);
                match next {
                    Some(n) => after = Some(n),
                    None => return Said::Ok(joined(got)),
                }
            }
            Said::NoScope => return Said::NoScope,
            Said::Relink => return Said::Relink,
            Said::Down => return Said::Down,
        }
    }
    Said::Ok(joined(got))
}

/// your emotes for one room: twitch's own answer when this terminal has a twitch login (and `helix` is
/// still open); else, or when twitch refuses the login the permission, the login's sets; and the account's.
pub(crate) fn fetch(w: &dyn Wire, login: &str, helix: bool) -> Fetched {
    let mut out = Fetched::default();
    let Some(room) = w.room_id(login) else {
        out.down = true;
        return out;
    };
    if helix {
        match w.me() {
            Some(Said::Ok(me)) => match pages(w, &me, room) {
                Said::Ok(list) => {
                    out.list = Some(list);
                    return out;
                }
                Said::NoScope | Said::Relink => {
                    out.hint = Some(Hint::Twitch);
                    out.twitch_closed = true;
                }
                Said::Down => out.down = true,
            },
            Some(Said::NoScope | Said::Relink) => {
                out.hint = Some(Hint::Twitch);
                out.twitch_closed = true;
            }
            Some(Said::Down) => out.down = true,
            None => {}
        }
    }
    let mut sets = None;
    if !helix || out.twitch_closed {
        match w.sets() {
            Some(Said::Ok(list)) => {
                // the login's subs are in: what is left unoffered (a room's follower emotes) is not worth a nag
                sets = Some(list);
                out.hint = None;
            }
            Some(Said::Down) => out.down = true,
            Some(Said::NoScope | Said::Relink) | None => {}
        }
    }
    match w.account(room) {
        Some(Said::Ok(v)) => {
            // the account answered: nothing is left to say about a twitch door that did not
            out.list = Some(joined([sets.take().unwrap_or_default(), from_account(&v)]));
            out.hint = None;
            out.down = false;
        }
        Some(Said::NoScope) => out.hint = out.hint.or(Some(Hint::Account)),
        Some(Said::Relink) => out.hint = out.hint.or(Some(Hint::Relink)),
        Some(Said::Down) => out.down = true,
        None => {}
    }
    if let Some(list) = sets {
        // no account answer to join: the sets stand for the room
        out.list = Some(list);
    }
    out
}

/// the account's answer to the subscriptions route, by its status.
pub(crate) fn account_said(r: Result<(u16, Value), String>) -> Said<Value> {
    let Ok((st, v)) = r else { return Said::Down };
    let code = v.get("error_code").and_then(Value::as_str);
    match st {
        200..=299 => Said::Ok(v),
        403 if code == Some("scope_missing") => Said::NoScope,
        409 if v.get("relink_required").and_then(Value::as_bool) == Some(true) => Said::Relink,
        _ => Said::Down,
    }
}

type Job = (String, bool);
type Answer = (String, Fetched);

struct Link {
    ask: Sender<Job>,
    answers: Receiver<Answer>,
    /// a test's end of the wire: the asks, and where it puts the answers. no test ever calls out.
    #[cfg(test)]
    wire: (Receiver<Job>, Sender<Answer>),
}

#[derive(Default)]
pub(crate) struct State {
    link: Option<Link>,
    /// the terminal's twitch login, when it has one
    twitch: Option<Arc<Source>>,
    /// no thread to ask with
    dead: bool,
    /// (room, answer's number, emotes), oldest first
    rooms: Vec<(String, u64, Arc<[Emote]>)>,
    /// room → (misses so far, not before)
    retry: HashMap<String, (u32, u64)>,
    asked: HashSet<String>,
    gen: u64,
    /// the emotes of several rooms at once (a merged tab), by the rooms and the answers they stand on
    unions: HashMap<String, (u64, Arc<[Emote]>)>,
    /// twitch said this login cannot be asked: no more asks of it
    closed: bool,
    hinted: bool,
    hint: Option<Hint>,
}

#[cfg(test)]
fn spawn(_: &Option<Arc<Source>>, _: Option<crate::hsauth::Client>) -> Option<Link> {
    let (ask, asks) = mpsc::channel::<Job>();
    let (tell, answers) = mpsc::channel();
    Some(Link {
        ask,
        answers,
        wire: (asks, tell),
    })
}

#[cfg(not(test))]
fn spawn(twitch: &Option<Arc<Source>>, hs: Option<crate::hsauth::Client>) -> Option<Link> {
    let wire = crate::subemotes_live::Live {
        twitch: twitch.clone(),
        hs,
        sets: Default::default(),
    };
    let (ask, asks) = mpsc::channel::<Job>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("subemotes".into())
        .spawn(move || {
            // ends when the app drops its end
            for (login, helix) in asks {
                let got = fetch(&wire, &login, helix);
                if tell.send((login, got)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

/// a name twitch can have as a login.
fn login_ok(s: &str) -> bool {
    (1..=25).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl State {
    pub(crate) fn with_twitch(twitch: Option<Arc<Source>>) -> State {
        State {
            twitch,
            ..State::default()
        }
    }

    /// the login changed (made in another terminal): what was asked and kept under the old one is not the
    /// new one's, and the thread that asked with it is let go.
    pub(crate) fn relogin(&mut self, twitch: Option<Arc<Source>>) {
        *self = State {
            twitch,
            gen: self.gen + 1,
            ..State::default()
        };
    }

    fn held(&self, room: &str) -> Option<&(String, u64, Arc<[Emote]>)> {
        self.rooms.iter().find(|r| r.0 == room)
    }

    /// should this room be asked for now: not known, not in flight, not backed off.
    fn want(&mut self, room: &str, now: u64) -> bool {
        if self.dead
            || !login_ok(room)
            || self.held(room).is_some()
            || self.asked.contains(room)
            || self.retry.get(room).is_some_and(|r| now < r.1)
        {
            return false;
        }
        self.asked.insert(room.to_string());
        true
    }

    fn send(&mut self, room: &str, hs: Option<crate::hsauth::Client>) {
        if self.link.is_none() {
            self.link = spawn(&self.twitch, hs);
        }
        let helix = self.twitch.is_some() && !self.closed;
        let sent = self
            .link
            .as_ref()
            .is_some_and(|l| l.ask.send((room.into(), helix)).is_ok());
        if !sent {
            self.link = None;
            self.dead = true;
            self.asked.remove(room);
        }
    }

    /// the answer for a room. true = the room's emotes changed.
    fn got(&mut self, room: &str, f: Fetched, now: u64) -> bool {
        self.asked.remove(room);
        if f.twitch_closed {
            self.closed = true;
        }
        if let Some(h) = f.hint {
            // said once per run, whichever room found it out
            if !self.hinted {
                self.hinted = true;
                self.hint = Some(h);
            }
        }
        match f.list {
            Some(list) => {
                self.retry.remove(room);
                self.keep(room, list);
                true
            }
            None if f.down => {
                let n = self.retry.get(room).map_or(0, |r| r.0) + 1;
                let wait = (RETRY_SECS << (n - 1).min(10)).min(RETRY_MAX_SECS);
                if self.retry.len() >= MAX_RETRY && !self.retry.contains_key(room) {
                    self.retry.clear();
                }
                self.retry.insert(room.to_string(), (n, now + wait));
                false
            }
            // nothing to offer and nothing to wait for: settled, and not asked again
            None => {
                self.keep(room, Vec::new());
                false
            }
        }
    }

    fn keep(&mut self, room: &str, list: Vec<Emote>) {
        self.gen += 1;
        self.rooms.retain(|r| r.0 != room);
        self.rooms.push((room.to_string(), self.gen, list.into()));
        if self.rooms.len() > MAX_ROOMS {
            self.rooms.remove(0);
        }
    }

    /// what is said about the login, once.
    fn take_hint(&mut self) -> Option<Hint> {
        self.hint.take()
    }

    /// the emotes for a tab's twitch rooms: one room's own list, or the rooms' lists joined (kept, so the
    /// same allocation comes back until an answer changes it).
    fn list_for(&mut self, rooms: &[String]) -> Option<Arc<[Emote]>> {
        if let [one] = rooms {
            return self.held(one).map(|r| r.2.clone());
        }
        let known: Vec<&(String, u64, Arc<[Emote]>)> =
            rooms.iter().filter_map(|r| self.held(r)).collect();
        if known.is_empty() {
            return None;
        }
        let key = known
            .iter()
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let gens: u64 = known.iter().map(|r| r.1).sum();
        if let Some((_, l)) = self.unions.get(&key).filter(|(g, _)| *g == gens) {
            return Some(l.clone());
        }
        let all: Vec<Vec<Emote>> = known.iter().map(|r| r.2.to_vec()).collect();
        let list: Arc<[Emote]> = joined(all).into();
        self.unions.insert(key, (gens, list.clone()));
        Some(list)
    }

    fn room_list(&self, room: &str) -> Option<Arc<[Emote]>> {
        self.held(&room.to_ascii_lowercase()).map(|r| r.2.clone())
    }

    /// the asks since the last look (a test's side of the wire).
    #[cfg(test)]
    pub(crate) fn asked(&self) -> Vec<Job> {
        self.link
            .as_ref()
            .map_or(Vec::new(), |l| l.wire.0.try_iter().collect())
    }

    /// the wire answers. it lands on the next `pump`.
    #[cfg(test)]
    pub(crate) fn answer(&mut self, room: &str, f: Fetched) {
        if self.link.is_none() {
            self.link = spawn(&self.twitch, None);
        }
        let l = self.link.as_ref().expect("a test link");
        l.wire
            .1
            .send((room.into(), f))
            .expect("the app holds its end");
    }
}

/// the twitch rooms of a tab, lowercase.
fn twitch_rooms(ch: &heatsync_core::Channel) -> Vec<String> {
    ch.subs()
        .filter(|(p, _)| *p == Platform::Twitch)
        .map(|(_, n)| n.to_ascii_lowercase())
        .collect()
}

/// once per tick: take what was answered, ask for the rooms open now, and hand each tab its emotes.
pub(crate) fn pump(app: &mut App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let now = crate::clock::now_secs();
    let got: Vec<Answer> = match &app.found.subs.link {
        Some(l) => l.answers.try_iter().collect(),
        None => Vec::new(),
    };
    for (room, f) in got {
        app.found.subs.got(&room, f, now);
    }
    if let Some(h) = app.found.subs.take_hint() {
        app.status = Some(h.words().into());
    }
    // no login of either kind: nothing is asked
    if app.found.subs.twitch.is_some() || app.hs.is_some() {
        for ch in &app.channels {
            for room in twitch_rooms(ch) {
                if app.found.subs.want(&room, now) {
                    app.found.subs.send(&room, app.hs.clone());
                }
            }
        }
    }
    for i in 0..app.channels.len() {
        let rooms = twitch_rooms(&app.channels[i]);
        if rooms.is_empty() {
            continue;
        }
        let Some(list) = app.found.subs.list_for(&rooms) else {
            continue;
        };
        if Arc::ptr_eq(app.emotes[i].native(), &list) {
            continue;
        }
        let subs = &app.found.subs;
        app.emotes[i].set_native(list, |p, n| {
            (p == Platform::Twitch).then(|| subs.room_list(n)).flatten()
        });
    }
}

#[cfg(test)]
#[path = "subemotes_tests.rs"]
mod tests;
