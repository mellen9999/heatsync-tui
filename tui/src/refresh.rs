//! keeping an open room's emote set current. the set is fetched once when a tab
//! opens; this re-reads it from heatsync.org (never from a third party) on a
//! reconnect, on a jittered timer while the tab is open, and on `/emotes refresh`.
//!
//! the rules that keep it safe:
//! - a refresh REPLACES the room's set (so a renamed or removed emote stops
//!   drawing under its old name); it is built whole and swapped in one step.
//! - a failed fetch keeps the last good set, and says "emotes may be stale" once
//!   per outage, never per retry.
//! - the server's ETag rides along (`If-None-Match`), so an unchanged set costs a
//!   header, not the body.
//! - nothing is fetched or kept for a room that is not open: entries are dropped
//!   the moment their tab closes, and one fetch runs per key at a time.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::stvlive::{Change, Delta};
use heatsync_core::Platform;

/// (platform, lowercased channel): the unit that is fetched.
pub type Key = (Platform, String);

/// how often an open room is re-read.
pub const PERIOD: Duration = Duration::from_secs(300);
/// ± this much of it, so many clients never move in step.
const JITTER: Duration = Duration::from_secs(60);
/// a failed refresh is retried sooner than a good one.
const RETRY: Duration = Duration::from_secs(90);
/// after a reconnect the refresh is spread over this, so a server restart
/// doesn't draw every client back at the same second.
const RECONNECT_SPREAD: Duration = Duration::from_secs(20);
/// a room read this recently is not re-read because the socket flapped.
const FLAP_GAP: Duration = Duration::from_secs(60);
/// the kick emotes remembered per room (see [`State::prove`]).
pub const LEARN_CAP: usize = 256;
/// a room an owner change pulls in is not read again sooner than this after its last read.
const OWNER_COOLDOWN: Duration = Duration::from_secs(10);
/// fetches in flight at once.
const MAX_INFLIGHT: usize = 4;
/// a live 7tv edit is laid over the room's read this long: heatsync's copy of a room's set is up to an
/// hour old (its CHANNEL_EMOTE_TTL_MS), and an edit on top of a copy that already has it changes nothing.
const LIVE_KEEP: Duration = Duration::from_secs(65 * 60);
/// live edits kept per room.
const LIVE_CAP: usize = 100;

pub fn key(platform: Platform, name: &str) -> Key {
    // a youtube room is named by its channel id, which is case-sensitive
    if platform == Platform::Youtube {
        return (platform, name.to_string());
    }
    (platform, name.to_ascii_lowercase())
}

/// what one fetch came back with.
#[derive(Debug)]
pub enum Outcome {
    /// a new body, and the validator to send next time.
    Changed(EmoteSet, Option<String>),
    /// a degraded answer already merged with what the room held (nothing the
    /// room had was dropped), and the providers served from a kept copy with
    /// when each was last fresh. it is used, and the room is retried soon.
    Partial(EmoteSet, Vec<(String, String)>),
    /// the server says what we hold is current.
    NotModified,
    /// no usable answer.
    Failed,
}

/// what applying one outcome means for the screen.
#[derive(Debug, PartialEq)]
pub struct Applied {
    pub key: Key,
    /// the room's set changed: rebuild the tabs that hold it.
    pub changed: bool,
    /// say "emotes may be stale" (first failure of an outage only).
    pub say_stale: bool,
    /// a hand-started refresh: its result is worth a line either way.
    pub manual: bool,
    pub failed: bool,
    /// providers the answer came from a kept copy for (with since-when), for
    /// the stale line; empty when unknown.
    pub stale: Vec<(String, String)>,
}

struct Entry {
    set: Option<EmoteSet>,
    etag: Option<String>,
    due: Instant,
    inflight: bool,
    stale_said: bool,
    manual: bool,
    /// when this room last answered well.
    fresh: Option<Instant>,
}

