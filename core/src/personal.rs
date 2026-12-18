//! 7tv personal emotes: the sets 7tv says a chatter owns (a subscriber's own
//! set, or an event set they were given), kept per OWNER's twitch id. the
//! same privacy rule as a heatsync inventory: a personal emote draws only on a
//! line THAT chatter sent, never on anyone else's, and never in completion or
//! the picker. its only input is 7tv's entitlements ([`crate::entitle`]); a
//! search or a catalog never reaches this store. no i/o here: the face feeds
//! [`Ev`]s in and reads the sets to fetch from [`Personal::take_wanted`].
//!
//! bounded in every direction, because the terminal runs on small boxes: at
//! most [`MAX_USERS`] owners (least recently seen out first), [`MAX_SETS`]
//! sets, [`MAX_EMOTES`] emotes across all of them (about half a megabyte).
//! memory only: nothing is written to disk.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::emote::Emote;

/// owners kept, the one seen longest ago out first (a busy channel shows a few
/// hundred chatters a minute, and a real personal set is a handful of emotes).
pub const MAX_USERS: usize = 500;
pub const MAX_SETS: usize = 750;
/// every emote of every set held: about 200 bytes each.
pub const MAX_EMOTES: usize = 2500;
/// sets one owner can have (their own and the event sets they were given).
pub const MAX_USER_SETS: usize = 6;
/// refs one line can take from a sender's sets, like any line's own refs.
const MAX_LINE_REFS: usize = 64;
/// words of a line looked at.
const MAX_LINE_WORDS: usize = 400;
/// a set heard about again after this is read again; one that failed waits
/// [`RETRY`] to be asked again.
const TTL: Duration = Duration::from_secs(6 * 3600);
const RETRY: Duration = Duration::from_secs(60);

/// how long ago `t` was. tests age a stamp by adding to the clock instead of
/// stamping in the past: an instant before boot can't exist on windows.
#[cfg(not(test))]
fn since(t: Instant) -> Duration {
    t.elapsed()
}
#[cfg(test)]
thread_local! {
    static SKEW: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}
#[cfg(test)]
fn since(t: Instant) -> Duration {
    t.elapsed() + SKEW.with(|s| s.get())
}

/// what the net side tells us, already parsed and bounded by [`crate::entitle`].
#[derive(Debug)]
pub enum Ev {
    /// these twitch accounts own this set.
    Grant { users: Vec<u64>, set: Box<str> },
    /// ... no longer do.
    Revoke { users: Vec<u64>, set: Box<str> },
    /// a set read whole.
    Set(Box<str>, Vec<Emote>),
    /// we were deaf for a while: every set may have moved on.
    Stale,
}

enum Ask {
    /// no content, or content that is due a read.
    Need,
    Asked(Instant),
    Have(Instant),
}

struct Entry {
    emotes: Option<HashMap<String, Emote>>,
    /// owners that have it.
    refs: u32,
    ask: Ask,
}

struct User {
    sets: Vec<Box<str>>,
    seen: u64,
}

#[derive(Default)]
pub struct Personal {
    on: bool,
    users: HashMap<u64, User>,
    sets: HashMap<Box<str>, Entry>,
    total: usize,
    clock: u64,
    wanted: Vec<Box<str>>,
}

fn same(a: &HashMap<String, Emote>, b: &HashMap<String, Emote>) -> bool {
    a.len() == b.len()
        && a.iter().all(|(k, x)| {
            b.get(k)
                .is_some_and(|y| x.url == y.url && x.zero_width == y.zero_width)
        })
}

impl Personal {
    pub fn new(on: bool) -> Personal {
        Personal {
            on,
            ..Default::default()
        }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// the switch. off holds nothing and shows nothing; on starts empty.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
        if !on {
            *self = Self::default();
        }
    }

    /// owners held.
    pub fn owners(&self) -> usize {
        self.users.len()
    }

    /// emotes held across every set.
    pub fn held(&self) -> usize {
        self.total
    }

