//! channels followed on this machine for live lines only, with no heatsync account behind them: a twitch login or a
//! kick slug (`/follow` on a name heatsync has no account for, the line `/kickfollows` takes). the went-live and
//! switched-to rows read them like any follow (`devlive`); nothing about a channel is kept but its name, only on this
//! machine, and a login to heatsync never takes one off (they have no heatsync id to move). pure: the file and the
//! reads are the tui's. one line a channel in the file: `platform<TAB>login`.

use crate::livedots::askable;
use crate::Platform;

/// how many a machine holds: the same cap as the follows kept here.
pub const CAP: usize = crate::localfollows::CAP;

#[derive(Debug, PartialEq)]
pub enum Added {
    New,
    Have,
    Full,
    /// not a name the live check reads (twitch and kick only).
    Bad,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Watch {
    list: Vec<(Platform, String)>,
}

impl Watch {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn list(&self) -> &[(Platform, String)] {
        &self.list
    }

    pub fn has(&self, p: Platform, login: &str) -> bool {
        self.list
            .iter()
            .any(|(q, l)| *q == p && l.eq_ignore_ascii_case(login))
    }

    pub fn add(&mut self, p: Platform, login: &str) -> Added {
        let login = login.trim().trim_start_matches('@').to_lowercase();
        if !matches!(p, Platform::Twitch | Platform::Kick) || !askable(p, &login) {
            return Added::Bad;
        }
        if self.has(p, &login) {
            return Added::Have;
        }
        if self.list.len() >= CAP {
            return Added::Full;
        }
        self.list.push((p, login));
        Added::New
    }

    /// true when it was there.
    pub fn remove(&mut self, p: Platform, login: &str) -> bool {
        let n = self.list.len();
        self.list
            .retain(|(q, l)| !(*q == p && l.eq_ignore_ascii_case(login)));
        self.list.len() != n
    }

    /// the file: whatever is not well formed is dropped, repeats keep the first, no more than the cap is read.
    pub fn parse(text: &str) -> Watch {
        let mut w = Watch::default();
        for line in text.lines() {
            let Some((p, login)) = line.split_once('\t') else {
                continue;
            };
            let p = match p {
                "twitch" => Platform::Twitch,
                "kick" => Platform::Kick,
                _ => continue,
            };
            w.add(p, login);
        }
        w
    }

    pub fn render(&self) -> String {
        self.list
            .iter()
            .map(|(p, l)| format!("{}\t{l}\n", p.id()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junk_in_the_file_is_dropped_and_the_rest_keeps_its_order() {
        let w = Watch::parse(
            "twitch\tShroud\nkick\tsome-slug\nyoutube\t@x\ntwitch\tbad name\nnope\nkick\tsome-slug\ntwitch\t\n",
        );
        assert_eq!(
            w.list(),
            [
                (Platform::Twitch, "shroud".to_string()),
                (Platform::Kick, "some-slug".to_string())
            ]
        );
        assert!(Watch::parse("").is_empty());
    }

    #[test]
    fn add_remove_and_the_cap() {
        let mut w = Watch::default();
        assert_eq!(w.add(Platform::Kick, "@Xqc"), Added::New);
        assert_eq!(w.add(Platform::Kick, "xqc"), Added::Have);
        assert_eq!(w.add(Platform::Twitch, "xqc"), Added::New);
        assert_eq!(w.add(Platform::Twitch, "../x"), Added::Bad);
        assert_eq!(w.add(Platform::Youtube, "x"), Added::Bad);
        assert!(w.remove(Platform::Kick, "XQC") && !w.remove(Platform::Kick, "xqc"));
        for i in 0..CAP {
            w.add(Platform::Twitch, &format!("u{i}"));
        }
        assert_eq!(w.len(), CAP);
        assert_eq!(w.add(Platform::Twitch, "one_more"), Added::Full);
        assert_eq!(Watch::parse(&w.render()), w);
    }
}
