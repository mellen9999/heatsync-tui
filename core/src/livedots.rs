//! which open channels are live, for the mark on their tab (the extension's and the desktop app's live
//! dot): heatsync's public live-status answer for twitch and kick, and a go-live or sign-off the moment
//! the socket says so. pure: no screen, no network.

use crate::Platform;
use std::collections::HashSet;

/// the live channels, by platform and lowercase name.
#[derive(Debug, Default)]
pub struct Live(HashSet<(Platform, String)>);

impl Live {
    pub fn has(&self, p: Platform, name: &str) -> bool {
        self.0.contains(&(p, name.to_lowercase()))
    }

    /// true when it changed.
    pub fn set(&mut self, p: Platform, name: &str, on: bool) -> bool {
        let k = (p, name.to_lowercase());
        if on {
            self.0.insert(k)
        } else {
            self.0.remove(&k)
        }
    }

    /// one answer: of the names asked, the ones it names are live and the rest are not. true when it
    /// changed.
    pub fn answer(&mut self, p: Platform, asked: &[String], live: &[String]) -> bool {
        let mut changed = false;
        for a in asked {
            changed |= self.set(p, a, live.iter().any(|l| l.eq_ignore_ascii_case(a)));
        }
        changed
    }

    /// only channels still open keep a mark. true when one went.
    pub fn keep(&mut self, open: impl Fn(Platform, &str) -> bool) -> bool {
        let n = self.0.len();
        self.0.retain(|(p, k)| open(*p, k));
        self.0.len() != n
    }

    /// the live names of `p`, for an ask that keeps a name the server could not check.
    pub fn names(&self, p: Platform) -> Vec<String> {
        let mut v: Vec<String> = self
            .0
            .iter()
            .filter(|(q, _)| *q == p)
            .map(|(_, k)| k.clone())
            .collect();
        v.sort();
        v
    }
}

/// what the server reads: a twitch login (letters, digits, `_`, up to 25), a kick slug (letters, digits,
/// `_`, `-`, up to 25). youtube has no live-status ask.
pub fn askable(p: Platform, name: &str) -> bool {
    let ok = |b: u8, dash: bool| b.is_ascii_alphanumeric() || b == b'_' || (dash && b == b'-');
    (1..=25).contains(&name.len())
        && match p {
            Platform::Twitch => name.bytes().all(|b| ok(b, false)),
            Platform::Kick => name.bytes().all(|b| ok(b, true)),
            Platform::Youtube => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_marks_the_asked_names_it_lists_and_clears_the_rest_it_asked() {
        let mut l = Live::default();
        l.set(Platform::Twitch, "Other", true);
        let asked = ["xqc".to_string(), "forsen".to_string()];
        assert!(l.answer(Platform::Twitch, &asked, &["XQC".into()]));
        assert!(l.has(Platform::Twitch, "xqc") && !l.has(Platform::Twitch, "forsen"));
        assert!(
            l.has(Platform::Twitch, "other"),
            "a name not asked is left alone"
        );
        assert!(!l.has(Platform::Kick, "xqc"), "a platform is its own");
        assert!(
            !l.answer(Platform::Twitch, &asked, &["xqc".into()]),
            "same answer, no change"
        );
        assert!(l.answer(Platform::Twitch, &asked, &[]), "gone offline");
        assert!(!l.has(Platform::Twitch, "xqc"));
    }

    #[test]
    fn a_closed_tab_loses_its_mark_and_a_socket_word_moves_it_at_once() {
        let mut l = Live::default();
        assert!(l.set(Platform::Kick, "trainwreck", true));
        assert!(!l.set(Platform::Kick, "TRAINWRECK", true));
        assert_eq!(l.names(Platform::Kick), ["trainwreck"]);
        assert!(!l.keep(|_, _| true));
        assert!(l.keep(|_, _| false));
        assert!(!l.has(Platform::Kick, "trainwreck"));
    }

    #[test]
    fn only_names_the_server_reads_are_asked() {
        assert!(askable(Platform::Twitch, "xqc_2"));
        assert!(!askable(Platform::Twitch, "a-b"), "no dash on twitch");
        assert!(askable(Platform::Kick, "a-b"));
        assert!(!askable(Platform::Twitch, ""));
        assert!(!askable(Platform::Twitch, &"a".repeat(26)));
        assert!(
            !askable(Platform::Twitch, "x,y"),
            "a comma would split the ask"
        );
        assert!(!askable(Platform::Youtube, "@x"));
    }
}
