//! a run of timeouts and bans in one tab, folded into one row like the desktop's (and
//! chatterino's "combine timeouts"): `▸ 5 people timed out`, opened with enter in the message
//! cursor to say who and for how long. only the mod-action rows (a person timed out or banned)
//! join a run; a normal chat line between them ends it. what a run keeps is bounded, and the
//! words it came from are cleaned (names are a stranger's).

use crate::i18n::{tr, trf};

/// lines a run keeps to show when opened; more still count, they just are not listed.
pub const MAX_LINES: usize = 200;
/// distinct names kept to count people once.
const MAX_NAMES: usize = 200;
const LINE_CHARS: usize = 120;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    names: Vec<Box<str>>,
    lines: Vec<Box<str>>,
    /// people timed out or banned (a name seen twice counts once, while the names fit).
    people: u32,
    bans: u32,
    /// listed under the header.
    pub open: bool,
}

fn clean(s: &str) -> Box<str> {
    s.chars()
        .filter(|c| !c.is_control())
        .take(LINE_CHARS)
        .collect::<String>()
        .into()
}

impl Run {
    /// one person's timeout (`ban` = no end) and the line that says it.
    pub fn new(who: &str, line: &str, ban: bool) -> Run {
        Run {
            names: vec![clean(&who.to_lowercase())],
            lines: vec![clean(line)],
            people: 1,
            bans: u32::from(ban),
            open: false,
        }
    }

    /// two or more events: the row is a header now.
    pub fn many(&self) -> bool {
        self.lines.len() > 1 || self.people > 1
    }

    /// `other` is a run of one: its person joins this one.
    pub fn add(&mut self, other: &Run) {
        self.bans += other.bans;
        let name = other.names.first();
        // the same person again: one more line, not one more person
        if !name.is_some_and(|n| self.names.contains(n)) {
            self.people = self.people.saturating_add(1);
            if let Some(n) = name.filter(|_| self.names.len() < MAX_NAMES) {
                self.names.push(n.clone());
            }
        }
        if self.lines.len() < MAX_LINES {
            self.lines.extend(other.lines.iter().cloned());
        }
    }

    /// red once anyone was banned, green while all were timeouts.
    pub fn red(&self) -> bool {
        self.bans > 0
    }

    pub fn header(&self) -> String {
        let n = self.people.to_string();
        match (self.bans, self.people) {
            (0, 1) => tr("runs.one_timed_out").to_string(),
            (0, _) => trf("runs.many_timed_out", &[("n", &n)]),
            (b, p) if b >= p && p == 1 => tr("runs.one_banned").to_string(),
            (b, p) if b >= p => trf("runs.many_banned", &[("n", &n)]),
            (_, 1) => tr("runs.one_timed_out_or_banned").to_string(),
            _ => trf("runs.many_timed_out_or_banned", &[("n", &n)]),
        }
    }

    /// the events listed when open.
    pub fn lines(&self) -> &[Box<str>] {
        &self.lines
    }

    /// people the list does not show (a storm past [`MAX_LINES`]).
    pub fn unlisted(&self) -> usize {
        (self.people as usize).saturating_sub(self.lines.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeout(who: &str) -> Run {
        Run::new(who, &format!("{who} timed out 60s"), false)
    }

    #[test]
    fn one_event_is_alone_and_three_make_a_run() {
        let mut r = timeout("bob");
        assert!(!r.many());
        r.add(&timeout("cat"));
        r.add(&timeout("dan"));
        assert!(r.many());
        assert_eq!(r.header(), "3 people timed out");
        assert_eq!(r.lines().len(), 3);
    }

    #[test]
    fn bans_change_the_words_and_the_ink() {
        let mut r = Run::new("bob", "bob banned", true);
        r.add(&Run::new("cat", "cat banned", true));
        assert_eq!(r.header(), "2 people banned");
        r.add(&timeout("dan"));
        assert_eq!(r.header(), "3 people timed out or banned");
        assert!(r.red());
    }

    #[test]
    fn the_same_person_twice_is_one_person() {
        let mut r = timeout("Bob");
        r.add(&timeout("bob"));
        assert_eq!(r.header(), "1 person timed out");
        assert!(r.many(), "two lines still fold");
    }

    #[test]
    fn a_storm_is_bounded_and_says_how_many_it_did_not_list() {
        let mut r = timeout("u0");
        for i in 1..5000 {
            r.add(&timeout(&format!("u{i}")));
        }
        assert_eq!(r.lines().len(), MAX_LINES);
        assert_eq!(r.unlisted(), 4800);
        assert!(r.names.len() <= MAX_NAMES);
    }

    #[test]
    fn a_hostile_name_cannot_forge_lines_or_run_long() {
        let r = Run::new(
            "x\ny",
            &format!("evil\n  bob timed out{}", "z".repeat(10_000)),
            false,
        );
        assert!(!r.lines()[0].contains('\n'));
        assert!(r.lines()[0].chars().count() <= LINE_CHARS);
    }
}
