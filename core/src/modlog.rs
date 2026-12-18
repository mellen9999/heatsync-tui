//! the mod log: who a mod removed from a room, and how. what twitch's CLEARCHAT / CLEARMSG and
//! kick's moderation frames say — a name, what happened, for how long — and nothing more: no mod
//! name and no unbans (neither is in those frames), and never the removed line's text.
//!
//! kept in memory per run. a room keeps its newest [`PER_CHANNEL`], so one busy room never pushes
//! another's history out, and the whole log stays under [`TOTAL`].

use std::collections::VecDeque;

use crate::Platform;

/// rows one room keeps (the site's cap).
pub const PER_CHANNEL: usize = 500;
/// rows in all, over every room a run has seen.
pub const TOTAL: usize = 2000;
/// the same action reported again inside this many seconds is one action.
const TWIN_SECS: i64 = 2;
/// how far back a repeat is looked for.
const TWIN_LOOK: usize = 16;

/// what an action was: the site's filter names (ban, timeout, delete); a whole-chat clear is none of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ban,
    Timeout,
    Delete,
    Clear,
}

impl Kind {
    /// the word the filter shows and the site's select uses.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Ban => "ban",
            Kind::Timeout => "timeout",
            Kind::Delete => "delete",
            Kind::Clear => "clear",
        }
    }
}

/// the filter's next action: all → ban → timeout → delete → all. a clear is never picked.
pub fn cycle(now: Option<Kind>) -> Option<Kind> {
    match now {
        None => Some(Kind::Ban),
        Some(Kind::Ban) => Some(Kind::Timeout),
        Some(Kind::Timeout) => Some(Kind::Delete),
        Some(Kind::Delete | Kind::Clear) => None,
    }
}

/// does a row pass the filter? the action matches exactly; the word is in who it was done to or in
/// the room, ignoring case; no action and no word keeps everything (the extension's `filterModLog`).
pub fn keep(kind: Kind, who: &str, channel: &str, action: Option<Kind>, word: &str) -> bool {
    if action.is_some_and(|a| a != kind) {
        return false;
    }
    let w = word.trim().to_lowercase();
    w.is_empty() || who.to_lowercase().contains(&w) || channel.to_lowercase().contains(&w)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    /// unix seconds.
    pub at: i64,
    pub platform: Platform,
    pub channel: String,
    pub kind: Kind,
    /// who it was done to; empty for a whole-chat clear or a line whose author is not known.
    pub who: String,
    /// "banned", "timed out 10m", "deleted", "cleared" — already in the reader's language.
    pub label: String,
}

#[derive(Default)]
pub struct Log {
    rows: VecDeque<Act>,
}

impl Log {
    /// oldest first.
    pub fn rows(&self) -> impl Iterator<Item = &Act> {
        self.rows.iter()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// file one action. false = a twin of one just filed (both of twitch's legs, or a redelivery).
    pub fn push(&mut self, a: Act) -> bool {
        let twin = self.rows.iter().rev().take(TWIN_LOOK).any(|r| {
            r.platform == a.platform
                && r.channel.eq_ignore_ascii_case(&a.channel)
                && r.who.eq_ignore_ascii_case(&a.who)
                && r.label == a.label
                && (a.at - r.at).abs() <= TWIN_SECS
        });
        if twin {
            return false;
        }
        let room = |r: &Act| r.platform == a.platform && r.channel.eq_ignore_ascii_case(&a.channel);
        if self.rows.iter().filter(|r| room(r)).count() >= PER_CHANNEL {
            if let Some(i) = self.rows.iter().position(room) {
                self.rows.remove(i);
            }
        }
        self.rows.push_back(a);
        if self.rows.len() > TOTAL {
            self.rows.pop_front();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(room: &str, who: &str, label: &str, at: i64) -> Act {
        Act {
            at,
            platform: Platform::Twitch,
            channel: room.into(),
            kind: Kind::Ban,
            who: who.into(),
            label: label.into(),
        }
    }

    #[test]
    fn a_repeat_inside_two_seconds_is_one_action() {
        let mut l = Log::default();
        assert!(l.push(act("c", "Troll", "banned", 100)));
        assert!(!l.push(act("c", "troll", "banned", 101)));
        // later, a different kind, or another room: a new action
        assert!(l.push(act("c", "troll", "banned", 110)));
        assert!(l.push(act("c", "troll", "timed out 10m", 111)));
        assert!(l.push(act("d", "troll", "timed out 10m", 111)));
        assert_eq!(l.len(), 4);
    }

    #[test]
    fn a_busy_room_cannot_push_another_rooms_history_out() {
        let mut l = Log::default();
        l.push(act("quiet", "a", "banned", 1));
        for i in 0..(PER_CHANNEL as i64 + 50) {
            l.push(act("busy", &format!("u{i}"), "banned", 10 + i * 10));
        }
        let busy = l.rows().filter(|r| r.channel == "busy").count();
        assert_eq!(busy, PER_CHANNEL, "the busy room keeps its newest 500");
        assert!(
            l.rows().any(|r| r.channel == "quiet"),
            "the quiet room kept its one"
        );
        assert!(l.rows().any(|r| r.who == format!("u{}", PER_CHANNEL + 49)));
        assert!(!l.rows().any(|r| r.who == "u0"));
    }

    #[test]
    fn the_whole_log_stays_under_its_cap() {
        let mut l = Log::default();
        for i in 0..(TOTAL as i64 + 30) {
            l.push(act(&format!("room{i}"), "x", "banned", i * 10));
        }
        assert_eq!(l.len(), TOTAL);
        assert_eq!(l.rows().next().unwrap().channel, "room30");
    }

    #[test]
    fn the_filter_keeps_what_the_extensions_filter_keeps() {
        // the extension's cases: bans, timeouts and deletes of alice, bob, carol in two rooms
        let log = [
            (Kind::Ban, "alice", "chan1"),
            (Kind::Timeout, "bob", "chan1"),
            (Kind::Delete, "carol", "chan2"),
            (Kind::Ban, "bob", "chan2"),
        ];
        let n = |a, w| log.iter().filter(|(k, u, c)| keep(*k, u, c, a, w)).count();
        assert_eq!(n(None, ""), 4, "nothing asked keeps all");
        assert_eq!(n(None, "   "), 4, "a blank word is no word");
        assert_eq!(n(Some(Kind::Ban), ""), 2);
        assert_eq!(n(Some(Kind::Delete), ""), 1);
        assert_eq!(n(None, "bob"), 2, "the word is in who");
        assert_eq!(n(None, "chan2"), 2, "or in the room");
        assert_eq!(n(None, "BOB"), 2, "case is ignored");
        assert_eq!(n(Some(Kind::Ban), "bob"), 1, "action and word both hold");
        assert_eq!(n(Some(Kind::Timeout), "carol"), 0);
        assert_eq!(n(None, "zed"), 0);
    }

    #[test]
    fn the_action_cycles_through_ban_timeout_delete_and_back_to_all() {
        let mut a = None;
        let mut seen = Vec::new();
        for _ in 0..4 {
            a = cycle(a);
            seen.push(a);
        }
        assert_eq!(
            seen,
            [
                Some(Kind::Ban),
                Some(Kind::Timeout),
                Some(Kind::Delete),
                None
            ]
        );
        assert_eq!(cycle(Some(Kind::Clear)), None);
    }
}
