//! the mod log: who a mod removed from a room, and how. what twitch's CLEARCHAT / CLEARMSG and
//! kick's moderation frames say — a name, what happened, for how long — and never the removed line's text.
//! kick names the mod in its own frame. twitch's chat never does: the mod comes from heatsync's mod log
//! watch (`modlog:action`, pushed to a moderator's own sockets, [`Named`]), before or after the chat's
//! echo of the action, and an unban or a lifted timeout (no echo at all) is a row of its own.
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
/// a frame and the echo of its action meet when they come this many seconds apart.
const NAME_SECS: i64 = 15;
/// frames waiting for their echo, the newest kept.
const TOLD: usize = 32;

/// what an action was: the site's filter names (ban, timeout, delete); a whole-chat clear is none of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ban,
    Timeout,
    Delete,
    Clear,
    /// an unban or a lifted timeout: only the mod log watch tells of one.
    Unban,
}

impl Kind {
    /// the word the filter shows and the site's select uses.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Ban => "ban",
            Kind::Timeout => "timeout",
            Kind::Delete => "delete",
            Kind::Clear => "clear",
            Kind::Unban => "unban",
        }
    }
}

/// the filter's next action: all → ban → timeout → delete → unban → all. a clear is never picked.
pub fn cycle(now: Option<Kind>) -> Option<Kind> {
    match now {
        None => Some(Kind::Ban),
        Some(Kind::Ban) => Some(Kind::Timeout),
        Some(Kind::Timeout) => Some(Kind::Delete),
        Some(Kind::Delete) => Some(Kind::Unban),
        Some(Kind::Unban | Kind::Clear) => None,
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
    /// the moderator's login, lowercase; empty when the platform did not say (and no frame has yet).
    pub by: String,
}

/// twitch's own word on who did an action (`modlog:action`): the mod, the person it was done to, when.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    /// the room's login, lowercase.
    pub channel: String,
    pub kind: Kind,
    /// who it was done to, lowercase; empty for a deleted line whose author the frame does not name.
    pub target: String,
    /// the moderator's login, lowercase.
    pub by: String,
    /// unix seconds.
    pub at: i64,
    /// an unban or a lifted timeout is a row of its own and says what it was; empty for the rest, which
    /// name the row their echo wrote.
    pub label: String,
}

/// what a [`Named`] did to the log.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// a new row (an unban, a lifted timeout): show it.
    Row(Act),
    /// the row its echo wrote now names the mod: show it again.
    Named(Act),
    /// no echo yet: held for it.
    Held,
    /// one already filed.
    Twin,
}

#[derive(Default)]
pub struct Log {
    rows: VecDeque<Act>,
    told: Vec<Named>,
}

