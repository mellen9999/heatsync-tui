//! which of a merged tab's feeds a line goes to. every feed the tab has, unless the
//! person turned some off: the same rule as the site, the extension and the desktop
//! app (a feed never touched counts as on; a config with every feed off sends to
//! all of them rather than nowhere).

use crate::Platform;

const ALL: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];

fn slot(p: Platform) -> usize {
    ALL.iter().position(|a| *a == p).unwrap_or(0)
}

/// the most characters the tightest of `legs` takes; no feed = the common 500.
pub fn limit(legs: &[Platform]) -> usize {
    legs.iter().map(|p| p.max_chars()).min().unwrap_or(500)
}

/// where, in characters (not bytes), a line crosses `limit`: everything from there on is too long.
/// `None` = it all fits.
pub fn over_at(text: &str, limit: usize) -> Option<usize> {
    text.chars().nth(limit).map(|_| limit)
}

/// what a tab says about each platform: `Some(false)` off, `Some(true)` on, `None` untouched (on).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Targets([Option<bool>; 3]);

impl Targets {
    /// the feeds a send reaches, in `linked` order.
    pub fn resolve(&self, linked: &[Platform]) -> Vec<Platform> {
        let on: Vec<Platform> = linked
            .iter()
            .copied()
            .filter(|p| self.0[slot(*p)] != Some(false))
            .collect();
        if on.is_empty() {
            linked.to_vec()
        } else {
            on
        }
    }

    /// one feed flipped. everything linked is pinned on first, so a feed linked later never goes
    /// off by itself. `None` = that would leave nowhere to send.
    pub fn toggled(&self, linked: &[Platform], p: Platform) -> Option<Targets> {
        if !linked.contains(&p) {
            return None;
        }
        let mut t = *self;
        if t.0.iter().all(Option::is_none) {
            for l in linked {
                t.0[slot(*l)] = Some(true);
            }
        }
        let now = self.resolve(linked).contains(&p);
        t.0[slot(p)] = Some(!now);
        linked
            .iter()
            .any(|l| t.0[slot(*l)] != Some(false))
            .then_some(t)
    }

    /// all feeds, then each alone in turn, then all again.
    pub fn cycled(&self, linked: &[Platform]) -> Targets {
        let on = self.resolve(linked);
        let mut t = *self;
        let next = match on.as_slice() {
            [one] => linked
                .iter()
                .position(|l| l == one)
                .and_then(|i| linked.get(i + 1)),
            all if all.len() == linked.len() => linked.first(),
            _ => None,
        };
        for l in linked {
            t.0[slot(*l)] = Some(next.is_none_or(|n| n == l));
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Platform::{Kick, Twitch, Youtube};

    #[test]
    fn untouched_sends_to_every_linked_feed() {
        let l = [Twitch, Kick];
        assert_eq!(Targets::default().resolve(&l), vec![Twitch, Kick]);
    }

    #[test]
    fn a_feed_flips_off_and_on_and_the_last_one_cannot_go() {
        let l = [Twitch, Kick, Youtube];
        let t = Targets::default().toggled(&l, Kick).unwrap();
        assert_eq!(t.resolve(&l), vec![Twitch, Youtube]);
        let t = t.toggled(&l, Youtube).unwrap();
        assert_eq!(t.resolve(&l), vec![Twitch]);
        assert_eq!(t.toggled(&l, Twitch), None, "never the last one out");
        assert_eq!(t.toggled(&l, Kick).unwrap().resolve(&l), vec![Twitch, Kick]);
        assert_eq!(Targets::default().toggled(&[Twitch], Kick), None);
    }

    #[test]
    fn the_cycle_goes_all_then_each_alone_then_all() {
        let l = [Twitch, Kick];
        let a = Targets::default().cycled(&l);
        assert_eq!(a.resolve(&l), vec![Twitch]);
        let b = a.cycled(&l);
        assert_eq!(b.resolve(&l), vec![Kick]);
        assert_eq!(b.cycled(&l).resolve(&l), vec![Twitch, Kick]);
    }

    #[test]
    fn the_cap_is_the_tightest_feed_and_counts_characters() {
        assert_eq!(limit(&[Twitch, Kick]), 500);
        assert_eq!(limit(&[Twitch, Youtube]), 200);
        assert_eq!(limit(&[]), 500);
        assert_eq!(over_at(&"a".repeat(500), 500), None);
        assert_eq!(over_at(&"a".repeat(501), 500), Some(500));
        // an emoji is one character however many bytes it takes
        assert_eq!(over_at(&"😂".repeat(500), 500), None);
        assert_eq!(over_at(&"😂".repeat(501), 500), Some(500));
    }
}
