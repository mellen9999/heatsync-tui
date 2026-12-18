//! what a dropped socket missed. twitch lines reach the terminal only while its socket is up; when it
//! comes back the server can resend what a room said since a time (`irc:resume`, answered by
//! `irc:backlog`). this keeps the time to ask from: the newest server time any twitch line carried,
//! and for a socket that heard nothing from twitch, the local time of its last frame. a kick room is
//! asked another way: the relay counts the lines of each room (`_seq`), and a socket that comes back says
//! the last count it heard (`ack:channels`), so the relay resends only what came after.

use crate::proto::{self, ChatLine};
use crate::Platform;
use std::collections::HashMap;

/// how many kick rooms a socket keeps a count for: a stray frame cannot grow the map without bound.
const KICK_ROOMS_MAX: usize = 400;

/// how far before the newest line a resume reaches: lines arrive a little out of order, and a line
/// that is asked for twice is dropped by its id.
const SLACK_MS: u64 = 10_000;

/// how long after a kick room was asked what it missed that a line said before the asking is the answer to it.
const ANSWER_MS: u64 = 30_000;

#[derive(Debug, Default)]
pub struct Seen {
    /// the newest time (unix ms) any twitch line said it was said at.
    newest: u64,
    /// the local time (unix ms) of the last frame of any kind: what a socket that heard no
    /// twitch line falls back to.
    heard: u64,
    /// the last relay count heard in each kick room (its name, lowercase).
    kick: HashMap<String, u64>,
    /// each kick room asked what it missed: the count it was asked from, and the local time (unix ms) of asking.
    asked: HashMap<String, (u64, u64)>,
}

impl Seen {
    /// a frame came in at local time `now_ms`.
    pub fn heard(&mut self, now_ms: u64) {
        self.heard = self.heard.max(now_ms);
    }

    /// a line came in: a twitch one moves the newest time.
    pub fn line(&mut self, l: &ChatLine) {
        if l.platform == Platform::Kick && l.extra.ring > 0 {
            let room = l.channel.to_lowercase();
            if self.kick.len() < KICK_ROOMS_MAX || self.kick.contains_key(&room) {
                let n = self.kick.entry(room).or_default();
                *n = (*n).max(l.extra.ring);
            }
            return;
        }
        if l.platform != Platform::Twitch {
            return;
        }
        let at = match (l.extra.said_ms, l.extra.ts) {
            (0, ts) => ts.saturating_mul(1000),
            (ms, _) => ms,
        };
        self.newest = self.newest.max(at);
    }

    /// a kick room was left (or joined fresh): what was heard in it before is not what it missed.
    pub fn forget_kick(&mut self, room: &str) {
        let room = room.to_lowercase();
        self.kick.remove(&room);
        self.asked.remove(&room);
    }

    /// the kick rooms in `rooms` were asked what they missed (see [`Seen::asks`]) at local time `now_ms`.
    pub fn asked(&mut self, rooms: &[(Platform, String)], now_ms: u64) {
        self.asked.clear();
        for (_, c) in rooms.iter().filter(|(p, _)| *p == Platform::Kick) {
            let room = c.to_lowercase();
            if let Some(n) = self.kick.get(&room) {
                self.asked.insert(room, (*n, now_ms));
            }
        }
    }

    /// is this kick line the relay's answer to that asking, not a line said now? the relay resends a missed
    /// line as the very frame it first sent, so the line is told by what it says of itself: a count past the
    /// one asked from, said before the asking, and arriving soon after it. nothing a line says now is ever
    /// before the asking, so a live line is never taken for one; a line with no time of its own is live.
    pub fn answer(&self, l: &ChatLine, now_ms: u64) -> bool {
        if l.platform != Platform::Kick || l.extra.ring == 0 || l.extra.said_ms == 0 {
            return false;
        }
        self.asked
            .get(&l.channel.to_lowercase())
            .is_some_and(|(n, at)| {
                l.extra.ring > *n && l.extra.said_ms < *at && now_ms < at.saturating_add(ANSWER_MS)
            })
    }

