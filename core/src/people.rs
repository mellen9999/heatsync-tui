//! the people you silenced: blocked (their lines are gone), muted (the line stays, the words go,
//! for a while or for good). one law for the tui, kept the way the desktop app keeps it: a person
//! is `twitch:bob` (met on one platform) or a bare `bob` (everywhere), and the file is the desktop's
//! `filters` file: `block <key>` and `mute <key> <ms-or-->` lines, every other line kept as it is.

use crate::Platform;
use std::collections::{BTreeMap, BTreeSet};

/// a day, like the desktop (`/mute bob` with no length).
pub const DEFAULT_MUTE_MS: i64 = 24 * 3600 * 1000;
/// the longest mute `/mute` takes, in seconds: a year.
pub const MAX_SPAN: u64 = 365 * 86400;
/// a hostile or huge file must not grow the lists without bound.
const MAX_NAMES: usize = 5000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct People {
    blocks: BTreeSet<String>,
    mutes: BTreeMap<String, Option<i64>>,
    /// lines of the file that are not ours (rules, bans reasons...), written back untouched.
    keep: Vec<String>,
    /// the `rules` line: the word rules as JSON (see `rules`), kept and written back as it is.
    rules: String,
}

fn name_of(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

fn platform_of(s: &str) -> Option<Platform> {
    match s {
        "twitch" => Some(Platform::Twitch),
        "kick" => Some(Platform::Kick),
        "youtube" | "yt" => Some(Platform::Youtube),
        _ => None,
    }
}

/// `@Bob` → `bob`.
pub fn key(name: &str) -> String {
    name.trim().trim_start_matches('@').to_lowercase()
}

/// a typed name, if it is a plausible login (the desktop's rule).
pub fn login(w: &str) -> Option<String> {
    let n = w.trim_start_matches('@').to_lowercase();
    (!n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c)))
        .then_some(n)
}

/// a person as the lists keep them: on the platform they were met (`twitch:bob`), bare when the
/// platform is unknown. a key that already names a platform is left as it is.
pub fn ukey(p: Option<Platform>, who: &str) -> String {
    let k = key(who);
    match p {
        Some(p) if split(&k).0.is_none() => format!("{}:{k}", name_of(p)),
        _ => k,
    }
}

/// a key's platform and bare name.
pub fn split(k: &str) -> (Option<Platform>, &str) {
    match k
        .split_once(':')
        .and_then(|(p, n)| Some((platform_of(p)?, n)))
    {
        Some((p, n)) => (Some(p), n),
        None => (None, k),
    }
}

/// `90`, `30s`, `10m`, `2h`, `3d` → seconds.
pub fn span(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase();
    let (num, mult) = match s.chars().last()? {
        'd' => (&s[..s.len() - 1], 86400),
        'h' => (&s[..s.len() - 1], 3600),
        'm' => (&s[..s.len() - 1], 60),
        's' => (&s[..s.len() - 1], 1),
        c if c.is_ascii_digit() => (&s[..], 1),
        _ => return None,
    };
    num.parse::<u64>().ok()?.checked_mul(mult)
}

impl People {
    /// `who` as kept: a platform key also meets a bare entry of the same name.
    pub fn muted(&self, who: &str, now: i64) -> bool {
        let live = |k: &str| {
            self.mutes
                .get(k)
                .is_some_and(|exp| exp.is_none_or(|e| e > now))
        };
        live(who) || (split(who).0.is_some() && live(split(who).1))
    }

    pub fn blocked(&self, who: &str) -> bool {
        self.blocks.contains(who) || (split(who).0.is_some() && self.blocks.contains(split(who).1))
    }

    /// a person met on `p`, by their login.
    pub fn is_muted(&self, p: Platform, login: &str, now: i64) -> bool {
        !self.mutes.is_empty() && self.muted(&ukey(Some(p), login), now)
    }

    pub fn is_blocked(&self, p: Platform, login: &str) -> bool {
        !self.blocks.is_empty() && self.blocked(&ukey(Some(p), login))
    }

    /// when the soonest timed mute ends, so the view can be redone then.
    pub fn next_expiry(&self, now: i64) -> Option<i64> {
        self.mutes
            .values()
            .flatten()
            .copied()
            .filter(|&e| e > now)
            .min()
    }

    pub fn mute(&mut self, who: &str, until: Option<i64>) -> bool {
        let k = key(who);
        if k.is_empty() || (self.mutes.len() >= MAX_NAMES && !self.mutes.contains_key(&k)) {
            return false;
        }
        self.mutes.insert(k, until);
        true
    }

    /// lifting a platform's entry lifts a bare one of the name too. true = something was lifted.
    pub fn unmute(&mut self, who: &str) -> bool {
        let k = key(who);
        let bare = split(&k).0.is_some().then(|| split(&k).1.to_owned());
        let gone = self.mutes.remove(&k).is_some();
        bare.is_some_and(|b| self.mutes.remove(&b).is_some()) || gone
    }

    /// drop mutes that ran out. true = something changed.
    pub fn prune(&mut self, now: i64) -> bool {
        let n = self.mutes.len();
        self.mutes.retain(|_, e| e.is_none_or(|e| e > now));
        self.mutes.len() != n
    }

