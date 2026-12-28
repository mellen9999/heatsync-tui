//! why you cannot chat in a room right now, kept so the message box can say it before you type: a
//! timeout (with the time left, counted down) or a ban. the signals are twitch's CLEARCHAT aimed at one
//! of your names (a ban, or a timeout with its length) and the NOTICE a refused line gets (msg_timedout
//! with the seconds in its words, msg_banned). a timeout holds your sends back, since its end is known;
//! a ban only says so, and only for an hour ([`BAN_SAID_MS`]): twitch is the judge, and nothing tells you that you were unbanned.
//! both end when a line of yours lands in the room. every number comes off the wire, so each is clamped.

use crate::i18n::{tr, trf};
use crate::Platform;
use std::collections::HashMap;

/// twitch's longest timeout: two weeks.
pub const MAX_SECS: u64 = 14 * 24 * 3600;
/// rooms one sits in are few: this only bounds a flood of junk.
const MAX_LOCKS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    /// when a timeout ends, in ms; none = a ban, which has no end we know of.
    pub until: Option<i64>,
}

impl Lock {
    pub fn ban() -> Lock {
        Lock { until: None }
    }

    pub fn timeout(secs: u64, now: i64) -> Lock {
        let secs = secs.clamp(1, MAX_SECS) as i64;
        Lock {
            until: Some(now + secs * 1000),
        }
    }

    pub fn live(&self, now: i64) -> bool {
        self.until.is_none_or(|u| u > now)
    }

    /// a timeout holds sends back; a ban does not (see the module).
    pub fn blocks(&self) -> bool {
        self.until.is_some()
    }

    /// "you are timed out · 9:41 left" · "you are banned from this channel" (the desktop app's words).
    pub fn text(&self, now: i64) -> String {
        match self.until {
            Some(u) => trf("lock.timed_out", &[("left", &left(u - now))]),
            None => tr("lock.banned").into(),
        }
    }
}

/// `9:41`, `1:02:03`, `3d 02h`: what is left, rounded up to the second.
pub fn left(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    let (d, h, m, s) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60, s % 60);
    match (d, h) {
        (0, 0) => format!("{m}:{s:02}"),
        (0, _) => format!("{h}:{m:02}:{s:02}"),
        _ => format!("{d}d {h:02}h"),
    }
}

/// what a twitch NOTICE says about being kept out: `msg_banned`, or `msg_timedout` with the seconds in
/// its words ("you are timed out for 577 more seconds"). a timeout whose words hold no sane number is
/// nothing: a guess at its length would lock the box for the wrong time.
pub fn from_notice(id: &str, text: &str, now: i64) -> Option<Lock> {
    match id {
        "msg_banned" => Some(Lock::ban()),
        "msg_timedout" => {
            let digits: String = text
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .take(9)
                .collect();
            let secs: u64 = digits.parse().ok().filter(|&n| n > 0)?;
            Some(Lock::timeout(secs, now))
        }
        _ => None,
    }
}

/// how long a ban is said before it is let go: nobody tells the banned that it was lifted, so (as the
/// site does) the words stand for an hour from when the ban was told, then the box is quiet. a line that
/// lands ends it sooner, and a line twitch refuses (msg_banned) puts it back.
pub const BAN_SAID_MS: i64 = 60 * 60 * 1000;

/// the locks of the rooms one sits in, by platform and room: each with when it was told.
#[derive(Default)]
pub struct Locks(HashMap<(Platform, Box<str>), (Lock, i64)>);

impl Locks {
    fn key(p: Platform, room: &str) -> (Platform, Box<str>) {
        (p, room.trim_start_matches('#').to_lowercase().into())
    }

    /// told by the room itself or by a refused line: it replaces what was there.
    pub fn put(&mut self, p: Platform, room: &str, lock: Lock, now: i64) {
        self.put_at(p, room, lock, now, now);
    }

