//! youtube chat, dripped: heatsync polls youtube every few seconds and sends each poll as one batch, which
//! would land all at once. each room's batch is let out one line at a time, spaced by the real gaps between
//! the lines (as youtube stamped them), never closer than 60ms nor further than 400ms. a quiet room's first
//! line shows at once; a backlog past 1.5s flushes the oldest so nothing goes stale. lines leave in the order
//! they came: pacing delays a line, it never moves one. times are ms, on any one clock.
//! (the desktop app's `model/pace.rs` and the extension's youtube poll smoothing are the same rule.)

use std::collections::{HashMap, VecDeque};

const MIN_MS: i64 = 60;
const MAX_MS: i64 = 400;
const BURST_MS: i64 = 1500;

struct Chan<T> {
    q: VecDeque<(i64, T)>,
    /// when the last line went out, and its own stamp
    out_at: i64,
    out_ts: i64,
    due: Option<i64>,
}

impl<T> Default for Chan<T> {
    fn default() -> Self {
        Chan {
            q: VecDeque::new(),
            // never let a line out: the first line of a room that has been quiet shows at once
            out_at: i64::MIN / 2,
            out_ts: 0,
            due: None,
        }
    }
}

impl<T> Chan<T> {
    fn gap(&self, next: i64) -> i64 {
        if self.out_ts <= 0 || next <= self.out_ts {
            return MIN_MS;
        }
        (next - self.out_ts).clamp(MIN_MS, MAX_MS)
    }

    fn out(&mut self, (ts, m): (i64, T), now: i64, to: &mut Vec<T>) {
        (self.out_at, self.out_ts) = (now, ts);
        to.push(m);
    }
}

pub struct Pacer<T> {
    chans: HashMap<String, Chan<T>>,
}

impl<T> Default for Pacer<T> {
    fn default() -> Self {
        Pacer {
            chans: HashMap::new(),
        }
    }
}

impl<T> Pacer<T> {
    /// a line arrived (`ts` = when its platform says it was said): what shows now (the rest waits for `due`)
    pub fn push(&mut self, key: &str, ts: i64, m: T, now: i64) -> Vec<T> {
        let c = self.chans.entry(key.to_string()).or_default();
        let mut now_out = Vec::new();
        if c.q.is_empty() && now - c.out_at >= MAX_MS {
            c.out((ts, m), now, &mut now_out);
            return now_out;
        }
        c.q.push_back((ts, m));
        while c.q.len() as i64 * MIN_MS > BURST_MS {
            let Some(x) = c.q.pop_front() else { break };
            c.out(x, now, &mut now_out);
        }
        if c.due.is_none() {
            if let Some(next) = c.q.front() {
                c.due = Some(now + (c.gap(next.0) - (now - c.out_at)).max(0));
            }
        }
        now_out
    }

    /// the lines whose turn has come, oldest first
    pub fn due(&mut self, now: i64) -> Vec<T> {
        let mut out = Vec::new();
        for c in self.chans.values_mut() {
            while c.due.is_some_and(|d| d <= now) {
                let Some(x) = c.q.pop_front() else {
                    c.due = None;
                    break;
                };
                c.out(x, now, &mut out);
                c.due = c.q.front().map(|n| now + c.gap(n.0));
            }
        }
        self.chans
            .retain(|_, c| !c.q.is_empty() || now - c.out_at < MAX_MS);
        out
    }

    /// everything waiting, now, in the order it came (a delete must see every line first; a tab left)
    pub fn flush(&mut self) -> Vec<T> {
        self.chans
            .drain()
            .flat_map(|(_, c)| c.q.into_iter().map(|(_, m)| m))
            .collect()
    }

    /// is anything waiting?
    pub fn waiting(&self) -> bool {
        self.chans.values().any(|c| !c.q.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: &mut Pacer<i64>, ts: i64, now: i64) -> Vec<i64> {
        p.push("c", ts, ts, now)
    }

    #[test]
    fn a_quiet_rooms_first_line_shows_at_once_and_a_batch_drips() {
        let mut p = Pacer::default();
        let now = 10_000;
        // youtube stamped them 200ms, 1s and 10ms apart
        assert_eq!(put(&mut p, 1000, now), [1000], "the first at once");
        for ts in [1200, 2200, 2210] {
            assert!(put(&mut p, ts, now).is_empty());
        }
        assert!(p.due(now + 199).is_empty());
        assert_eq!(p.due(now + 200), [1200]);
        assert!(
            p.due(now + 599).is_empty(),
            "a long gap waits at most 400ms"
        );
        assert_eq!(p.due(now + 600), [2200]);
        assert_eq!(p.due(now + 660), [2210], "a short gap is at least 60ms");
        assert!(!p.waiting());
    }

    #[test]
    fn a_batch_never_lands_as_one_jump_and_keeps_its_order() {
        // a 5s poll of 40 lines, stamped 100ms apart, handed over in one go
        let mut p = Pacer::default();
        let mut seen = put(&mut p, 0, 5_000);
        for i in 1..40 {
            seen.extend(put(&mut p, i * 100, 5_000));
        }
        let at_once = seen.len();
        assert!(
            at_once <= 40 - 1500 / 60 + 1,
            "only the backlog past 1.5s flushes: {at_once}"
        );
        let mut t = 5_000;
        while p.waiting() {
            t += 60;
            let got = p.due(t);
            assert!(got.len() <= 1, "one line a step, not a block: {got:?}");
            seen.extend(got);
        }
        assert_eq!(seen, (0..40).map(|i| i * 100).collect::<Vec<_>>());
    }

    #[test]
    fn a_backlog_flushes_its_oldest() {
        let mut p = Pacer::default();
        let mut out = Vec::new();
        for i in 0..40 {
            out.extend(put(&mut p, i * 10, 5_000));
        }
        assert_eq!(out.len(), 40 - (BURST_MS / MIN_MS) as usize);
        assert_eq!(p.flush().len(), (BURST_MS / MIN_MS) as usize);
        assert!(!p.waiting());
    }
}