    /// `word` as `user` owns it, for a line they sent. the owner is the only
    /// key: nobody else's line asks this. a set with no content yet (or whose
    /// last ask went unanswered) is queued to be read ([`Personal::take_wanted`]);
    /// one that has content is never re-read from here — it is read again only
    /// when its owner is announced again after its time.
    pub fn lookup(&mut self, user: u64, word: &str) -> Option<&Emote> {
        let Self {
            on,
            users,
            sets,
            clock,
            wanted,
            ..
        } = self;
        if !*on {
            return None;
        }
        let u = users.get_mut(&user)?;
        *clock += 1;
        u.seen = *clock;
        for id in &u.sets {
            let Some(e) = sets.get_mut(id) else { continue };
            let due = match e.ask {
                Ask::Have(_) => false,
                Ask::Need => true,
                Ask::Asked(t) => since(t) > RETRY,
            };
            if due {
                e.ask = Ask::Asked(Instant::now());
                wanted.push(id.clone());
            }
        }
        let sets: &HashMap<Box<str>, Entry> = sets;
        u.sets
            .iter()
            .find_map(|id| sets.get(id)?.emotes.as_ref()?.get(word))
    }

    /// the same without asking for anything or marking the owner seen.
    pub fn peek(&self, user: u64, word: &str) -> Option<&Emote> {
        if !self.on {
            return None;
        }
        self.users
            .get(&user)?
            .sets
            .iter()
            .find_map(|id| self.sets.get(id)?.emotes.as_ref()?.get(word))
    }

    /// the personal emotes a line `user` sent draws: each emote word once, and
    /// a `Name0` word reads as `Name` (7tv's overlay habit), like the law's
    /// own reading. `ask` = this is a fresh line, so a missing set is queued to
    /// be read; false = a re-scan of a line already on screen, which asks
    /// nothing and does not count as the owner speaking again.
    pub fn line_refs(&mut self, user: u64, text: &str, ask: bool) -> Vec<Emote> {
        if !self.on || !self.users.contains_key(&user) {
            return Vec::new();
        }
        let mut out: Vec<Emote> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for word in text.split_whitespace().take(MAX_LINE_WORDS) {
            if out.len() >= MAX_LINE_REFS {
                break;
            }
            let bare = word.strip_suffix('0').filter(|b| !b.is_empty());
            for w in std::iter::once(word).chain(bare) {
                if !seen.insert(w) {
                    continue;
                }
                let hit = if ask {
                    self.lookup(user, w)
                } else {
                    self.peek(user, w)
                };
                if let Some(e) = hit {
                    let mut e = e.clone();
                    e.kind = crate::emote::RefKind::Personal;
                    out.push(e);
                }
            }
        }
        if ask {
            // a line with no emote word still tells us the owner is here
            self.lookup(user, "");
        }
        out
    }

    /// sets to read now, each once.
    pub fn take_wanted(&mut self) -> Vec<Box<str>> {
        let mut v = std::mem::take(&mut self.wanted);
        v.sort_unstable();
        v.dedup();
        v
    }

    /// an event from the net side. returns the owners whose lines may now draw
    /// differently.
    pub fn apply(&mut self, ev: Ev) -> Vec<u64> {
        if !self.on {
            return Vec::new();
        }
        match ev {
            Ev::Grant { users, set } => self.grant(&users, &set),
            Ev::Revoke { users, set } => self.revoke(&users, &set),
            Ev::Set(set, emotes) => self.fill(&set, emotes),
            Ev::Stale => {
                for e in self.sets.values_mut() {
                    if matches!(e.ask, Ask::Have(_)) {
                        e.ask = Ask::Need;
                    }
                }
                Vec::new()
            }
        }
    }

    fn grant(&mut self, users: &[u64], set: &str) -> Vec<u64> {
        let mut touched = Vec::new();
        for &id in users.iter().take(crate::entitle::MAX_OWNERS) {
            self.clock += 1;
            let u = self.users.entry(id).or_insert(User {
                sets: Vec::new(),
                seen: 0,
            });
            u.seen = self.clock;
            if u.sets.iter().any(|s| &**s == set) {
                continue;
            }
            let dropped = (u.sets.len() >= MAX_USER_SETS).then(|| u.sets.remove(0));
            u.sets.push(set.into());
            self.sets
                .entry(set.into())
                .or_insert(Entry {
                    emotes: None,
                    refs: 0,
                    ask: Ask::Need,
                })
                .refs += 1;
            if let Some(old) = dropped {
                self.unref(&old);
            }
            touched.push(id);
        }
        // heard again after its time: read again (what it held keeps drawing meanwhile)
        if let Some(e) = self.sets.get_mut(set) {
            if matches!(e.ask, Ask::Have(t) if since(t) > TTL) {
                e.ask = Ask::Need;
            }
        }
        self.trim();
        // lines have nothing new to show until the set has something in it
        let filled = self
            .sets
            .get(set)
            .and_then(|e| e.emotes.as_ref())
            .is_some_and(|s| !s.is_empty());
        if filled {
            touched
        } else {
            Vec::new()
        }
    }

