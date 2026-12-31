//! how hot a twitch chatter is on heatsync, asked for in batches and cached (`POST /api/users/heat`, the
//! same route the extension reads; no login). the number draws as one emoji badge before the name
//! (`heat_bars`, the site's `heatBars`): none under 10, then its highest level.
//! like [`crate::paints`], drawing only ever reads the cache and never waits on the network.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;

/// logins per request (the extension's batch).
const BATCH: usize = 25;
/// a held score is asked again after this long.
const TTL: Duration = Duration::from_secs(120);
/// scores held; the oldest go first.
const CAP: usize = 1000;
/// logins waiting for a batch.
const PENDING_CAP: usize = 256;
/// a failed batch waits this long before its logins go again.
const RETRY: Duration = Duration::from_secs(30);
/// minimum spacing of batches.
const SPACING: Duration = Duration::from_millis(500);
/// the score the server may send is clamped here, like the other apps.
const SCORE_CAP: f64 = 1e9;

type Batch = (Vec<String>, Option<HashMap<String, u64>>);

pub(crate) struct UserHeat {
    held: HashMap<String, (u64, Instant)>,
    order: VecDeque<String>,
    pending: Vec<String>,
    queued: HashSet<String>,
    inflight: bool,
    next_at: Instant,
    tx: Sender<Batch>,
    rx: Receiver<Batch>,
}

/// a twitch login as heatsync takes it: lowercase letters, digits, underscore, 1..25.
fn valid(login: &str) -> bool {
    (1..=25).contains(&login.len())
        && login
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// the badge a score wears: the emoji of its highest level and the plain mark the linux console shows
/// instead (its font has no emoji): none under 10. the old heatsync heat set, read on the 7-day number
/// (the site's `HEAT_THRESHOLDS`: spark 10, warm 100, hot 500, blowing up 2000). the console mark is one
/// `*` a level, so how hot still reads without colour. escapes, not the glyphs: the console glyph test reads
/// this file's source.
pub(crate) fn badge(score: u64) -> Option<(&'static str, &'static str)> {
    Some(match score {
        0..=9 => return None,
        10..=99 => ("\u{26a1}", "*"),
        100..=499 => ("\u{1f321}\u{fe0f}", "**"),
        500..=1999 => ("\u{1f336}\u{fe0f}", "***"),
        _ => ("\u{1f30b}", "****"),
    })
}

impl UserHeat {
    pub(crate) fn new() -> UserHeat {
        let (tx, rx) = channel();
        UserHeat {
            held: HashMap::new(),
            order: VecDeque::new(),
            pending: Vec::new(),
            queued: HashSet::new(),
            inflight: false,
            next_at: Instant::now(),
            tx,
            rx,
        }
    }

    #[cfg(test)]
    pub(crate) fn pending_for_test(&self) -> &[String] {
        &self.pending
    }

    /// the score held for a login (any case), 0 when none is held.
    pub(crate) fn score(&self, login: &str) -> u64 {
        self.held
            .get(&login.to_ascii_lowercase())
            .map_or(0, |h| h.0)
    }

    /// ask for a login's score unless it is held fresh, queued, or the queue is full.
    pub(crate) fn want(&mut self, login: &str) {
        let login = login.to_ascii_lowercase();
        if !valid(&login) || self.queued.contains(&login) || self.pending.len() >= PENDING_CAP {
            return;
        }
        if self.held.get(&login).is_some_and(|h| h.1.elapsed() < TTL) {
            return;
        }
        self.queued.insert(login.clone());
        self.pending.push(login);
    }

    /// merge finished batches; start the next one when due.
    pub(crate) fn pump(&mut self) {
        while let Ok((names, got)) = self.rx.try_recv() {
            self.inflight = false;
            match got {
                Some(mut got) => {
                    for n in names {
                        self.queued.remove(&n);
                        // a login the route does not know is held as 0 until it is asked again
                        let score = got.remove(&n).unwrap_or(0);
                        self.store(n, score);
                    }
                }
                None => {
                    // network trouble: back off, the logins stay queued
                    self.next_at = Instant::now() + RETRY;
                    self.pending.extend(names);
                }
            }
        }
        if self.inflight || self.pending.is_empty() || Instant::now() < self.next_at {
            return;
        }
        // newest chatters first: they are at the bottom of the screen
        let from = self.pending.len().saturating_sub(BATCH);
        let names: Vec<String> = self.pending.drain(from..).collect();
        self.inflight = true;
        self.next_at = Instant::now() + SPACING;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let got = crate::http::user_heat(&names).map(|v| scores(&v));
            let _ = tx.send((names, got));
        });
    }

    fn store(&mut self, login: String, score: u64) {
        if self
            .held
            .insert(login.clone(), (score, Instant::now()))
            .is_none()
        {
            self.order.push_back(login);
        }
        while self.held.len() > CAP {
            match self.order.pop_front() {
                Some(old) => {
                    self.held.remove(&old);
                }
                None => break,
            }
        }
    }
}

