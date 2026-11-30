//! tab opens the emote list (the `L` setting): with it on, tab on a word of 2+ letters lists the
//! emotes that match above the box instead of completing in place. arrows / tab move, enter picks,
//! esc closes — the same as the site's list, the extension's and the desktop app's.

use crate::palette;
use heatsync_core::complete::{Completion, Ranked};
use ratatui::text::{Line, Span};

/// rows the list shows at most.
pub(crate) const ROWS: usize = 8;

pub(crate) struct Pick {
    comp: Completion,
    sel: usize,
    /// the line and tab it was opened on: if either moves by anything but its own keys, it is stale.
    seen: (String, usize),
}

impl Pick {
    /// the emotes matching the word before `cursor`; None when there is no such word or nothing matches
    /// (the tab then completes the classic way).
    pub fn open(
        text: &str,
        cursor: usize,
        focus: usize,
        emotes: impl FnOnce(&str) -> Ranked,
    ) -> Option<Pick> {
        let comp = Completion::build(text, cursor, emotes, std::iter::empty())?;
        Some(Pick {
            comp,
            sel: 0,
            seen: (text.to_string(), focus),
        })
    }

    /// still the line and tab it was opened on.
    pub fn fresh(&self, text: &str, focus: usize) -> bool {
        self.seen.1 == focus && self.seen.0 == text
    }

    pub fn step(&mut self, dir: i32) {
        let n = self.comp.items().len();
        self.sel = (self.sel + n).saturating_add_signed(dir as isize) % n;
    }

    /// the pick, as the span of the line to replace: (lo, hi, name).
    pub fn take(mut self) -> (usize, usize, String) {
        let (lo, hi, s) = self.comp.choose(self.sel);
        (lo, hi, s.to_string())
    }

    /// rows the list takes above the box.
    pub fn height(&self) -> u16 {
        self.comp.items().len().min(ROWS) as u16
    }

    /// the visible rows, the pick reversed; the window follows it.
    pub fn lines(&self, w: u16) -> Vec<Line<'static>> {
        let items = self.comp.items();
        let rows = items.len().min(ROWS);
        let first = (self.sel + 1).saturating_sub(rows);
        items
            .iter()
            .enumerate()
            .skip(first)
            .take(rows)
            .map(|(i, name)| {
                let st = if i == self.sel {
                    palette::SEL
                } else {
                    palette::TEXT
                };
                let text: String = format!(" {name}").chars().take(w as usize).collect();
                Line::from(Span::styled(text, st))
            })
            .collect()
    }

    #[cfg(test)]
    pub fn sel(&self) -> usize {
        self.sel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(n: usize) -> Ranked {
        Ranked {
            first: (0..n).map(|i| format!("pog{i:02}")).collect(),
            rest: Vec::new(),
        }
    }

    #[test]
    fn the_window_follows_the_pick_and_the_pick_is_reversed() {
        let mut p = Pick::open("pog", 3, 0, |_| ranked(12)).unwrap();
        assert_eq!(p.height() as usize, ROWS);
        for _ in 0..10 {
            p.step(1);
        }
        let lines = p.lines(20);
        assert_eq!(lines.len(), ROWS);
        let last = lines.last().unwrap();
        assert_eq!(last.spans[0].content, " pog10");
        assert_eq!(last.spans[0].style, palette::SEL);
        assert_ne!(lines[0].spans[0].style, palette::SEL);
        assert_eq!(p.take(), (0, 3, "pog10".to_string()));
    }
}
