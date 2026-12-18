//! a picture that failed to load is asked for again later, a few times: a network blip at start-up
//! (a laptop waking, wifi coming back) must not leave an emote a word for the whole session. one
//! that keeps failing (gone from its cdn, not a picture at all) costs nothing after the last try.
//!
//! when another picture loads, the network is up: the ones waiting are asked for at once instead of
//! at the end of their wait, each at most once more after its scheduled tries are spent.

use std::time::{Duration, Instant};

/// the wait before each new try, after the first, second and third failure.
const WAITS: [Duration; 3] = [
    Duration::from_secs(20),
    Duration::from_secs(120),
    Duration::from_secs(600),
];

/// a load that failed: when, and how many times it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed {
    at: Instant,
    fails: u8,
    /// another picture loaded since: ask again now, wait or no wait.
    eager: bool,
}

/// the failures after which the scheduled tries are spent: a wake still gives one try past it.
const SPENT: u8 = WAITS.len() as u8 + 1;

impl Failed {
    /// a load that had failed `before` times failed again at `now`.
    pub fn again(before: u8, now: Instant) -> Failed {
        Failed {
            at: now,
            fails: before.saturating_add(1),
            eager: false,
        }
    }

    /// never asked again (the loader is gone).
    pub fn for_good(now: Instant) -> Failed {
        Failed {
            at: now,
            fails: u8::MAX,
            eager: false,
        }
    }

    /// a picture loaded, so the network is up: this one is due now. one that has already had that extra
    /// try past its schedule, or is gone for good, stays as it is.
    pub fn wake(&mut self) {
        self.eager = self.fails <= SPENT;
    }

    /// `Some(failures so far)` once a new try is due at `now`; `None` while it waits, or for good.
    pub fn due(&self, now: Instant) -> Option<u8> {
        if self.eager {
            return Some(self.fails);
        }
        let wait = WAITS.get(usize::from(self.fails).checked_sub(1)?)?;
        (now.saturating_duration_since(self.at) >= *wait).then_some(self.fails)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_load_is_tried_again_later_and_then_left_alone() {
        let t0 = Instant::now();
        let f = Failed::again(0, t0);
        assert_eq!(f.due(t0), None, "not at once");
        assert_eq!(f.due(t0 + WAITS[0]), Some(1));
        let f = Failed::again(1, t0);
        assert_eq!(f.due(t0 + WAITS[0]), None, "each wait is longer");
        assert_eq!(f.due(t0 + WAITS[1]), Some(2));
        assert_eq!(Failed::again(2, t0).due(t0 + WAITS[2]), Some(3));
        // the last try failed: never again
        let f = Failed::again(3, t0);
        assert_eq!(f.due(t0 + Duration::from_secs(86_400)), None);
        assert_eq!(Failed::for_good(t0).due(t0 + WAITS[2]), None);
    }

    #[test]
    fn a_loaded_picture_wakes_the_failed_ones_once_past_their_schedule() {
        let t0 = Instant::now();
        // mid-schedule: due at once, and the count carries on
        let mut f = Failed::again(0, t0);
        f.wake();
        assert_eq!(f.due(t0), Some(1));
        let mut f = Failed::again(2, t0);
        f.wake();
        assert_eq!(f.due(t0), Some(3));
        // schedule spent (3 tries failed): one more try on a wake, and then no more
        let mut f = Failed::again(3, t0);
        assert_eq!(f.due(t0 + Duration::from_secs(86_400)), None);
        f.wake();
        assert_eq!(f.due(t0), Some(4));
        let mut f = Failed::again(4, t0);
        f.wake();
        assert_eq!(
            f.due(t0 + Duration::from_secs(86_400)),
            None,
            "already had it"
        );
        // gone for good stays gone
        let mut f = Failed::for_good(t0);
        f.wake();
        assert_eq!(f.due(t0), None);
    }
}