    /// the frames that ask the rooms in `rooms` for what they said while the socket was down: each twitch
    /// room from a time, and all the kick rooms that were heard from at their last count, in one frame.
    /// none for a socket that never heard anything (its first: the archive already filled the rooms),
    /// and none for a room that is not asked either way.
    pub fn asks(&self, rooms: &[(Platform, String)]) -> Vec<String> {
        let mut out = Vec::new();
        if self.heard > 0 {
            let since = if self.newest > 0 {
                self.newest
            } else {
                self.heard
            }
            .saturating_sub(SLACK_MS);
            out.extend(
                rooms
                    .iter()
                    .filter(|(p, _)| *p == Platform::Twitch)
                    .map(|(_, c)| proto::resume(c, since)),
            );
        }
        let mut heard: Vec<(String, u64)> = rooms
            .iter()
            .filter(|(p, _)| *p == Platform::Kick)
            .filter_map(|(_, c)| {
                let room = c.to_lowercase();
                self.kick.get(&room).map(|n| (room, *n))
            })
            .collect();
        heard.dedup();
        if !heard.is_empty() {
            out.push(proto::ack_channels(&heard));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Extra;

    fn line(platform: Platform, said_ms: u64, ts: u64) -> ChatLine {
        ChatLine {
            platform,
            channel: "c".into(),
            id: None,
            user: "u".into(),
            color: None,
            badges: Vec::new(),
            reply_to: None,
            note: None,
            uid: None,
            extra: Extra {
                said_ms,
                ts,
                ..Extra::default()
            },
            stream: None,
            content: "x".into(),
            emotes: Vec::new(),
        }
    }

    fn rooms() -> Vec<(Platform, String)> {
        vec![
            (Platform::Twitch, "xqc".into()),
            (Platform::Kick, "kripp".into()),
            (Platform::Twitch, "pokimane".into()),
        ]
    }

    fn since(f: &str) -> u64 {
        serde_json::from_str::<serde_json::Value>(f).unwrap()["since"]
            .as_u64()
            .unwrap()
    }

    #[test]
    fn a_socket_that_heard_nothing_asks_for_nothing() {
        assert!(Seen::default().asks(&rooms()).is_empty());
    }

    #[test]
    fn each_twitch_room_is_asked_from_just_before_the_newest_line() {
        let mut s = Seen::default();
        s.heard(1_000_000);
        s.line(&line(Platform::Twitch, 500_000, 0));
        s.line(&line(Platform::Twitch, 400_000, 0));
        s.line(&line(Platform::Kick, 900_000, 0));
        let asks = s.asks(&rooms());
        assert_eq!(asks.len(), 2, "kick is not asked");
        assert!(asks[0].contains(r#""channel":"xqc""#) && asks[0].contains("irc:resume"));
        assert!(asks[1].contains(r#""channel":"pokimane""#));
        assert_eq!(
            since(&asks[0]),
            490_000,
            "10s before the newest twitch line"
        );
    }

    #[test]
    fn a_line_with_only_seconds_counts_and_a_silent_socket_falls_back_to_its_last_frame() {
        let mut s = Seen::default();
        s.heard(2_000_000);
        assert_eq!(since(&s.asks(&rooms())[0]), 1_990_000);
        s.line(&line(Platform::Twitch, 0, 1500));
        assert_eq!(since(&s.asks(&rooms())[0]), 1_490_000);
    }

    #[test]
    fn the_time_never_goes_below_zero() {
        let mut s = Seen::default();
        s.heard(5);
        assert_eq!(since(&s.asks(&rooms())[0]), 0);
    }

    fn kick_line(room: &str, ring: u64) -> ChatLine {
        let mut l = line(Platform::Kick, 0, 0);
        l.channel = room.into();
        l.extra.ring = ring;
        l
    }

    fn kick_ask(s: &Seen) -> serde_json::Value {
        let asks = s.asks(&rooms());
        let f = asks
            .iter()
            .find(|f| f.contains("ack:channels"))
            .expect("a kick ask");
        serde_json::from_str(f).unwrap()
    }

    fn said(room: &str, ring: u64, said_ms: u64) -> ChatLine {
        let mut l = kick_line(room, ring);
        l.extra.said_ms = said_ms;
        l
    }

    #[test]
    fn a_kick_line_past_the_count_asked_from_and_said_before_the_asking_is_the_answer() {
        let mut s = Seen::default();
        s.line(&kick_line("kripp", 5));
        s.asked(&rooms(), 1_000_000);
        // said while the socket was down, arriving just after the asking
        assert!(s.answer(&said("Kripp", 6, 990_000), 1_000_400));
        // said now: never before the asking
        assert!(!s.answer(&said("kripp", 7, 1_000_100), 1_000_400));
        assert!(!s.answer(&said("kripp", 7, 1_000_000), 1_000_400));
        // not past the count asked from, no count, no time of its own
        assert!(!s.answer(&said("kripp", 5, 990_000), 1_000_400));
        assert!(!s.answer(&said("kripp", 0, 990_000), 1_000_400));
        assert!(!s.answer(&said("kripp", 6, 0), 1_000_400));
        // another room, another platform
        assert!(!s.answer(&said("other", 6, 990_000), 1_000_400));
        let mut tw = said("kripp", 6, 990_000);
        tw.platform = Platform::Twitch;
        assert!(!s.answer(&tw, 1_000_400));
        // an answer is over half a minute on: a line then that says it was said earlier is not one
        assert!(s.answer(&said("kripp", 6, 990_000), 1_029_999));
        assert!(!s.answer(&said("kripp", 6, 990_000), 1_030_000));
    }

    #[test]
    fn a_room_never_asked_or_left_since_has_no_answer() {
        let mut s = Seen::default();
        s.line(&kick_line("kripp", 5));
        assert!(!s.answer(&said("kripp", 6, 1), 2), "never asked");
        s.asked(&rooms(), 1_000_000);
        s.forget_kick("kripp");
        assert!(!s.answer(&said("kripp", 6, 990_000), 1_000_400), "left");
        // a socket that heard nothing asks nothing, so a first connect hears every line live
        let mut f = Seen::default();
        f.asked(&rooms(), 1_000_000);
        assert!(!f.answer(&said("kripp", 6, 990_000), 1_000_400));
    }

    #[test]
    fn a_kick_room_is_asked_from_the_last_count_it_was_heard_at() {
        let mut s = Seen::default();
        s.line(&kick_line("Kripp", 7));
        s.line(&kick_line("kripp", 9));
        s.line(&kick_line("kripp", 8));
        s.line(&kick_line("elsewhere", 3));
        let f = kick_ask(&s);
        assert_eq!(
            f["channels"],
            serde_json::json!([{"channel": "kick/kripp", "lastSeq": 9}]),
            "the newest count, only for a room that is joined"
        );
        // a socket that heard nothing from twitch still asks kick, and asks no twitch room
        assert_eq!(s.asks(&rooms()).len(), 1);
    }

    #[test]
    fn a_kick_room_that_was_left_or_never_counted_is_not_asked() {
        let mut s = Seen::default();
        assert!(s.asks(&rooms()).is_empty());
        s.line(&kick_line("kripp", 0));
        assert!(
            s.asks(&rooms()).is_empty(),
            "a line with no count says nothing"
        );
        s.line(&kick_line("kripp", 4));
        s.forget_kick("KRIPP");
        assert!(s.asks(&rooms()).is_empty());
    }

    #[test]
    fn the_counts_kept_are_bounded() {
        let mut s = Seen::default();
        for i in 0..(KICK_ROOMS_MAX + 50) {
            s.line(&kick_line(&format!("room{i}"), 1));
        }
        assert_eq!(s.kick.len(), KICK_ROOMS_MAX);
        s.line(&kick_line("room3", 5));
        assert_eq!(s.kick["room3"], 5, "a room already kept still moves");
    }

    #[test]
    fn twitch_and_kick_are_asked_together() {
        let mut s = Seen::default();
        s.heard(1_000_000);
        s.line(&kick_line("kripp", 2));
        let asks = s.asks(&rooms());
        assert_eq!(asks.len(), 3, "two twitch rooms and one kick frame");
        assert!(asks[2].contains("ack:channels"));
    }
}