    fn revoke(&mut self, users: &[u64], set: &str) -> Vec<u64> {
        let mut touched = Vec::new();
        for &id in users.iter().take(crate::entitle::MAX_OWNERS) {
            let Some(u) = self.users.get_mut(&id) else {
                continue;
            };
            let Some(at) = u.sets.iter().position(|s| &**s == set) else {
                continue;
            };
            u.sets.remove(at);
            if u.sets.is_empty() {
                self.users.remove(&id);
            }
            self.unref(set);
            touched.push(id);
        }
        touched
    }

    fn fill(&mut self, set: &str, emotes: Vec<Emote>) -> Vec<u64> {
        // a set nobody here owns (an answer that came late, or one we never asked for) is not kept
        let Some(e) = self.sets.get_mut(set) else {
            return Vec::new();
        };
        let emotes: HashMap<String, Emote> = emotes
            .into_iter()
            .take(crate::entitle::MAX_SET_EMOTES)
            .map(|e| (e.name.clone(), e))
            .collect();
        e.ask = Ask::Have(Instant::now());
        let unchanged = e.emotes.as_ref().is_some_and(|old| same(old, &emotes));
        let now = emotes.len();
        let old = e.emotes.replace(emotes).map_or(0, |s| s.len());
        self.total = self.total - old + now;
        self.trim();
        if unchanged {
            Vec::new()
        } else {
            self.owners_of(set)
        }
    }

    fn owners_of(&self, set: &str) -> Vec<u64> {
        self.users
            .iter()
            .filter(|(_, u)| u.sets.iter().any(|s| &**s == set))
            .map(|(&id, _)| id)
            .collect()
    }

    fn unref(&mut self, set: &str) {
        let Some(e) = self.sets.get_mut(set) else {
            return;
        };
        e.refs = e.refs.saturating_sub(1);
        if e.refs == 0 {
            self.total -= e.emotes.as_ref().map_or(0, HashMap::len);
            self.sets.remove(set);
        }
    }

