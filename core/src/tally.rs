//! a channel tab's stream stats (the extension's stream-stats.js, the desktop's /summary): lines, chatters,
//! mentions and the busiest second, counted from when this run first saw the tab's chat and started over
//! when the channel goes live, with the top chatters and emotes. going offline marks it ended (the count is
//! the stream's recap). bounded: past 5000 chatters the smallest are dropped (the count then says "at
//! least"), past 2000 emotes the rarest.

use std::collections::HashMap;

/// how many of each top list are shown.
pub const TOP: usize = 5;
const MAX_CHATTERS: usize = 5000;
const KEEP_CHATTERS: usize = 1000;
const MAX_EMOTES: usize = 2000;
const KEEP_EMOTES: usize = 500;
/// the words of a line looked at for emotes, and the longest word that can be one.
pub const MAX_WORDS: usize = 50;
pub const MAX_WORD: usize = 30;

#[derive(Debug, Default, Clone)]
pub struct Tally {
    pub msgs: u64,
    pub mentions: u64,
    /// when counting began (unix ms).
    pub since_ms: u64,
    /// the most lines in one second.
    pub peak: u32,
    /// the channel went offline after counting began: this is the stream's recap.
    pub ended: bool,
    sec: u64,
    in_sec: u32,
    chatters: HashMap<Box<str>, u32>,
    /// chatters seen before a trim: the real count is at least this.
    floor: usize,
    emotes: HashMap<Box<str>, u32>,
}

fn trim(m: &mut HashMap<Box<str>, u32>, keep: usize) {
    let mut v: Vec<(Box<str>, u32)> = m.drain().collect();
    v.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
    v.truncate(keep);
    m.extend(v);
}

fn top(m: &HashMap<Box<str>, u32>) -> Vec<(&str, u32)> {
    let mut v: Vec<(&str, u32)> = m.iter().map(|(k, n)| (&**k, *n)).collect();
    // ties by name, so the list holds still between asks
    v.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    v.truncate(TOP);
    v
}

fn bump(m: &mut HashMap<Box<str>, u32>, k: &str) {
    match m.get_mut(k) {
        Some(n) => *n = n.saturating_add(1),
        None => {
            m.insert(k.into(), 1);
        }
    }
}

impl Tally {
    pub fn new(now_ms: u64) -> Tally {
        Tally {
            since_ms: now_ms,
            ..Tally::default()
        }
    }

    /// one line: who said it, whether it pinged you, and the emotes in it.
    pub fn count<'a>(
        &mut self,
        now_ms: u64,
        who: &str,
        mention: bool,
        emotes: impl Iterator<Item = &'a str>,
    ) {
        self.msgs += 1;
        self.mentions += u64::from(mention);
        let sec = now_ms / 1000;
        if sec != self.sec {
            (self.sec, self.in_sec) = (sec, 0);
        }
        self.in_sec += 1;
        self.peak = self.peak.max(self.in_sec);
        if !who.is_empty() {
            bump(&mut self.chatters, who);
            if self.chatters.len() > MAX_CHATTERS {
                self.floor = self.floor.max(self.chatters.len());
                trim(&mut self.chatters, KEEP_CHATTERS);
            }
        }
        for e in emotes {
            bump(&mut self.emotes, e);
        }
        if self.emotes.len() > MAX_EMOTES {
            trim(&mut self.emotes, KEEP_EMOTES);
        }
    }

    /// how many people spoke (at least this many, once the list was trimmed).
    pub fn chatters(&self) -> usize {
        self.chatters.len().max(self.floor)
    }

    pub fn top_chatters(&self) -> Vec<(&str, u32)> {
        top(&self.chatters)
    }

    pub fn top_emotes(&self) -> Vec<(&str, u32)> {
        top(&self.emotes)
    }
}

/// `12,345`.
pub fn group(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1h 3m`, `14m`, `40s`.
pub fn span(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m) = (s / 3600, s % 3600 / 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m"),
        _ => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_lines_people_pings_the_busiest_second_and_emotes() {
        let mut t = Tally::new(1_000);
        t.count(1_000, "bob", false, ["KEKW", "KEKW"].into_iter());
        t.count(1_500, "bob", true, std::iter::empty());
        t.count(2_100, "amy", false, ["LUL"].into_iter());
        assert_eq!((t.msgs, t.mentions, t.peak, t.chatters()), (3, 1, 2, 2));
        assert_eq!(t.top_chatters(), vec![("bob", 2), ("amy", 1)]);
        assert_eq!(t.top_emotes(), vec![("KEKW", 2), ("LUL", 1)]);
    }

    #[test]
    fn a_crowd_past_the_bound_is_trimmed_and_still_counted_at_least() {
        let mut t = Tally::new(0);
        for i in 0..=MAX_CHATTERS {
            t.count(0, &format!("u{i}"), false, std::iter::empty());
        }
        assert!(t.chatters() > MAX_CHATTERS);
        assert!(t.chatters.len() <= KEEP_CHATTERS);
    }

    #[test]
    fn numbers_read_grouped_and_spans_short() {
        assert_eq!(group(1_234_567), "1,234,567");
        assert_eq!(group(12), "12");
        assert_eq!(span(40_000), "40s");
        assert_eq!(span(14 * 60_000), "14m");
        assert_eq!(span(3_780_000), "1h 3m");
    }
}