/// does this frame name this action? the same room and kind, and the same person (a deleted line whose
/// author either side does not know matches any author).
fn fits(kind: Kind, channel: &str, who: &str, n: &Named) -> bool {
    n.kind == kind
        && n.channel.eq_ignore_ascii_case(channel)
        && (who.eq_ignore_ascii_case(&n.target)
            || (kind == Kind::Delete && (who.is_empty() || n.target.is_empty())))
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

    /// file one action. false = a twin of one just filed (both of twitch's legs, or a redelivery). a twitch
    /// action that names no mod takes the one a frame told a moment ago, when one did.
    pub fn push(&mut self, mut a: Act) -> bool {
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
        if a.by.is_empty() && a.platform == Platform::Twitch {
            if let Some(i) = self.told.iter().position(|n| {
                fits(a.kind, &a.channel, &a.who, n) && (a.at - n.at).abs() <= NAME_SECS
            }) {
                a.by = self.told.remove(i).by;
            }
        }
        self.rows.push_back(a);
        if self.rows.len() > TOTAL {
            self.rows.pop_front();
        }
        true
    }

    /// twitch's frame on who did an action, `now` in unix seconds. a lifted ban or timeout is filed as a row
    /// of its own; any other names the newest row of the same room and person that has no mod yet, or waits
    /// (a few seconds) for the row it belongs to.
    pub fn heard(&mut self, mut n: Named, now: i64) -> Heard {
        n.at = n.at.min(now);
        if n.kind == Kind::Unban {
            let act = Act {
                at: n.at,
                platform: Platform::Twitch,
                channel: n.channel,
                kind: Kind::Unban,
                who: n.target,
                label: n.label,
                by: n.by,
            };
            return if self.push(act.clone()) {
                Heard::Row(act)
            } else {
                Heard::Twin
            };
        }
        if let Some(r) = self.rows.iter_mut().rev().take(TOLD * 4).find(|r| {
            r.platform == Platform::Twitch
                && r.by.is_empty()
                && fits(r.kind, &r.channel, &r.who, &n)
                && (r.at - n.at).abs() <= NAME_SECS
        }) {
            r.by = n.by;
            return Heard::Named(r.clone());
        }
        self.told.retain(|t| now - t.at <= NAME_SECS);
        if self.told.len() >= TOLD {
            self.told.remove(0);
        }
        self.told.push(n);
        Heard::Held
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
            by: String::new(),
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
    fn the_action_cycles_through_ban_timeout_delete_unban_and_back_to_all() {
        let mut a = None;
        let mut seen = Vec::new();
        for _ in 0..5 {
            a = cycle(a);
            seen.push(a);
        }
        assert_eq!(
            seen,
            [
                Some(Kind::Ban),
                Some(Kind::Timeout),
                Some(Kind::Delete),
                Some(Kind::Unban),
                None
            ]
        );
        assert_eq!(cycle(Some(Kind::Clear)), None);
    }

    fn named(room: &str, kind: Kind, target: &str, by: &str, at: i64) -> Named {
        Named {
            channel: room.into(),
            kind,
            target: target.into(),
            by: by.into(),
            at,
            label: if kind == Kind::Unban {
                "unbanned".into()
            } else {
                String::new()
            },
        }
    }

    #[test]
    fn a_frame_after_the_echo_names_the_mod_on_the_row_the_echo_wrote() {
        let mut l = Log::default();
        l.push(act("c", "Troll", "banned", 100));
        // another room, another person, another kind and a frame too late are never the one
        for n in [
            named("d", Kind::Ban, "troll", "m", 100),
            named("c", Kind::Ban, "other", "m", 100),
            named("c", Kind::Timeout, "troll", "m", 100),
            named("c", Kind::Ban, "troll", "m", 100 + NAME_SECS + 1),
        ] {
            assert_eq!(l.heard(n, 200), Heard::Held);
        }
        match l.heard(named("C", Kind::Ban, "troll", "modman", 101), 102) {
            Heard::Named(a) => assert_eq!((a.who.as_str(), a.by.as_str()), ("Troll", "modman")),
            h => panic!("{h:?}"),
        }
        assert_eq!(l.rows().next().unwrap().by, "modman");
        // a row is named once: a second frame for it waits
        assert_eq!(
            l.heard(named("c", Kind::Ban, "troll", "other", 101), 102),
            Heard::Held
        );
        assert_eq!(l.rows().next().unwrap().by, "modman");
    }

    #[test]
    fn a_frame_before_the_echo_waits_and_names_the_row_when_it_comes() {
        let mut l = Log::default();
        assert_eq!(
            l.heard(named("c", Kind::Ban, "troll", "modman", 100), 100),
            Heard::Held
        );
        assert!(l.push(act("c", "Troll", "banned", 101)));
        assert_eq!(l.rows().next().unwrap().by, "modman");
        // spent: the next echo of the same person is not named by it
        assert!(l.push(act("c", "Troll", "banned", 140)));
        assert_eq!(l.rows().nth(1).unwrap().by, "");
        // a frame that waited past the window names nothing
        assert_eq!(
            l.heard(named("c", Kind::Ban, "late", "m", 100), 100),
            Heard::Held
        );
        assert!(l.push(act("c", "late", "banned", 100 + NAME_SECS + 1)));
        assert_eq!(l.rows().nth(2).unwrap().by, "");
    }

    #[test]
    fn a_deleted_line_that_names_no_author_is_named_by_room_alone() {
        let mut l = Log::default();
        l.push(Act {
            kind: Kind::Delete,
            ..act("c", "", "deleted", 100)
        });
        assert!(matches!(
            l.heard(named("c", Kind::Delete, "someone", "modman", 100), 100),
            Heard::Named(_)
        ));
        l.push(Act {
            kind: Kind::Delete,
            ..act("c", "bob", "deleted", 200)
        });
        assert!(matches!(
            l.heard(named("c", Kind::Delete, "", "modman", 200), 200),
            Heard::Named(_)
        ));
        l.push(Act {
            kind: Kind::Delete,
            ..act("c", "bob", "deleted", 300)
        });
        assert_eq!(
            l.heard(named("c", Kind::Delete, "carol", "modman", 300), 300),
            Heard::Held
        );
    }

    #[test]
    fn an_unban_is_a_row_of_its_own_once() {
        let mut l = Log::default();
        match l.heard(named("c", Kind::Unban, "troll", "modman", 100), 100) {
            Heard::Row(a) => {
                assert_eq!(
                    (a.kind, a.who.as_str(), a.by.as_str(), a.label.as_str()),
                    (Kind::Unban, "troll", "modman", "unbanned")
                );
            }
            h => panic!("{h:?}"),
        }
        assert_eq!(
            l.heard(named("c", Kind::Unban, "troll", "modman", 101), 101),
            Heard::Twin
        );
        assert_eq!(l.len(), 1);
    }

    #[test]
    fn a_frame_never_names_a_kick_row_and_never_reaches_into_the_future() {
        let mut l = Log::default();
        l.push(Act {
            platform: Platform::Kick,
            ..act("c", "troll", "banned", 100)
        });
        assert_eq!(
            l.heard(named("c", Kind::Ban, "troll", "modman", 100), 100),
            Heard::Held
        );
        assert_eq!(l.rows().next().unwrap().by, "");
        // a frame stamped far ahead of now counts as now
        let mut l = Log::default();
        l.push(act("c", "troll", "banned", 100));
        assert!(matches!(
            l.heard(named("c", Kind::Ban, "troll", "m", 9_999_999), 105),
            Heard::Named(_)
        ));
    }

    #[test]
    fn what_waits_for_an_echo_is_bounded() {
        let mut l = Log::default();
        for i in 0..100 {
            l.heard(named("c", Kind::Ban, &format!("u{i}"), "m", 100), 100);
        }
        assert!(l.told.len() <= TOLD);
    }
}