    /// back under every bound, the owner seen longest ago first.
    fn trim(&mut self) {
        while self.users.len() > MAX_USERS || self.sets.len() > MAX_SETS || self.total > MAX_EMOTES
        {
            let Some(lru) = self
                .users
                .iter()
                .min_by_key(|(_, u)| u.seen)
                .map(|(&id, _)| id)
            else {
                break;
            };
            if let Some(u) = self.users.remove(&lru) {
                u.sets.iter().for_each(|s| self.unref(s));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::{msg_ref, RefKind};

    fn emote(name: &str) -> Emote {
        let mut e = msg_ref(
            name,
            &format!("https://cdn.7tv.app/emote/id{name}/1x.webp"),
            "7tv",
            false,
        )
        .unwrap();
        e.kind = RefKind::Pick;
        e
    }

    fn set(names: &[&str]) -> Vec<Emote> {
        names.iter().map(|n| emote(n)).collect()
    }

    fn grant(users: &[u64], set: &str) -> Ev {
        Ev::Grant {
            users: users.to_vec(),
            set: set.into(),
        }
    }

    fn world(on: bool) -> Personal {
        SKEW.with(|s| s.set(Duration::ZERO));
        Personal::new(on)
    }

    fn url(p: &mut Personal, user: u64, word: &str) -> Option<String> {
        p.lookup(user, word).map(|e| e.url.clone())
    }

    #[test]
    fn a_set_is_its_owners_and_nobodys_else() {
        let mut p = world(true);
        p.apply(grant(&[5], "S1"));
        p.apply(Ev::Set("S1".into(), set(&["DonkMonk"])));
        assert_eq!(
            url(&mut p, 5, "DonkMonk").as_deref(),
            Some("https://cdn.7tv.app/emote/idDonkMonk/1x.webp")
        );
        assert!(url(&mut p, 6, "DonkMonk").is_none(), "another sender");
        assert!(url(&mut p, 5, "donkmonk").is_none(), "exact case");
        assert!(p.peek(6, "DonkMonk").is_none());
        assert!(p.line_refs(6, "DonkMonk", true).is_empty());
        assert_eq!(p.line_refs(5, "DonkMonk", true).len(), 1);
    }

    #[test]
    fn off_holds_and_shows_nothing_and_on_again_starts_empty() {
        let mut p = world(false);
        assert!(p.apply(grant(&[5], "S1")).is_empty());
        p.apply(Ev::Set("S1".into(), set(&["Kek"])));
        assert!(url(&mut p, 5, "Kek").is_none() && p.peek(5, "Kek").is_none());
        assert!(p.owners() == 0 && p.held() == 0);
        p.set_on(true);
        p.apply(grant(&[5], "S1"));
        p.apply(Ev::Set("S1".into(), set(&["Kek"])));
        assert!(url(&mut p, 5, "Kek").is_some());
        p.set_on(false);
        p.set_on(true);
        assert!(url(&mut p, 5, "Kek").is_none() && p.held() == 0);
    }

    #[test]
    fn a_set_is_read_when_missing_and_again_after_a_failure() {
        let mut p = world(true);
        p.apply(grant(&[5], "S1"));
        assert!(
            p.take_wanted().is_empty(),
            "nothing asked until a line of theirs is drawn"
        );
        p.lookup(5, "x");
        p.lookup(5, "y");
        assert_eq!(
            p.take_wanted(),
            [Box::<str>::from("S1")],
            "once, however many words"
        );
        p.lookup(5, "z");
        assert!(p.take_wanted().is_empty(), "in flight");
        // no answer: asked again after the wait, not before
        SKEW.with(|s| s.set(RETRY + Duration::from_secs(1)));
        p.lookup(5, "z");
        assert_eq!(p.take_wanted().len(), 1);
        // answered: not asked again
        p.apply(Ev::Set("S1".into(), set(&["Kek"])));
        p.lookup(5, "z");
        assert!(p.take_wanted().is_empty());
        // a reconnect makes every set due; what it held keeps drawing meanwhile
        p.apply(Ev::Stale);
        assert!(url(&mut p, 5, "Kek").is_some());
        assert_eq!(p.take_wanted().len(), 1);
    }

    #[test]
    fn a_set_heard_again_after_its_time_is_read_again() {
        let mut p = world(true);
        p.apply(grant(&[5], "S1"));
        p.apply(Ev::Set("S1".into(), set(&["Kek"])));
        p.apply(grant(&[5], "S1"));
        p.lookup(5, "x");
        assert!(p.take_wanted().is_empty(), "fresh: nothing to read");
        SKEW.with(|s| s.set(TTL + Duration::from_secs(1)));
        p.apply(grant(&[5], "S1"));
        p.lookup(5, "x");
        assert_eq!(p.take_wanted().len(), 1);
        assert!(
            url(&mut p, 5, "Kek").is_some(),
            "still draws while it is re-read"
        );
    }

    #[test]
    fn lines_repaint_only_when_there_is_something_new_to_show() {
        let mut p = world(true);
        assert!(p.apply(grant(&[5], "S1")).is_empty(), "no content yet");
        assert_eq!(p.apply(Ev::Set("S1".into(), set(&["Kek"]))), [5]);
        assert!(
            p.apply(Ev::Set("S1".into(), set(&["Kek"]))).is_empty(),
            "unchanged"
        );
        assert_eq!(p.apply(Ev::Set("S1".into(), set(&["Kek", "Pog"]))), [5]);
        // a set nobody here owns is not kept
        assert!(p.apply(Ev::Set("NOPE".into(), set(&["Kek"]))).is_empty());
        assert_eq!(p.held(), 2);
    }

    #[test]
    fn revoking_takes_the_set_back_and_frees_it() {
        let mut p = world(true);
        p.apply(grant(&[5, 6], "S1"));
        p.apply(Ev::Set("S1".into(), set(&["Kek"])));
        let r = Ev::Revoke {
            users: vec![5],
            set: "S1".into(),
        };
        assert_eq!(p.apply(r), [5]);
        assert!(p.peek(5, "Kek").is_none() && p.peek(6, "Kek").is_some());
        let r = Ev::Revoke {
            users: vec![6],
            set: "S1".into(),
        };
        p.apply(r);
        assert!(
            p.owners() == 0 && p.held() == 0,
            "the last owner frees the set"
        );
    }

    #[test]
    fn a_line_takes_only_its_own_emote_words_once() {
        let mut p = world(true);
        p.apply(grant(&[5], "S1"));
        p.apply(Ev::Set("S1".into(), set(&["Kek", "Pog"])));
        let names = |v: Vec<Emote>| v.into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(
            names(p.line_refs(5, "hi Kek Kek Pog bye", true)),
            ["Kek", "Pog"]
        );
        assert!(p.line_refs(5, "no emotes here", true).is_empty());
        assert_eq!(
            names(p.line_refs(5, "Kek0", true)),
            ["Kek"],
            "the 7tv overlay habit"
        );
        assert!(p.line_refs(5, "kek", true).is_empty(), "exact case");
        assert!(p.line_refs(5, "0", true).is_empty());
    }

    #[test]
    fn a_rescan_asks_for_nothing() {
        let mut p = world(true);
        p.apply(grant(&[5], "S1"));
        assert!(p.line_refs(5, "Kek", false).is_empty());
        assert!(
            p.take_wanted().is_empty(),
            "a line already on screen asks nothing"
        );
        p.line_refs(5, "Kek", true);
        assert_eq!(
            p.take_wanted().len(),
            1,
            "a fresh line asks even with no emote word"
        );
        p.line_refs(5, "just words", true);
    }

    #[test]
    fn a_line_cannot_take_more_than_the_ref_cap() {
        let mut p = world(true);
        p.apply(grant(&[5], "S1"));
        let names: Vec<String> = (0..100).map(|i| format!("E{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        p.apply(Ev::Set("S1".into(), set(&refs)));
        let line = names.join(" ");
        assert_eq!(p.line_refs(5, &line, true).len(), MAX_LINE_REFS);
    }

    #[test]
    fn owners_sets_and_emotes_are_bounded_and_the_stalest_owner_goes_first() {
        let mut p = world(true);
        for i in 0..(MAX_USERS as u64 + 50) {
            p.apply(grant(&[i + 1], &format!("S{i}")));
            p.apply(Ev::Set(format!("S{i}").into(), set(&["A", "B"])));
            // owner 1 keeps speaking
            p.lookup(1, "A");
        }
        assert!(p.owners() <= MAX_USERS);
        assert!(p.held() <= MAX_EMOTES);
        assert!(p.peek(1, "A").is_some(), "the one still talking stays");
        assert!(p.peek(2, "A").is_none(), "the stalest went first");
        let held: usize = p
            .sets
            .values()
            .map(|e| e.emotes.as_ref().map_or(0, HashMap::len))
            .sum();
        assert_eq!(held, p.held(), "the count never drifts from what is held");
    }

    #[test]
    fn emotes_held_are_capped_even_with_few_owners() {
        let mut p = world(true);
        let big: Vec<String> = (0..100).map(|i| format!("N{i}")).collect();
        let refs: Vec<&str> = big.iter().map(String::as_str).collect();
        for i in 0..40u64 {
            p.apply(grant(&[i + 1], &format!("B{i}")));
            p.apply(Ev::Set(format!("B{i}").into(), set(&refs)));
        }
        assert!(p.held() <= MAX_EMOTES, "{}", p.held());
        assert!(p.owners() >= 1);
    }

    #[test]
    fn one_owner_holds_a_few_sets_and_the_oldest_is_let_go() {
        let mut p = world(true);
        for i in 0..(MAX_USER_SETS + 3) {
            p.apply(grant(&[5], &format!("S{i}")));
            p.apply(Ev::Set(format!("S{i}").into(), set(&[&format!("E{i}")])));
        }
        assert_eq!(p.users[&5].sets.len(), MAX_USER_SETS);
        assert!(p.peek(5, "E0").is_none() && p.peek(5, "E8").is_some());
        assert!(!p.sets.contains_key("S0"), "a let-go set is freed");
    }

    #[test]
    fn a_grant_names_at_most_a_few_owners() {
        let mut p = world(true);
        let many: Vec<u64> = (1..=50).collect();
        p.apply(Ev::Grant {
            users: many,
            set: "S1".into(),
        });
        assert_eq!(p.owners(), crate::entitle::MAX_OWNERS);
    }
}
