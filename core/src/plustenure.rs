//! the heatsync plus mark: one badge on the name of every active member, from their first day, with art
//! for how long they have been subbed. the wire (`/api/paints` → `plus`) carries only the date they first
//! subscribed, and only while the plus is active; how long that is, which of the seventeen steps it lands
//! on and the colour of the text mark are worked out here, so every client reads the same months the same
//! way. ansi hues only.

use crate::heat::Hue;

/// seconds in an average month: 365.2425 days over twelve.
pub const MONTH_SECS: i64 = 2_629_746;

/// the steps a badge's art changes at, in whole months, up to ten years (120 is the ultimate). the same
/// list as the site's `SUB_BADGE_TIERS` (the art files are named by these numbers).
pub const TIERS: [u32; 17] = [
    0, 1, 2, 3, 6, 9, 12, 18, 24, 36, 48, 60, 72, 84, 96, 108, 120,
];

/// whole months from the first-subscribed date to now. a date in the future (a clock off by a day) is
/// 0, never a negative or an invented tenure.
pub fn months(since_secs: i64, now_secs: i64) -> u32 {
    let gone = now_secs.saturating_sub(since_secs).max(0);
    u32::try_from(gone / MONTH_SECS).unwrap_or(u32::MAX)
}

/// the step for this many whole months: the highest one at or under it.
pub fn tier(months: u32) -> u32 {
    TIERS
        .iter()
        .rev()
        .copied()
        .find(|t| *t <= months)
        .unwrap_or(0)
}

/// the step for a first-subscribed date, at `now_secs`.
pub fn tier_since(since_secs: i64, now_secs: i64) -> u32 {
    tier(months(since_secs, now_secs))
}

/// a text mark's colour: a hue, and bold + reverse video for the last step, the ultimate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ink {
    pub hue: Hue,
    pub bold: bool,
    pub reverse: bool,
}

/// the colour of the text mark at this many months: the colour of the step's globe.
pub fn ink(months: u32) -> Ink {
    let (hue, ultimate) = match tier(months) {
        0..=9 => (Hue::Cyan, false),
        12 | 18 => (Hue::White, false),
        24 => (Hue::Green, false),
        36 | 84 => (Hue::Blue, false),
        48 | 96 => (Hue::Red, false),
        60 => (Hue::Yellow, false),
        72 => (Hue::Magenta, false),
        108 => (Hue::Green, false),
        _ => (Hue::White, true),
    };
    Ink {
        hue,
        bold: ultimate,
        reverse: ultimate,
    }
}

/// where a step's art lives on heatsync.org: a still png, `big` the 36px one (else 18px).
pub fn art_path(months: u32, big: bool) -> String {
    format!(
        "/assets/badges/sub/sub-{:03}-{}.png",
        tier(months),
        if big { 36 } else { 18 }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_are_the_seventeen_the_site_names() {
        assert_eq!(
            TIERS,
            [0, 1, 2, 3, 6, 9, 12, 18, 24, 36, 48, 60, 72, 84, 96, 108, 120]
        );
        assert!(TIERS.windows(2).all(|w| w[0] < w[1]), "ascending");
    }

    #[test]
    fn a_month_is_the_average_gregorian_month() {
        assert_eq!(MONTH_SECS, (365.2425f64 * 86400.0 / 12.0) as i64);
    }

    #[test]
    fn months_are_whole_months_from_the_first_day_and_never_negative() {
        let now = 1_800_000_000;
        assert_eq!(months(now, now), 0, "the first day is a member, 0 months");
        assert_eq!(months(now - MONTH_SECS + 1, now), 0);
        assert_eq!(months(now - MONTH_SECS, now), 1);
        assert_eq!(months(now - 3 * MONTH_SECS - 5, now), 3);
        assert_eq!(months(now + 86_400, now), 0, "a date in the future is 0");
        assert_eq!(months(i64::MIN, now), u32::MAX, "an absurd date saturates");
        assert_eq!(months(now, i64::MIN), 0);
    }

    #[test]
    fn the_step_is_the_highest_at_or_under_the_months() {
        for (m, want) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (4, 3),
            (5, 3),
            (11, 9),
            (12, 12),
            (17, 12),
            (35, 24),
            (59, 48),
            (60, 60),
            (119, 108),
            (120, 120),
            (999, 120),
            (u32::MAX, 120),
        ] {
            assert_eq!(tier(m), want, "{m} months");
        }
        let now = 1_800_000_000;
        assert_eq!(tier_since(now - 60 * MONTH_SECS, now), 60);
        assert_eq!(tier_since(now - 500 * MONTH_SECS, now), 120);
        assert_eq!(tier_since(now + 5, now), 0);
    }

    #[test]
    fn the_text_mark_wears_its_steps_globe_colour() {
        let plain = |hue| Ink {
            hue,
            bold: false,
            reverse: false,
        };
        for m in [0, 1, 2, 3, 6, 9, 11] {
            assert_eq!(ink(m), plain(Hue::Cyan), "{m}");
        }
        assert_eq!(ink(12), plain(Hue::White));
        assert_eq!(ink(18), plain(Hue::White));
        assert_eq!(ink(24), plain(Hue::Green));
        assert_eq!(ink(36), plain(Hue::Blue));
        assert_eq!(ink(48), plain(Hue::Red));
        assert_eq!(ink(60), plain(Hue::Yellow));
        assert_eq!(ink(72), plain(Hue::Magenta));
        assert_eq!(ink(84), plain(Hue::Blue));
        assert_eq!(ink(96), plain(Hue::Red));
        assert_eq!(ink(108), plain(Hue::Green));
        assert_eq!(ink(59), plain(Hue::Red), "48's colour until 60");
        // the last step is the ultimate: bold and reversed, and only it
        let top = Ink {
            hue: Hue::White,
            bold: true,
            reverse: true,
        };
        assert_eq!(ink(120), top);
        assert_eq!(ink(5000), top);
        assert_eq!(ink(119), plain(Hue::Green), "108's colour until 120");
    }

    #[test]
    fn art_is_named_by_its_steps_number() {
        assert_eq!(art_path(0, true), "/assets/badges/sub/sub-000-36.png");
        assert_eq!(art_path(7, false), "/assets/badges/sub/sub-006-18.png");
        assert_eq!(art_path(120, true), "/assets/badges/sub/sub-120-36.png");
        assert_eq!(
            art_path(u32::MAX, false),
            "/assets/badges/sub/sub-120-18.png"
        );
    }
}
