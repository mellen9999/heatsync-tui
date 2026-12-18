//! `/sets`: your saved emote sets over the chat, the star shown on each. j/k move, ctrl-d/ctrl-u half
//! pages, g/G ends, `*` stars or unstars the set under the cursor (the server flips it and says the new
//! state), esc or q closes. starred sets sit first, the rest in the order the server gave.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emotesets::Set;
use heatsync_core::i18n::{tr, trf};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::palette;

pub enum Action {
    None,
    Close,
    /// `*`: flip the star of this set.
    Star(u64),
}

pub struct SetList {
    sets: Vec<Set>,
    cursor: usize,
}

impl SetList {
    pub fn new(sets: Vec<Set>) -> SetList {
        SetList { sets, cursor: 0 }
    }

    /// the star on one set is what the server said now: it moves to its place, the cursor goes with it.
    pub fn flip(&mut self, id: u64, starred: bool) {
        let Some(at) = self.sets.iter().position(|s| s.id == id) else {
            return;
        };
        if self.sets[at].starred == starred {
            return;
        }
        // the server's order is starred first, then newest: a set that was starred and is not goes after the
        // starred ones; one newly starred goes before them
        let mut s = self.sets.remove(at);
        s.starred = starred;
        let first_plain = self
            .sets
            .iter()
            .position(|x| !x.starred)
            .unwrap_or(self.sets.len());
        let to = if starred { 0 } else { first_plain };
        self.sets.insert(to, s);
        self.cursor = to;
    }

    pub fn name_of(&self, id: u64) -> Option<&str> {
        self.sets
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.as_str())
    }

    fn step(&mut self, delta: isize) {
        let n = self.sets.len();
        if n > 0 {
            self.cursor = self.cursor.saturating_add_signed(delta).min(n - 1);
        }
    }

    pub fn key(&mut self, k: KeyEvent, half: usize) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let end = self.sets.len().saturating_sub(1);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return Action::Close,
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::Char('d') if ctrl => self.step(half as isize),
            KeyCode::Char('u') if ctrl => self.step(-(half as isize)),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.cursor = end,
            KeyCode::Char('*') => {
                if let Some(s) = self.sets.get(self.cursor) {
                    return Action::Star(s.id);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// the header, then a row per set that fits in `h`, scrolled to keep the cursor row on screen. the
    /// cursor row is reversed; a starred set has a `*` before its name and the count after it.
    pub fn lines(&self, w: u16, h: u16) -> Vec<Line<'static>> {
        let mut out = vec![Line::from(Span::styled(
            format!(
                " {} ",
                trf("sets.head", &[("n", &self.sets.len().to_string())])
            ),
            palette::TAG,
        ))];
        if self.sets.is_empty() {
            out.push(Line::from(Span::styled(
                format!(" {}", tr("sets.empty")),
                palette::DIM,
            )));
            return out;
        }
        let room = (h as usize).saturating_sub(out.len()).max(1);
        let start = if self.cursor < room {
            0
        } else {
            self.cursor + 1 - room
        };
        for (i, s) in self.sets.iter().enumerate().skip(start).take(room) {
            let mark = if s.starred { '*' } else { ' ' };
            let count = s.emotes.to_string();
            let name_w = (w as usize).saturating_sub(count.width() + 5).max(4);
            let mut name = s.name.clone();
            while name.width() > name_w {
                name.pop();
            }
            let pad = name_w.saturating_sub(name.width());
            let text = format!(" {mark} {name}{}  {count}", " ".repeat(pad));
            let style = if i == self.cursor {
                palette::SEL
            } else {
                palette::TEXT
            };
            out.push(Line::from(Span::styled(text, style)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(id: u64, name: &str, starred: bool) -> Set {
        Set {
            id,
            name: name.into(),
            starred,
            emotes: id,
        }
    }

    fn press(l: &mut SetList, c: char) -> Action {
        l.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), 4)
    }

    #[test]
    fn keys_move_and_star_asks_for_the_set_under_the_cursor() {
        let mut l = SetList::new(vec![
            set(7, "a", true),
            set(3, "b", false),
            set(1, "c", false),
        ]);
        assert!(matches!(press(&mut l, '*'), Action::Star(7)));
        press(&mut l, 'j');
        press(&mut l, 'j');
        press(&mut l, 'j');
        assert!(matches!(press(&mut l, '*'), Action::Star(1)));
        press(&mut l, 'g');
        assert!(matches!(press(&mut l, '*'), Action::Star(7)));
        assert!(matches!(press(&mut l, 'q'), Action::Close));
        assert!(matches!(
            SetList::new(vec![]).key(KeyEvent::new(KeyCode::Char('*'), KeyModifiers::NONE), 4),
            Action::None
        ));
    }

    #[test]
    fn a_flip_moves_the_set_to_where_the_server_lists_it() {
        let mut l = SetList::new(vec![
            set(7, "a", true),
            set(3, "b", false),
            set(1, "c", false),
        ]);
        l.flip(1, true);
        assert_eq!(l.sets.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 7, 3]);
        assert_eq!(l.cursor, 0);
        l.flip(1, false);
        assert_eq!(l.sets.iter().map(|s| s.id).collect::<Vec<_>>(), [7, 1, 3]);
        assert_eq!(l.cursor, 1);
        // a word that changes nothing changes nothing
        l.flip(7, true);
        l.flip(99, true);
        assert_eq!(l.sets.len(), 3);
    }

    #[test]
    fn the_rows_show_the_star_and_the_header_the_count() {
        let l = SetList::new(vec![set(7, "keepers", true), set(3, "b", false)]);
        let text: Vec<String> = l
            .lines(30, 10)
            .iter()
            .map(|ln| ln.spans.iter().map(|s| s.content.to_string()).collect())
            .collect();
        assert_eq!(text[0], format!(" {} ", trf("sets.head", &[("n", "2")])));
        assert!(
            text[1].starts_with(" * keepers") && text[1].ends_with("  7"),
            "{:?}",
            text[1]
        );
        assert!(
            text[2].starts_with("   b") && text[2].ends_with("  3"),
            "{:?}",
            text[2]
        );
    }
}