/// `{ users: { login: { heat, op, re } } }` → login → score: finite, not negative, whole, clamped; anything
/// else is 0 (the route's answer is a stranger's data).
fn scores(v: &Value) -> HashMap<String, u64> {
    let Some(users) = v.get("users").and_then(Value::as_object) else {
        return HashMap::new();
    };
    users
        .iter()
        .filter(|(k, _)| valid(k))
        .map(|(k, u)| {
            let h = u.get("heat").and_then(Value::as_f64).unwrap_or(0.0);
            let s = if h.is_finite() && h > 0.0 {
                h.min(SCORE_CAP) as u64
            } else {
                0
            };
            (k.clone(), s)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_badge_is_the_highest_level_and_none_when_cold() {
        for cold in [0, 9] {
            assert_eq!(badge(cold), None, "{cold}");
        }
        for (score, want) in [
            (10, "\u{26a1}"),
            (99, "\u{26a1}"),
            (100, "\u{1f321}\u{fe0f}"),
            (499, "\u{1f321}\u{fe0f}"),
            (500, "\u{1f336}\u{fe0f}"),
            (1999, "\u{1f336}\u{fe0f}"),
            (2000, "\u{1f30b}"),
            (u64::MAX, "\u{1f30b}"),
        ] {
            assert_eq!(badge(score).map(|b| b.0), Some(want), "{score}");
        }
        // the console's mark is a star a level
        let stars: Vec<usize> = [10, 100, 500, 2000]
            .iter()
            .map(|s| badge(*s).unwrap().1.len())
            .collect();
        assert_eq!(stars, [1, 2, 3, 4]);
    }

    #[test]
    fn the_answer_is_read_as_hostile_data() {
        let v = json!({"users": {
            "bob": {"heat": 42, "op": 1, "re": 2},
            "neg": {"heat": -7},
            "huge": {"heat": 1e30},
            "text": {"heat": "9"},
            "Bad Name": {"heat": 99},
            "": {"heat": 5},
        }});
        let got = scores(&v);
        assert_eq!(got["bob"], 42);
        assert_eq!(got["neg"], 0);
        assert_eq!(got["huge"], 1_000_000_000);
        assert_eq!(got["text"], 0);
        assert!(!got.contains_key("Bad Name") && !got.contains_key(""));
        assert!(scores(&json!({"error": "x"})).is_empty());
    }

    #[test]
    fn only_a_valid_login_is_asked_once_and_a_held_score_is_read_in_any_case() {
        let mut h = UserHeat::new();
        h.want("Bob");
        h.want("bob");
        h.want("not a login");
        h.want("");
        h.want(&"x".repeat(26));
        assert_eq!(h.pending, ["bob"]);
        assert_eq!(h.score("BOB"), 0, "nothing held yet");
        h.store("bob".into(), 120);
        assert_eq!(h.score("Bob"), 120);
        // held fresh: not asked again
        h.queued.clear();
        h.pending.clear();
        h.want("bob");
        assert!(h.pending.is_empty());
        // a held score past its time is asked again
        h.held.get_mut("bob").unwrap().1 = Instant::now() - TTL - Duration::from_secs(1);
        h.want("bob");
        assert_eq!(h.pending, ["bob"]);
    }

    #[test]
    fn a_failed_batch_keeps_its_logins_and_waits_and_the_cache_is_bounded() {
        let mut h = UserHeat::new();
        h.inflight = true;
        h.tx.send((vec!["a".into(), "b".into()], None)).unwrap();
        h.pump();
        assert_eq!(h.pending, ["a", "b"]);
        assert!(!h.inflight);
        assert!(h.next_at > Instant::now(), "backs off before the retry");
        for i in 0..CAP + 10 {
            h.store(format!("u{i}"), 1);
        }
        assert_eq!(h.held.len(), CAP);
        assert!(!h.held.contains_key("u0") && h.held.contains_key("u1009"));
    }
}