pub struct State {
    entries: HashMap<Key, Entry>,
    /// kick emotes this account itself used in a room (its own echo came back
    /// carrying the token), oldest first, by id. the only kick emotes a room
    /// set ever gains: another person's token is positional (it draws on its
    /// own line) and teaches nothing, so no chatter can remap a name or push
    /// these out.
    mine: HashMap<Key, Vec<Emote>>,
    /// the live 7tv edits heard for a room, oldest first, laid over its read (see [`LIVE_KEEP`]).
    live: HashMap<Key, Vec<(Instant, Delta)>>,
    tx: Sender<(Key, Outcome)>,
    rx: Receiver<(Key, Outcome)>,
    /// the socket dropped since the last time it was up.
    was_down: bool,
    seed: u64,
    /// the earliest the open rooms are looked at again (once a second is plenty).
    look: Instant,
    /// each open youtube tab's channel id, learned from the site.
    pub yt: crate::ytid::YtIds,
    /// the video each open youtube handle tab shows right now (lowercase name → video id).
    pub yt_video: HashMap<String, String>,
}

impl State {
    pub fn new() -> State {
        let (tx, rx) = channel();
        State {
            entries: HashMap::new(),
            mine: HashMap::new(),
            live: HashMap::new(),
            tx,
            rx,
            was_down: false,
            look: Instant::now(),
            yt: crate::ytid::YtIds::new(),
            yt_video: HashMap::new(),
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64 | 1),
        }
    }

    /// true at most once a second: the caller's cue to look at the open rooms.
    pub fn look(&mut self, now: Instant) -> bool {
        if now < self.look {
            return false;
        }
        self.look = now + Duration::from_secs(1);
        true
    }

    /// a small spread in `[0, max)`, from a xorshift (no rng dependency).
    fn spread(&mut self, max: Duration) -> Duration {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let ms = max.as_millis().max(1) as u64;
        Duration::from_millis(self.seed % ms)
    }

    /// the next due time for a good result: PERIOD ± JITTER.
    fn next_due(&mut self, now: Instant) -> Instant {
        now + PERIOD - JITTER + self.spread(JITTER * 2)
    }

    /// when a good answer is next due: the refresh period, jittered. other
    /// slow reads (your own inventory) keep this same cadence.
    pub fn period_from(&mut self, now: Instant) -> Instant {
        self.next_due(now)
    }

    /// the set last fetched for this key (the first fetch seeds it).
    pub fn set(&self, k: &Key) -> Option<&EmoteSet> {
        self.entries.get(k).and_then(|e| e.set.as_ref())
    }

    /// this account's own line in the room carried this kick emote: it is now
    /// the account's here, drawn and sent as kick's own token. capped, keyed by
    /// id (the one used longest ago goes first). true when the room's set
    /// changed, so its tabs should be rebuilt. anything not kick's, or with no
    /// numeric id, is refused.
    pub fn prove(&mut self, k: &Key, e: &Emote) -> bool {
        if e.provider != "kick" || e.id.is_empty() || !e.id.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let list = self.mine.entry(k.clone()).or_default();
        let mut new = true;
        if let Some(i) = list.iter().position(|x| x.id == e.id) {
            new = list[i].name != e.name;
            list.remove(i);
        }
        list.push(Emote {
            kind: Default::default(),
            ..e.clone()
        });
        if list.len() > LEARN_CAP {
            list.remove(0);
        }
        new
    }

    /// the room's set as last fetched plus this account's own kick emotes there.
    /// a kick emote only fills a name the set leaves open. this is also what a
    /// kick send may write as tokens.
    pub fn room_set(&self, k: &Key) -> EmoteSet {
        let mut out = self.live_set(k).unwrap_or_default();
        if let Some(l) = self.mine.get(k) {
            out.merge(EmoteSet::from_list(l.iter().cloned()));
        }
        out
    }

    /// the room's set as last fetched with the live 7tv edits heard since laid over it.
    fn live_set(&self, k: &Key) -> Option<EmoteSet> {
        let mut out = self.set(k)?.clone();
        for (_, d) in self.live.get(k).into_iter().flatten() {
            if let Some((next, _)) = out.stv_edited(d) {
                out = next;
            }
        }
        Some(out)
    }

    /// the open rooms' own 7tv set ids, once each, at most what the socket listens to.
    pub fn stv_sets(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .entries
            .values()
            .filter_map(|e| e.set.as_ref()?.stv().map(str::to_string))
            .collect();
        v.sort_unstable();
        v.dedup();
        v.truncate(crate::stv::MAX_SETS);
        v
    }

    /// a live edit of 7tv set `set`: kept for each open room that is that set, and what each room says
    /// of it. a room it changes nothing in (heard twice) says nothing and keeps nothing.
    pub fn stv_edit(&mut self, set: &str, d: &Delta, now: Instant) -> Vec<(Key, Vec<Change>)> {
        let keys: Vec<Key> = self
            .entries
            .iter()
            .filter(|(_, e)| e.set.as_ref().and_then(EmoteSet::stv) == Some(set))
            .map(|(k, _)| k.clone())
            .collect();
        let mut out = Vec::new();
        for k in keys {
            let Some((_, said)) = self.live_set(&k).and_then(|s| s.stv_edited(d)) else {
                continue;
            };
            let list = self.live.entry(k.clone()).or_default();
            list.retain(|(t, _)| now.duration_since(*t) < LIVE_KEEP);
            list.push((now, d.clone()));
            if list.len() > LIVE_CAP {
                list.remove(0);
            }
            out.push((k, said));
        }
        out
    }

    /// the first fetch of a room's set landed (from the open path). an empty
    /// set is a failed first fetch and is not kept as "good".
    pub fn seed(&mut self, k: Key, set: &EmoteSet, now: Instant) {
        if set.is_empty() {
            return;
        }
        let due = self.next_due(now);
        let e = self.entries.entry(k).or_insert(Entry {
            set: None,
            etag: None,
            due,
            inflight: false,
            stale_said: false,
            manual: false,
            fresh: None,
        });
        e.set = Some(set.clone());
        e.etag = None;
        e.fresh = Some(now);
    }

    /// the socket state: a reconnect after a drop refreshes everything open.
    /// true = the socket just came back after a drop.
    pub fn socket(&mut self, up: bool, now: Instant) -> bool {
        if !up {
            self.was_down = true;
        } else if self.was_down {
            self.was_down = false;
            self.force_all(now, true);
            return true;
        }
        false
    }

    /// make every open room due. `spread` staggers them (a reconnect); the hand
    /// refresh passes false.
    pub fn force_all(&mut self, now: Instant, spread: bool) {
        let keys: Vec<Key> = self.entries.keys().cloned().collect();
        for k in keys {
            let s = if spread {
                self.spread(RECONNECT_SPREAD)
            } else {
                Duration::ZERO
            };
            if let Some(e) = self.entries.get_mut(&k) {
                // a flapping socket must not turn into a request storm
                if spread && e.fresh.is_some_and(|t| now.duration_since(t) < FLAP_GAP) {
                    continue;
                }
                e.due = now + s;
            }
        }
    }

    /// `/emotes refresh`: these rooms, now, and tell me how it went. returns how
    /// many rooms will run — none means there is nothing to wait for.
    pub fn force(&mut self, keys: &[Key], now: Instant) -> usize {
        let mut armed = 0;
        for k in keys {
            if let Some(e) = self.entries.get_mut(k) {
                e.due = now;
                e.manual = true;
                armed += 1;
            }
        }
        armed
    }

    /// these rooms are read again `wait` from now, unless they are due sooner already: a burst of
    /// changes ends in one read. quiet (no "refreshed" word). returns how many rooms are known.
    pub fn soon(&mut self, keys: &[Key], now: Instant, wait: Duration) -> usize {
        let mut armed = 0;
        for k in keys {
            if let Some(e) = self.entries.get_mut(k) {
                // a room read within the cooldown waits it out: one trailing read keeps the last change
                let at = e
                    .fresh
                    .map_or(now + wait, |t| (now + wait).max(t + OWNER_COOLDOWN));
                e.due = e.due.min(at);
                armed += 1;
            }
        }
        armed
    }

    /// what to fetch now, given the rooms open right now. a room that is no
    /// longer open is forgotten (memory and requests both stop); a new one is
    /// registered with its first refresh a full period away. each returned key
    /// carries the validator to send, and is marked in flight.
    pub fn wanted(&mut self, open: &[Key], now: Instant) -> Vec<(Key, Option<String>)> {
        self.register(open, now);
        let mut busy = self.entries.values().filter(|e| e.inflight).count();
        let mut out = Vec::new();
        for k in open {
            if busy >= MAX_INFLIGHT {
                break;
            }
            if let Some(e) = self.entries.get_mut(k) {
                // a room whose first fetch failed has no set and no validator: it is
                // fetched like any other, and a good answer becomes its set.
                if !e.inflight && now >= e.due {
                    e.inflight = true;
                    busy += 1;
                    out.push((k.clone(), e.etag.clone()));
                }
            }
        }
        out
    }

    /// forget rooms that closed, note rooms that opened.
    pub fn register(&mut self, open: &[Key], now: Instant) {
        let open_set: HashSet<&Key> = open.iter().collect();
        self.entries.retain(|k, _| open_set.contains(k));
        self.live.retain(|k, _| open_set.contains(k));
        self.mine.retain(|k, _| open_set.contains(k));
        for k in open {
            if !self.entries.contains_key(k) {
                let due = self.next_due(now);
                self.entries.insert(
                    k.clone(),
                    Entry {
                        set: None,
                        etag: None,
                        due,
                        inflight: false,
                        stale_said: false,
                        manual: false,
                        fresh: None,
                    },
                );
            }
        }
    }

    /// run one fetch on its own thread; the answer comes back through [`State::drain`].
    pub fn spawn(
        &self,
        k: Key,
        etag: Option<String>,
        fetch: impl FnOnce(&Key, Option<&str>) -> Outcome + Send + 'static,
    ) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // a fetch that blows up is a failed one: the room must not stay marked in flight for good
            let o = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                fetch(&k, etag.as_deref())
            }))
            .unwrap_or(Outcome::Failed);
            let _ = tx.send((k, o));
        });
    }

    /// apply every finished fetch. a result for a room that closed meanwhile is
    /// dropped.
    pub fn drain(&mut self, now: Instant) -> Vec<Applied> {
        let mut done = Vec::new();
        while let Ok((k, o)) = self.rx.try_recv() {
            if let Some(a) = self.apply(k, o, now) {
                done.push(a);
            }
        }
        done
    }

    pub fn apply(&mut self, k: Key, o: Outcome, now: Instant) -> Option<Applied> {
        let next = self.next_due(now);
        let retry = now + RETRY + self.spread(RETRY / 3);
        let e = self.entries.get_mut(&k)?;
        e.inflight = false;
        let manual = std::mem::take(&mut e.manual);
        let mut stale = Vec::new();
        let (changed, failed, say_stale) = match o {
            // a degraded answer is used, never trusted as final: retry soon
            Outcome::Partial(set, kept) if !set.is_empty() => {
                e.set = Some(set);
                e.etag = None;
                e.due = retry;
                let say = !e.stale_said;
                e.stale_said = true;
                if say {
                    stale = kept;
                }
                (true, false, say)
            }
            // a real answer that holds no emotes is a room with none (a small channel), not an outage: only
            // an empty answer over a set already held is refused, so a half-answer never empties a room
            Outcome::Changed(set, etag)
                if !set.is_empty() || e.set.as_ref().is_none_or(EmoteSet::is_empty) =>
            {
                let same = set.is_empty() && e.set.as_ref().is_some_and(EmoteSet::is_empty);
                e.set = Some(set);
                e.fresh = Some(now);
                e.etag = etag;
                e.due = next;
                e.stale_said = false;
                (!same, false, false)
            }
            Outcome::NotModified => {
                e.fresh = Some(now);
                e.due = next;
                e.stale_said = false;
                (false, false, false)
            }
            // an empty body is as unusable as no body: keep what we have.
            Outcome::Changed(..) | Outcome::Partial(..) | Outcome::Failed => {
                e.due = retry;
                let say = !e.stale_said;
                e.stale_said = true;
                (false, true, say)
            }
        };
        Some(Applied {
            key: k,
            changed,
            say_stale,
            manual,
            failed,
            stale,
        })
    }
}

