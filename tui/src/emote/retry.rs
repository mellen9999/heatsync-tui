//! a picture that failed to load is asked for again later, a few times: a network blip at start-up
//! (a laptop waking, wifi coming back) must not leave an emote a word for the whole session. one
//! that keeps failing (gone from its cdn, not a picture at all) costs nothing after the last try.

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
}

impl Failed {
    /// a load that had failed `before` times failed again at `now`.
    pub fn again(before: u8, now: Instant) -> Failed {
        Failed {
            at: now,
            fails: before.saturating_add(1),
        }
    }

    /// never asked again (the loader is gone).
    pub fn for_good(now: Instant) -> Failed {
        Failed {
            at: now,
            fails: u8::MAX,
        }
    }

    /// `Some(failures so far)` once a new try is due at `now`; `None` while it waits, or for good.
    pub fn due(&self, now: Instant) -> Option<u8> {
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
}