    /// false = already blocked (or the list is full).
    pub fn block(&mut self, who: &str) -> bool {
        let k = key(who);
        !k.is_empty()
            && (self.blocks.len() < MAX_NAMES || self.blocks.contains(&k))
            && self.blocks.insert(k)
    }

    pub fn unblock(&mut self, who: &str) -> bool {
        let k = key(who);
        let bare = split(&k).0.is_some().then(|| split(&k).1.to_owned());
        let gone = self.blocks.remove(&k);
        bare.is_some_and(|b| self.blocks.remove(&b)) || gone
    }

    /// the word rules as the file holds them (JSON), empty = none.
    pub fn rules_text(&self) -> &str {
        &self.rules
    }

    pub fn set_rules_text(&mut self, t: String) {
        self.rules = t;
    }

    pub fn blocks(&self) -> Vec<String> {
        self.blocks.iter().cloned().collect()
    }

    pub fn mutes(&self) -> Vec<String> {
        self.mutes.keys().cloned().collect()
    }

    /// the file in. `sblock` / `smute` are the desktop's account-synced twins: kept as plain ones.
    pub fn parse(s: &str) -> Self {
        let mut p = Self::default();
        for l in s.lines() {
            let (kind, rest) = l.split_once(' ').unwrap_or((l, ""));
            match kind {
                "block" | "sblock" => _ = p.block(rest),
                "rules" => p.rules = rest.trim().to_owned(),
                "mute" | "smute" => {
                    let (name, until) = rest.rsplit_once(' ').unwrap_or((rest, "-"));
                    p.mute(name, until.parse().ok());
                }
                _ if !l.trim().is_empty() => p.keep.push(l.to_owned()),
                _ => {}
            }
        }
        p
    }

    pub fn render(&self) -> String {
        let mut s = String::new();
        for l in &self.keep {
            s.push_str(l);
            s.push('\n');
        }
        if !self.rules.is_empty() {
            s.push_str(&format!("rules {}\n", self.rules));
        }
        for b in &self.blocks {
            s.push_str(&format!("block {b}\n"));
        }
        for (name, until) in &self.mutes {
            match until {
                Some(e) => s.push_str(&format!("mute {name} {e}\n")),
                None => s.push_str(&format!("mute {name} -\n")),
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_kept_on_the_platform_they_were_met() {
        assert_eq!(ukey(Some(Platform::Twitch), "@Bob"), "twitch:bob");
        assert_eq!(ukey(Some(Platform::Kick), "twitch:bob"), "twitch:bob");
        assert_eq!(ukey(None, "Bob"), "bob");
        assert_eq!(split("kick:bob"), (Some(Platform::Kick), "bob"));
        assert_eq!(split("bob"), (None, "bob"));
    }

    #[test]
    fn a_block_or_mute_is_for_one_platform_and_a_bare_one_meets_every_platform() {
        let mut p = People::default();
        p.block("twitch:troll");
        assert!(p.is_blocked(Platform::Twitch, "Troll"));
        assert!(!p.is_blocked(Platform::Kick, "troll"));
        p.mute("bob", None);
        assert!(p.is_muted(Platform::Kick, "bob", 0));
        assert!(p.is_muted(Platform::Twitch, "BOB", 0));
    }

    #[test]
    fn a_timed_mute_ends_and_is_pruned() {
        let mut p = People::default();
        p.mute("twitch:bob", Some(1000));
        assert!(p.muted("twitch:bob", 999));
        assert!(!p.muted("twitch:bob", 1000));
        assert_eq!(p.next_expiry(0), Some(1000));
        assert!(p.prune(1000));
        assert!(p.mutes().is_empty());
    }

    #[test]
    fn lifting_a_platform_entry_lifts_the_bare_one_too() {
        let mut p = People::default();
        p.mute("bob", None);
        p.block("bob");
        assert!(p.unmute("twitch:bob"));
        assert!(p.unblock("twitch:bob"));
        assert!(!p.unblock("twitch:bob"));
    }

    #[test]
    fn the_file_round_trips_and_keeps_lines_that_are_not_ours() {
        let mut p = People::default();
        p.block("twitch:troll");
        p.mute("kick:bob", Some(5));
        p.mute("al", None);
        p.set_rules_text("[]".into());
        let text = format!("hide spoilers\n{}", p.render());
        let q = People::parse(&text);
        assert_eq!(q.render(), text);
        assert!(q.blocked("twitch:troll") && q.muted("al", 0) && q.muted("kick:bob", 4));
        assert_eq!(People::parse("sblock x\nsmute y -\n").blocks(), ["x"]);
    }

    #[test]
    fn the_lists_are_bounded() {
        let mut p = People::default();
        for i in 0..MAX_NAMES + 10 {
            p.block(&format!("u{i}"));
            p.mute(&format!("u{i}"), None);
        }
        assert_eq!((p.blocks().len(), p.mutes().len()), (MAX_NAMES, MAX_NAMES));
    }

    #[test]
    fn lengths_read_like_the_desktops() {
        assert_eq!(span("10m"), Some(600));
        assert_eq!(span("2H"), Some(7200));
        assert_eq!(span("90"), Some(90));
        assert_eq!(span("soon"), None);
        assert_eq!(login("@Bob"), Some("bob".into()));
        assert_eq!(login("a b"), None);
    }
}