/// one tab's set from its sources' latest sets, then the globals. built whole,
/// so swapping it in replaces the old one in a single step.
pub fn rebuild(subs: &[Key], st: &State, globals: &EmoteSet) -> EmoteSet {
    let mut out = EmoteSet::new();
    for k in subs {
        out.merge(st.room_set(k));
    }
    out.merge(globals.clone());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::Emote;

    fn emote(name: &str, id: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://cdn.7tv.app/emote/{id}/2x.webp"),
            provider: "7tv".into(),
            id: id.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn set(names: &[(&str, &str)]) -> EmoteSet {
        EmoteSet::from_list(names.iter().map(|(n, i)| emote(n, i)))
    }

    fn k(n: &str) -> Key {
        key(Platform::Twitch, n)
    }

    fn seeded(n: &str, s: &EmoteSet) -> (State, Instant) {
        let mut st = State::new();
        let t0 = Instant::now();
        st.wanted(&[k(n)], t0);
        st.seed(k(n), s, t0);
        (st, t0)
    }

    #[test]
    fn a_failed_refresh_keeps_the_last_good_set_and_says_stale_once() {
        let (mut st, t0) = seeded("x_7", &set(&[("Old", "1")]));
        let a = st.apply(k("x_7"), Outcome::Failed, t0).unwrap();
        assert!(a.failed && a.say_stale && !a.changed);
        assert!(st.set(&k("x_7")).unwrap().get("Old").is_some());
        // the retry fails too: no second notice
        let b = st.apply(k("x_7"), Outcome::Failed, t0).unwrap();
        assert!(b.failed && !b.say_stale);
        assert!(st.set(&k("x_7")).unwrap().get("Old").is_some());
        // an empty answer is as bad as none
        let c = st
            .apply(k("x_7"), Outcome::Changed(EmoteSet::new(), None), t0)
            .unwrap();
        assert!(c.failed && !c.changed);
        assert!(st.set(&k("x_7")).unwrap().get("Old").is_some());
        // a good answer clears the outage; the next failure speaks again
        st.apply(k("x_7"), Outcome::NotModified, t0).unwrap();
        assert!(st.apply(k("x_7"), Outcome::Failed, t0).unwrap().say_stale);
    }

    // heatsync answered 200 with no emotes (a small channel with no 7tv, bttv, ffz or heatsync set): that is
    // the room's truth, not "can't reach heatsync" (found 12-29: the stale line fired on a healthy answer)
    #[test]
    fn a_room_with_no_emotes_is_an_answer_not_an_outage() {
        let mut st = State::new();
        let t0 = Instant::now();
        st.wanted(&[k("tiny_1")], t0);
        let a = st
            .apply(
                k("tiny_1"),
                Outcome::Changed(EmoteSet::new(), Some("W/\"e\"".into())),
                t0,
            )
            .unwrap();
        assert!(!a.failed && !a.say_stale && a.changed);
        assert!(st.set(&k("tiny_1")).is_some_and(EmoteSet::is_empty));
        // read again: the same empty answer is no news and no outage, and it keeps its validator
        let b = st
            .apply(
                k("tiny_1"),
                Outcome::Changed(EmoteSet::new(), Some("W/\"e\"".into())),
                t0,
            )
            .unwrap();
        assert!(!b.failed && !b.say_stale && !b.changed);
        st.force(&[k("tiny_1")], t0);
        assert_eq!(
            st.wanted(&[k("tiny_1")], t0),
            vec![(k("tiny_1"), Some("W/\"e\"".into()))]
        );
        // the room gains an emote: it lands
        let c = st
            .apply(
                k("tiny_1"),
                Outcome::Changed(set(&[("New", "9")]), None),
                t0,
            )
            .unwrap();
        assert!(c.changed && !c.failed);
        // and an empty answer over a held set is still refused (see the stale test above)
        let d = st
            .apply(k("tiny_1"), Outcome::Changed(EmoteSet::new(), None), t0)
            .unwrap();
        assert!(d.failed && !d.changed && d.say_stale);
        assert!(st.set(&k("tiny_1")).unwrap().get("New").is_some());
    }

    #[test]
    fn a_partial_answer_is_used_retried_soon_and_says_so_once() {
        let (mut st, t0) = seeded("x_7", &set(&[("Old", "1")]));
        let kept = vec![("7tv".to_string(), "2026-11-22T10:00:00Z".to_string())];
        let a = st
            .apply(
                k("x_7"),
                Outcome::Partial(set(&[("Old", "1"), ("New", "2")]), kept.clone()),
                t0,
            )
            .unwrap();
        assert!(a.changed && !a.failed && a.say_stale && a.stale == kept);
        assert!(st.set(&k("x_7")).unwrap().get("New").is_some());
        // due again within the retry, not a full period
        assert_eq!(st.wanted(&[k("x_7")], t0 + RETRY * 2).len(), 1);
        // the next partial answer does not say it again
        let b = st
            .apply(k("x_7"), Outcome::Partial(set(&[("Old", "1")]), kept), t0)
            .unwrap();
        assert!(!b.say_stale && b.stale.is_empty());
        // a good answer ends the outage
        st.apply(k("x_7"), Outcome::NotModified, t0).unwrap();
        let c = st
            .apply(k("x_7"), Outcome::Partial(set(&[("Old", "1")]), vec![]), t0)
            .unwrap();
        assert!(c.say_stale);
    }

    #[test]
    fn a_renamed_emote_stops_drawing_under_its_old_name() {
        let (mut st, t0) = seeded("x_7", &set(&[("OldName", "1"), ("Keep", "2")]));
        let globals = EmoteSet::new();
        assert!(rebuild(&[k("x_7")], &st, &globals).get("OldName").is_some());
        let fresh = set(&[("NewName", "1"), ("Keep", "2")]);
        let a = st
            .apply(
                k("x_7"),
                Outcome::Changed(fresh, Some("W/\"v2\"".into())),
                t0,
            )
            .unwrap();
        assert!(a.changed);
        let after = rebuild(&[k("x_7")], &st, &globals);
        assert!(after.get("OldName").is_none());
        assert_eq!(after.get("NewName").unwrap().id, "1");
        assert!(after.get("Keep").is_some());
    }

    #[test]
    fn the_validator_is_sent_back_and_not_modified_changes_nothing() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        st.force(&[k("x_7")], t0);
        let w = st.wanted(&[k("x_7")], t0);
        assert_eq!(w, vec![(k("x_7"), None)]);
        st.apply(
            k("x_7"),
            Outcome::Changed(set(&[("A", "1")]), Some("W/\"x\"".into())),
            t0,
        );
        st.force(&[k("x_7")], t0);
        assert_eq!(
            st.wanted(&[k("x_7")], t0),
            vec![(k("x_7"), Some("W/\"x\"".into()))]
        );
        let a = st.apply(k("x_7"), Outcome::NotModified, t0).unwrap();
        assert!(!a.changed && !a.failed && !a.say_stale);
        assert!(st.set(&k("x_7")).unwrap().get("A").is_some());
    }

    #[test]
    fn nothing_is_fetched_or_kept_while_no_room_is_open() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        st.force_all(t0, false);
        // the tab closed: no request, and the entry is gone
        assert!(st.wanted(&[], t0 + PERIOD * 2).is_empty());
        assert!(st.set(&k("x_7")).is_none());
        // a late answer for a closed room is dropped
        assert!(st
            .apply(k("x_7"), Outcome::Changed(set(&[("B", "2")]), None), t0)
            .is_none());
    }

    #[test]
    fn a_room_is_not_fetched_before_its_period_and_never_twice_at_once() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        assert!(st
            .wanted(&[k("x_7")], t0 + Duration::from_secs(10))
            .is_empty());
        let later = t0 + PERIOD + JITTER + Duration::from_secs(1);
        assert_eq!(st.wanted(&[k("x_7")], later).len(), 1);
        // in flight: asking again fetches nothing
        assert!(st.wanted(&[k("x_7")], later).is_empty());
    }

    #[test]
    fn soon_pulls_a_room_in_and_never_pushes_one_back() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        let t0 = t0 + Duration::from_secs(20); // past the cooldown
        assert!(st
            .wanted(&[k("x_7")], t0 + Duration::from_secs(5))
            .is_empty());
        assert_eq!(
            st.soon(&[k("x_7"), k("nowhere")], t0, Duration::from_secs(2)),
            1
        );
        assert!(
            st.wanted(&[k("x_7")], t0 + Duration::from_secs(1))
                .is_empty(),
            "settling"
        );
        // changes that keep coming do not push the read out
        st.soon(
            &[k("x_7")],
            t0 + Duration::from_secs(1),
            Duration::from_secs(2),
        );
        assert_eq!(st.wanted(&[k("x_7")], t0 + Duration::from_secs(3)).len(), 1);
        // a room already due sooner keeps its time
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        let t0 = t0 + Duration::from_secs(20); // past the cooldown
        st.force(&[k("x_7")], t0);
        st.soon(&[k("x_7")], t0, Duration::from_secs(60));
        assert_eq!(st.wanted(&[k("x_7")], t0).len(), 1);
    }

    #[test]
    fn a_stream_of_owner_changes_reads_once_now_and_once_trailing() {
        let mut st = State::new();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        st.register(&[k("x_7")], t0);
        let mut reads = 0;
        for s in 0..=40u64 {
            // a frame every second for the first 4 seconds
            if s < 5 {
                st.soon(&[k("x_7")], at(s), Duration::from_secs(2));
            }
            for (key, _) in st.wanted(&[k("x_7")], at(s)) {
                reads += 1;
                st.apply(key, Outcome::Changed(set(&[("A", "1")]), None), at(s));
            }
        }
        assert_eq!(reads, 2, "one read now, one trailing");
    }

    #[test]
    fn the_timer_is_jittered_within_bounds() {
        let mut st = State::new();
        let t0 = Instant::now();
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let d = st.next_due(t0) - t0;
            assert!(d >= PERIOD - JITTER && d < PERIOD + JITTER, "{d:?}");
            seen.insert(d.as_millis());
        }
        assert!(seen.len() > 100, "not spread: {}", seen.len());
    }

    #[test]
    fn a_reconnect_refreshes_everything_open_once_spread_out() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        // first connect, and a connect that never followed a drop: nothing
        let t1 = t0 + FLAP_GAP * 2;
        assert!(!st.socket(true, t1));
        assert!(st.wanted(&[k("x_7")], t1).is_empty());
        st.socket(false, t1);
        assert!(st.socket(true, t1), "back after a drop is a reconnect");
        assert!(st.wanted(&[k("x_7")], t1 + RECONNECT_SPREAD).len() == 1);
        // a second up without a drop in between does it again? no
        st.apply(k("x_7"), Outcome::NotModified, t1);
        assert!(!st.socket(true, t1));
        assert!(st.wanted(&[k("x_7")], t1 + RECONNECT_SPREAD).is_empty());
    }

    #[test]
    fn a_room_whose_first_fetch_failed_is_fetched_on_the_timer_and_on_force() {
        let mut st = State::new();
        let t0 = Instant::now();
        st.wanted(&[k("new")], t0);
        // the failed first fetch seeded nothing
        st.seed(k("new"), &EmoteSet::new(), t0);
        assert!(st.set(&k("new")).is_none());
        // the timer picks it up, with no validator to send
        let later = t0 + PERIOD + JITTER + Duration::from_secs(1);
        assert_eq!(st.wanted(&[k("new")], later), vec![(k("new"), None)]);
        // and a good answer becomes its set
        let a = st
            .apply(k("new"), Outcome::Changed(set(&[("A", "1")]), None), later)
            .unwrap();
        assert!(a.changed);
        assert!(st.set(&k("new")).unwrap().get("A").is_some());
        // a hand refresh of a room with no set runs too
        let mut st = State::new();
        st.wanted(&[k("new")], t0);
        assert_eq!(st.force(&[k("new")], t0), 1);
        assert_eq!(st.wanted(&[k("new")], t0).len(), 1);
    }

    #[test]
    fn a_hand_refresh_with_no_room_to_run_says_so_instead_of_waiting() {
        let mut st = State::new();
        assert_eq!(st.force(&[k("nowhere")], Instant::now()), 0);
    }

    #[test]
    fn a_socket_that_flaps_does_not_refetch_a_room_read_a_moment_ago() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        for _ in 0..3 {
            st.socket(false, t0);
            st.socket(true, t0 + Duration::from_secs(5));
        }
        assert!(st
            .wanted(&[k("x_7")], t0 + Duration::from_secs(5) + RECONNECT_SPREAD)
            .is_empty());
    }

    fn kick(name: &str, id: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://files.kick.com/emotes/{id}/fullsize"),
            provider: "kick".into(),
            id: id.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    #[test]
    fn my_kick_emotes_are_capped_stable_by_id_and_only_for_open_rooms() {
        let mut st = State::new();
        let t0 = Instant::now();
        let r = key(Platform::Kick, "room");
        st.wanted(std::slice::from_ref(&r), t0);
        // new → true; the same again → false (recency only)
        assert!(st.prove(&r, &kick("A", "1")));
        assert!(!st.prove(&r, &kick("A", "1")));
        // the same id under a new name renames it; a new id is another emote
        assert!(st.prove(&r, &kick("A2", "1")));
        assert!(st.room_set(&r).get("A").is_none() && st.room_set(&r).get("A2").is_some());
        assert!(st.prove(&r, &kick("A", "2")));
        // a bad one is refused: not kick's, or no numeric id
        let mut seven = kick("S", "9");
        seven.provider = "7tv".into();
        assert!(!st.prove(&r, &seven));
        assert!(!st.prove(&r, &kick("T", "")));
        assert!(!st.prove(&r, &kick("T", "12x")));
        // the cap drops the one used longest ago, never by hash order
        for i in 0..LEARN_CAP + 10 {
            st.prove(&r, &kick(&format!("e{i}"), &(1000 + i).to_string()));
        }
        let set = st.room_set(&r);
        assert!(set.get("A").is_none() && set.get("e0").is_none());
        assert!(set.get(&format!("e{}", LEARN_CAP + 9)).is_some());
        assert_eq!(set.len(), LEARN_CAP);
        // closing the room forgets them
        st.register(&[], t0);
        assert!(st.room_set(&r).is_empty());
    }

    #[test]
    fn my_kick_emote_never_outranks_what_the_room_set_says() {
        let mut st = State::new();
        let t0 = Instant::now();
        let r = key(Platform::Kick, "room");
        st.wanted(std::slice::from_ref(&r), t0);
        st.seed(r.clone(), &set(&[("KEKW", "7")]), t0);
        st.prove(&r, &kick("KEKW", "37226"));
        st.prove(&r, &kick("Only", "5"));
        let s = rebuild(&[r], &st, &EmoteSet::new());
        assert_eq!(s.get("KEKW").unwrap().provider, "7tv");
        assert_eq!(s.get("Only").unwrap().provider, "kick");
    }

    #[test]
    fn at_most_a_few_fetches_run_at_once() {
        let mut st = State::new();
        let t0 = Instant::now();
        let keys: Vec<Key> = (0..10).map(|i| k(&format!("c{i}"))).collect();
        st.wanted(&keys, t0);
        for key in &keys {
            st.seed(key.clone(), &set(&[("A", "1")]), t0);
        }
        st.force_all(t0, false);
        assert_eq!(st.wanted(&keys, t0).len(), MAX_INFLIGHT);
    }

    #[test]
    fn a_merged_tab_pools_its_sources_and_channel_beats_global() {
        let mut st = State::new();
        let t0 = Instant::now();
        let (a, b) = (k("a"), key(Platform::Kick, "b"));
        st.wanted(&[a.clone(), b.clone()], t0);
        st.seed(a.clone(), &set(&[("OnlyA", "1"), ("Both", "2")]), t0);
        st.seed(b.clone(), &set(&[("OnlyB", "3"), ("Both", "4")]), t0);
        let mut g = set(&[("Both", "9"), ("Glob", "8")]);
        g.mark_global();
        let out = rebuild(&[a, b], &st, &g);
        assert_eq!(out.get("Both").unwrap().id, "2");
        for n in ["OnlyA", "OnlyB", "Glob"] {
            assert!(out.get(n).is_some(), "{n}");
        }
    }

    #[test]
    fn a_spawned_fetch_lands_through_drain_with_no_network() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        st.force(&[k("x_7")], t0);
        let w = st.wanted(&[k("x_7")], t0);
        let (key, etag) = w.into_iter().next().unwrap();
        st.spawn(key, etag, |_, _| Outcome::Changed(set(&[("B", "2")]), None));
        let mut got = Vec::new();
        for _ in 0..200 {
            got = st.drain(t0);
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got.len(), 1);
        assert!(got[0].changed && got[0].manual);
        assert!(st.set(&k("x_7")).unwrap().get("B").is_some());
    }

    #[test]
    fn a_fetch_that_panics_is_a_failed_one_and_the_room_is_asked_again() {
        let (mut st, t0) = seeded("x_7", &set(&[("A", "1")]));
        st.force(&[k("x_7")], t0);
        let (key, etag) = st.wanted(&[k("x_7")], t0).into_iter().next().unwrap();
        st.spawn(key, etag, |_, _| panic!("a fetch blew up"));
        for _ in 0..200 {
            st.drain(t0);
            if st.wanted(&[k("x_7")], t0 + Duration::from_secs(3600)).len() == 1 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the room stayed in flight after its fetch panicked");
    }

    #[test]
    fn look_fires_at_most_once_a_second() {
        let mut st = State::new();
        let t0 = Instant::now();
        assert!(st.look(t0));
        assert!(!st.look(t0 + Duration::from_millis(500)));
        assert!(st.look(t0 + Duration::from_millis(1100)));
    }

    #[test]
    fn keys_ignore_case() {
        assert_eq!(key(Platform::Twitch, "X_7"), key(Platform::Twitch, "x_7"));
    }
}