    /// as [`Locks::put`], for one the relay told at `told` (a replayed frame's own time, never after `now`):
    /// a ban is said from then.
    pub fn put_at(&mut self, p: Platform, room: &str, lock: Lock, now: i64, told: i64) {
        self.0.retain(|_, (l, t)| held(*l, *t, now));
        let k = Self::key(p, room);
        if self.0.len() < MAX_LOCKS || self.0.contains_key(&k) {
            self.0.insert(k, (lock, told.min(now)));
        }
    }

    pub fn get(&self, p: Platform, room: &str, now: i64) -> Option<Lock> {
        self.0
            .get(&Self::key(p, room))
            .filter(|(l, t)| held(*l, *t, now))
            .map(|(l, _)| *l)
    }

    /// a line of yours landed: whatever kept you out is over.
    pub fn clear(&mut self, p: Platform, room: &str) -> bool {
        self.0.remove(&Self::key(p, room)).is_some()
    }

    /// the lock on the feeds one line would go to: only when every one is locked, since while one is open
    /// the line can still go. a ban never holds a send, so only a timeout counts here.
    pub fn holding<'a>(
        &self,
        legs: impl IntoIterator<Item = (Platform, &'a str)>,
        now: i64,
    ) -> Option<Lock> {
        let mut first = None;
        for (p, room) in legs {
            let l = self.get(p, room, now).filter(Lock::blocks)?;
            first.get_or_insert(l);
        }
        first
    }
}

