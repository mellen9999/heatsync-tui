//! how fast a chat moves: the chat lines that reached a tab in the last 60 seconds, the site's `N/m`.
//!
//! sixty one-second buckets (a `u16` each, so a room's memory is fixed whatever its speed), counted
//! when a line arrives; reading the rate adds up at most sixty numbers and never touches the
//! message list. a tab younger than a minute is not scaled up: the number is the lines that
//! really arrived, so the first seconds of a busy room read low, never invented.

/// the window: one minute of one-second buckets.
const SECS: u64 = 60;

#[derive(Clone, Debug)]
pub struct Rate {
    /// lines per second, the bucket for second `s` is `s % 60`.
    buckets: [u16; SECS as usize],
    /// the newest second a line was counted in; None before the first line.
    head: Option<u64>,
}

impl Default for Rate {
    fn default() -> Rate {
        Rate {
            buckets: [0; SECS as usize],
            head: None,
        }
    }
}

impl Rate {
    /// one chat line arrived at `now_ms` (unix ms). a clock that steps back counts into the newest
    /// second rather than rewinding.
    pub fn hit(&mut self, now_ms: u64) {
        let sec = now_ms / 1000;
        let head = self.head.map_or(sec, |h| h.max(sec));
        if let Some(old) = self.head {
            // seconds that passed with no line are empty; a gap past the window clears it all
            let gap = head - old;
            if gap >= SECS {
                self.buckets = [0; SECS as usize];
            } else {
                for s in old + 1..=head {
                    self.buckets[(s % SECS) as usize] = 0;
                }
            }
        }
        self.head = Some(head);
        let b = &mut self.buckets[(head % SECS) as usize];
        *b = b.saturating_add(1);
    }

    /// the lines that arrived in the 60 seconds up to `now_ms`; 0 before any line and once a room
    /// has been quiet for a minute.
    pub fn per_minute(&self, now_ms: u64) -> u32 {
        let Some(head) = self.head else { return 0 };
        let now = (now_ms / 1000).max(head);
        if now - head >= SECS {
            return 0;
        }
        // the buckets of the seconds still inside the window (now-59..=now) that a line was counted in
        (((now + 1).saturating_sub(SECS))..=head)
            .map(|s| u32::from(self.buckets[(s % SECS) as usize]))
            .sum()
    }
}

/// `237` → `237/m`, `1200` → `1.2k/m`; empty at 0 (a quiet room shows nothing).
pub fn label(n: u32) -> String {
    match n {
        0 => String::new(),
        1..=999 => format!("{n}/m"),
        1_000..=9_999 => format!("{:.1}k/m", f64::from(n) / 1e3),
        _ => format!("{}k/m", n / 1000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64) -> u64 {
        s * 1000 + 500
    }

    #[test]
    fn it_is_zero_before_any_line() {
        assert_eq!(Rate::default().per_minute(at(10)), 0);
    }

    #[test]
    fn it_counts_the_lines_of_the_last_minute() {
        let mut r = Rate::default();
        for s in 1000..1010 {
            r.hit(at(s));
            r.hit(at(s));
        }
        assert_eq!(r.per_minute(at(1010)), 20);
    }

    #[test]
    fn a_line_older_than_60_seconds_no_longer_counts() {
        let mut r = Rate::default();
        r.hit(at(1000));
        r.hit(at(1030));
        assert_eq!(r.per_minute(at(1059)), 2, "both inside the minute");
        assert_eq!(r.per_minute(at(1060)), 1, "the first has left");
        assert_eq!(r.per_minute(at(1090)), 0, "the second has left");
    }

    #[test]
    fn a_long_gap_starts_clean() {
        let mut r = Rate::default();
        for _ in 0..50 {
            r.hit(at(1000));
        }
        r.hit(at(5000));
        assert_eq!(r.per_minute(at(5000)), 1);
    }

    #[test]
    fn a_bucket_reused_after_a_minute_holds_only_the_new_second() {
        let mut r = Rate::default();
        r.hit(at(1000));
        r.hit(at(1060));
        assert_eq!(r.per_minute(at(1060)), 1);
    }

    #[test]
    fn a_young_tab_counts_what_arrived_without_scaling() {
        let mut r = Rate::default();
        for _ in 0..3 {
            r.hit(at(2000));
        }
        assert_eq!(r.per_minute(at(2001)), 3);
    }

    #[test]
    fn a_clock_that_steps_back_does_not_rewind() {
        let mut r = Rate::default();
        r.hit(at(2000));
        r.hit(at(1990));
        assert_eq!(r.per_minute(at(2000)), 2);
    }

    #[test]
    fn a_flood_stays_bounded() {
        let mut r = Rate::default();
        for _ in 0..200_000 {
            r.hit(at(7));
        }
        assert_eq!(r.per_minute(at(7)), u32::from(u16::MAX));
    }

    #[test]
    fn the_label_is_compact_and_empty_at_zero() {
        assert_eq!(label(0), "");
        assert_eq!(label(7), "7/m");
        assert_eq!(label(237), "237/m");
        assert_eq!(label(999), "999/m");
        assert_eq!(label(1200), "1.2k/m");
        assert_eq!(label(12_000), "12k/m");
    }
}
