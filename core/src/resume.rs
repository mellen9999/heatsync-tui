//! what a dropped socket missed. twitch lines reach the terminal only while its socket is up; when it
//! comes back the server can resend what a room said since a time (`irc:resume`, answered by
//! `irc:backlog`). this keeps the time to ask from: the newest server time any twitch line carried,
//! and for a socket that heard nothing from twitch, the local time of its last frame.

use crate::proto::{self, ChatLine};
use crate::Platform;

/// how far before the newest line a resume reaches: lines arrive a little out of order, and a line
/// that is asked for twice is dropped by its id.
const SLACK_MS: u64 = 10_000;

#[derive(Debug, Default)]
pub struct Seen {
    /// the newest time (unix ms) any twitch line said it was said at.
    newest: u64,
    /// the local time (unix ms) of the last frame of any kind: what a socket that heard no
    /// twitch line falls back to.
    heard: u64,
}

impl Seen {
    /// a frame came in at local time `now_ms`.
    pub fn heard(&mut self, now_ms: u64) {
        self.heard = self.heard.max(now_ms);
    }

    /// a line came in: a twitch one moves the newest time.
    pub fn line(&mut self, l: &ChatLine) {
        if l.platform != Platform::Twitch {
            return;
        }
        let at = match (l.extra.said_ms, l.extra.ts) {
            (0, ts) => ts.saturating_mul(1000),
            (ms, _) => ms,
        };
        self.newest = self.newest.max(at);
    }

    /// the frames that ask each twitch room in `rooms` for what it said while the socket was down.
    /// none for a socket that never heard anything (its first: the archive already filled the
    /// rooms), and none for a room that is not twitch.
    pub fn asks(&self, rooms: &[(Platform, String)]) -> Vec<String> {
        if self.heard == 0 {
            return Vec::new();
        }
        let since = if self.newest > 0 {
            self.newest
        } else {
            self.heard
        }
        .saturating_sub(SLACK_MS);
        rooms
            .iter()
            .filter(|(p, _)| *p == Platform::Twitch)
            .map(|(_, c)| proto::resume(c, since))
            .collect()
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
}