/// a lock still said: a timeout until its end, a ban for [`BAN_SAID_MS`] from when it was told.
fn held(l: Lock, told: i64, now: i64) -> bool {
    l.live(now) && (l.until.is_some() || told.saturating_add(BAN_SAID_MS) > now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn the_time_left_counts_down_in_the_words_a_clock_has() {
        assert_eq!(left(581_000), "9:41");
        assert_eq!(
            left(580_001),
            "9:41",
            "rounded up: never 0:00 while it holds"
        );
        assert_eq!(left(5_000), "0:05");
        assert_eq!(left(0), "0:00");
        assert_eq!(left(-50), "0:00");
        assert_eq!(left(3_723_000), "1:02:03");
        assert_eq!(left(3 * 86_400_000 + 2 * 3_600_000), "3d 02h");
    }

    #[test]
    fn a_timeout_has_an_end_and_holds_a_send_and_a_ban_does_not() {
        let t = Lock::timeout(600, NOW);
        assert!(t.live(NOW) && t.live(NOW + 599_999) && !t.live(NOW + 600_000));
        assert!(t.blocks());
        assert_eq!(t.text(NOW + 19_000), "you are timed out · 9:41 left");
        let b = Lock::ban();
        assert!(b.live(NOW + 10_000_000_000) && !b.blocks());
        assert_eq!(b.text(NOW), tr("lock.banned"));
    }

    #[test]
    fn a_length_off_the_wire_is_clamped() {
        assert_eq!(Lock::timeout(0, NOW).until, Some(NOW + 1000));
        assert_eq!(
            Lock::timeout(u64::MAX, NOW).until,
            Some(NOW + MAX_SECS as i64 * 1000)
        );
    }

    #[test]
    fn a_notice_says_a_ban_or_a_timeout_with_its_seconds() {
        assert_eq!(
            from_notice("msg_banned", "You are permanently banned", NOW),
            Some(Lock::ban())
        );
        let t = from_notice(
            "msg_timedout",
            "You are timed out for 577 more seconds.",
            NOW,
        )
        .unwrap();
        assert_eq!(t.until, Some(NOW + 577_000));
        for bad in ["You are timed out.", "for 0 more seconds", ""] {
            assert_eq!(from_notice("msg_timedout", bad, NOW), None, "{bad}");
        }
        // a number too long to be a length is cut, then clamped, never a panic
        let big = from_notice("msg_timedout", "for 99999999999999999999 seconds", NOW).unwrap();
        assert_eq!(big.until, Some(NOW + MAX_SECS as i64 * 1000));
        assert_eq!(from_notice("msg_slowmode", "wait 5 seconds", NOW), None);
    }

    #[test]
    fn locks_are_per_room_expire_and_clear_when_a_line_lands() {
        let mut l = Locks::default();
        l.put(Platform::Twitch, "#X_7", Lock::timeout(60, NOW), NOW);
        assert!(l.get(Platform::Twitch, "x_7", NOW).is_some());
        assert!(l.get(Platform::Twitch, "other", NOW).is_none());
        assert!(
            l.get(Platform::Kick, "x_7", NOW).is_none(),
            "the same name on kick is another room"
        );
        assert!(
            l.get(Platform::Twitch, "x_7", NOW + 60_000).is_none(),
            "it ended"
        );
        assert!(l.clear(Platform::Twitch, "x_7"));
        assert!(!l.clear(Platform::Twitch, "x_7"));
    }

    #[test]
    fn a_send_is_held_only_when_every_feed_it_goes_to_is_timed_out() {
        let mut l = Locks::default();
        l.put(Platform::Twitch, "a", Lock::timeout(60, NOW), NOW);
        l.put(Platform::Kick, "b", Lock::ban(), NOW);
        let both = [(Platform::Twitch, "a"), (Platform::Kick, "b")];
        assert_eq!(l.holding(both, NOW), None, "a ban does not hold");
        assert!(l.holding([(Platform::Twitch, "a")], NOW).is_some());
        assert_eq!(
            l.holding([(Platform::Twitch, "a"), (Platform::Twitch, "c")], NOW),
            None
        );
        assert_eq!(
            l.holding([] as [(Platform, &str); 0], NOW),
            None,
            "no feeds, nothing to hold"
        );
    }

    #[test]
    fn a_ban_is_said_for_an_hour_from_when_it_was_told_and_then_let_go() {
        let mut l = Locks::default();
        l.put(Platform::Twitch, "a", Lock::ban(), NOW);
        assert!(l
            .get(Platform::Twitch, "a", NOW + BAN_SAID_MS - 1)
            .is_some());
        assert!(l.get(Platform::Twitch, "a", NOW + BAN_SAID_MS).is_none());
        // a replayed ban counts from its own time: half gone, half left; long gone, nothing
        l.put_at(
            Platform::Twitch,
            "b",
            Lock::ban(),
            NOW,
            NOW - BAN_SAID_MS / 2,
        );
        assert!(l.get(Platform::Twitch, "b", NOW).is_some());
        assert!(l
            .get(Platform::Twitch, "b", NOW + BAN_SAID_MS / 2)
            .is_none());
        l.put_at(
            Platform::Twitch,
            "c",
            Lock::ban(),
            NOW,
            NOW - 3 * BAN_SAID_MS,
        );
        assert!(l.get(Platform::Twitch, "c", NOW).is_none());
        // a time after the clock is taken as now
        l.put_at(
            Platform::Twitch,
            "d",
            Lock::ban(),
            NOW,
            NOW + 10 * BAN_SAID_MS,
        );
        assert!(l.get(Platform::Twitch, "d", NOW + BAN_SAID_MS).is_none());
        // a timeout is unchanged by when it was told
        l.put_at(
            Platform::Twitch,
            "e",
            Lock::timeout(7200, NOW),
            NOW,
            NOW - 3 * BAN_SAID_MS,
        );
        assert!(l.get(Platform::Twitch, "e", NOW + BAN_SAID_MS).is_some());
    }

    #[test]
    fn a_flood_of_rooms_is_bounded() {
        let mut l = Locks::default();
        for i in 0..200 {
            l.put(
                Platform::Twitch,
                &format!("r{i}"),
                Lock::timeout(600, NOW),
                NOW,
            );
        }
        assert!(l.0.len() <= MAX_LOCKS);
    }
}
