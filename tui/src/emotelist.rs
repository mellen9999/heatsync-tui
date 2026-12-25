//! `/emotes`: the emotes you can use here, in the law's order with nothing typed: what you pinned, what you
//! sent last, yours, this room's, then the globals of each provider (`heatsync_core::emote::EmoteSet::browse`).
//! j/k move, ctrl-d/ctrl-u half pages, g/G ends, `/` filters by name, enter puts the emote in the box, `f`
//! pins or unpins it, `h` is the site's "here" chip (only what works in this room), esc or q closes. the letter after a name says who sees it when it is sent in this room
//! (`H` heatsync users, `7` `B` `F` that addon's users, `T` `K` `Y` that platform's viewers, none = everyone).
//! it reads what the app already holds; nothing here touches the network.

use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::palette;
use heatsync_core::emote::{Emote, Row, Section, Shelf};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::law::key_of;

pub enum Action {
    None,
    Close,
    /// enter: this emote goes in the box.
    Put(Emote),
    /// `f`: pin it, or take it off.
    Pin(Emote),
    /// `h`: the "here" chip: only what works in this room, or everything again.
    Here,
}

#[derive(Default)]
pub struct EmoteList {
    sections: Vec<Section>,
    /// the keys of what is pinned, for the `*`.
    pinned: HashSet<String>,
    cursor: usize,
    filter: String,
    /// typing after `/`: keys edit the filter instead of moving.
    typing: bool,
    /// the "here" chip is on: the sections hold only what this room already has.
    here: bool,
}

impl EmoteList {
    pub fn new(sections: Vec<Section>, pinned: HashSet<String>, here: bool) -> EmoteList {
        EmoteList {
            sections,
            pinned,
            here,
            ..EmoteList::default()
        }
    }

    /// the list again after a pin: the cursor stays on the emote it was on (or the nearest row).
    pub fn replace(&mut self, sections: Vec<Section>, pinned: HashSet<String>, here: bool) {
        self.here = here;
        let on = self.current().map(key_of);
        self.sections = sections;
        self.pinned = pinned;
        if let Some(at) =
            on.and_then(|k| self.rows().iter().position(|(_, r)| key_of(&r.emote) == k))
        {
            self.cursor = at;
        }
        self.clamp();
    }

    /// the rows passing the filter (case-insensitive substring on the name), each with its section.
    fn rows(&self) -> Vec<(usize, &Row)> {
        let q = self.filter.trim().to_lowercase();
        self.sections
            .iter()
            .enumerate()
            .flat_map(|(i, s)| s.rows.iter().map(move |r| (i, r)))
            .filter(|(_, r)| q.is_empty() || r.emote.name.to_lowercase().contains(&q))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.rows().len()
    }

    /// how many emotes the list holds: one that sits in two sections (a pin, a recent) counts once.
    fn total(&self) -> usize {
        self.sections
            .iter()
            .flat_map(|s| &s.rows)
            .map(|r| key_of(&r.emote))
            .collect::<HashSet<_>>()
            .len()
    }

    fn current(&self) -> Option<&Emote> {
        self.rows().get(self.cursor).map(|(_, r)| &r.emote)
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.len().saturating_sub(1));
    }

    fn step(&mut self, delta: isize) {
        let n = self.len();
        if n > 0 {
            self.cursor = self.cursor.saturating_add_signed(delta).min(n - 1);
        }
    }

    pub fn key(&mut self, k: KeyEvent, half: usize) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.typing {
            match k.code {
                KeyCode::Esc => {
                    self.typing = false;
                    self.filter.clear();
                }
                KeyCode::Enter => self.typing = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char('u') if ctrl => self.filter.clear(),
                KeyCode::Char(c) if !ctrl => self.filter.push(c),
                _ => {}
            }
            self.cursor = 0;
            return Action::None;
        }
        let end = self.len().saturating_sub(1);
        match k.code {
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.cursor = 0;
            }
            KeyCode::Esc | KeyCode::Char('q') => return Action::Close,
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::Char('d') if ctrl => self.step(half as isize),
            KeyCode::Char('u') if ctrl => self.step(-(half as isize)),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.cursor = end,
            KeyCode::Char('/') => self.typing = true,
            KeyCode::Enter => {
                if let Some(e) = self.current() {
                    return Action::Put(e.clone());
                }
            }
            KeyCode::Char('f') => {
                if let Some(e) = self.current() {
                    return Action::Pin(e.clone());
                }
            }
            KeyCode::Char('h') => return Action::Here,
            _ => {}
        }
        Action::None
    }

    /// the header line, then as many lines as fit in `h`: a heading before each section's rows, scrolled to
    /// keep the cursor row on screen. the cursor row is reversed.
    pub fn lines(&self, w: u16, h: u16) -> Vec<Line<'static>> {
        let w = w as usize;
        let rows = self.rows();
        let mut head = vec![Span::styled(
            format!(
                " {} ",
                trf("emotes.list_head", &[("n", &self.total().to_string())])
            ),
            palette::TAG,
        )];
        // the chip: lit while it is on, dim while it is off
        head.push(Span::styled(
            format!(" [h {}] ", tr("emotes.list_here")),
            if self.here {
                palette::SEL
            } else {
                palette::DIM
            },
        ));
        if self.typing || !self.filter.is_empty() {
            head.push(Span::styled(" /", palette::TEXT));
            head.push(Span::styled(self.filter.clone(), palette::TEXT));
            if self.typing {
                head.push(Span::styled("\u{2588}", palette::TEXT));
            }
        }
        let mut out = vec![Line::from(head)];
        if rows.is_empty() {
            let msg = if self.total() == 0 {
                tr("emotes.list_empty")
            } else {
                tr("inventory.list_no_match")
            };
            out.push(Line::from(Span::styled(format!(" {msg}"), palette::DIM)));
            return out;
        }
        // every line of the body, and the line the cursor row sits on
        let mut body: Vec<Line<'static>> = Vec::new();
        let mut at = 0;
        let mut last = usize::MAX;
        for (i, (sec, r)) in rows.iter().enumerate() {
            if *sec != last {
                last = *sec;
                let n = rows.iter().filter(|(s, _)| s == sec).count();
                body.push(heading(&self.sections[*sec].shelf, n));
            }
            if i == self.cursor {
                at = body.len();
            }
            body.push(row(
                r,
                self.pinned.contains(&key_of(&r.emote)),
                w,
                i == self.cursor,
            ));
        }
        let room = (h as usize).saturating_sub(out.len());
        let start = if at < room { 0 } else { at + 1 - room };
        out.extend(body.into_iter().skip(start).take(room));
        out
    }
}

fn heading(shelf: &Shelf, n: usize) -> Line<'static> {
    let name = match shelf {
        Shelf::Favorites => tr("emotes.sec_favorites").to_string(),
        Shelf::Recent => tr("emotes.sec_recent").to_string(),
        Shelf::Yours => tr("emotes.sec_yours").to_string(),
        Shelf::Room => tr("emotes.sec_room").to_string(),
        Shelf::Global(p) => trf("emotes.sec_global", &[("provider", p)]),
    };
    Line::from(Span::styled(format!(" {name} ({n})"), palette::HEAD))
}

fn row(r: &Row, pinned: bool, w: usize, selected: bool) -> Line<'static> {
    const NAME_W: usize = 28;
    // cut by what the terminal shows (a wide character is two cells), not by count
    let mut name = String::new();
    for c in r.emote.name.chars() {
        if name.width() + c.width().unwrap_or(0) > NAME_W {
            break;
        }
        name.push(c);
    }
    let pad = NAME_W.saturating_sub(name.width());
    let head = format!(
        " {}{name}{}  {}  ",
        if pinned { '*' } else { ' ' },
        " ".repeat(pad),
        r.mark.unwrap_or(' ')
    );
    // the provider the emote really is, never the claim a saved copy or a ticket makes
    let provider: String = heatsync_core::emote::source::provider_of(&r.emote)
        .unwrap_or_default()
        .to_string();
    if selected {
        let line = format!("{head}{provider}");
        let fill = w.saturating_sub(line.width());
        return Line::from(Span::styled(
            format!("{line}{}", " ".repeat(fill)),
            palette::SEL,
        ));
    }
    Line::from(vec![
        Span::styled(head, palette::TEXT),
        Span::styled(provider, palette::DIM),
    ])
}

/// the open list (if any).
#[derive(Default)]
pub struct State {
    pub open: Option<EmoteList>,
}

impl State {
    pub fn new() -> State {
        State::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::msg_ref;

    fn em(name: &str, provider: &str) -> Emote {
        let mut e = msg_ref(
            name,
            &format!("https://cdn.example/{provider}/{name}.webp"),
            provider,
            false,
        )
        .unwrap();
        e.id = name.into();
        e
    }

    fn sec(shelf: Shelf, names: &[&str]) -> Section {
        Section {
            shelf,
            rows: names
                .iter()
                .map(|n| Row {
                    emote: em(n, "7tv"),
                    mark: Some('7'),
                })
                .collect(),
        }
    }

    fn list(n: u32) -> EmoteList {
        let names: Vec<String> = (0..n).map(|i| format!("emote{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        EmoteList::new(vec![sec(Shelf::Room, &refs)], HashSet::new(), false)
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn text(l: &Line) -> String {
        l.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn names(l: &EmoteList) -> Vec<String> {
        l.rows().iter().map(|(_, r)| r.emote.name.clone()).collect()
    }

    #[test]
    fn vim_keys_move_and_clamp() {
        let mut l = list(20);
        l.key(key(KeyCode::Char('j')), 5);
        l.key(key(KeyCode::Char('j')), 5);
        assert_eq!(l.cursor, 2);
        l.key(key(KeyCode::Char('k')), 5);
        assert_eq!(l.cursor, 1);
        l.key(ctrl('d'), 5);
        assert_eq!(l.cursor, 6);
        l.key(ctrl('u'), 5);
        l.key(ctrl('u'), 5);
        assert_eq!(l.cursor, 0);
        l.key(key(KeyCode::Char('G')), 5);
        assert_eq!(l.cursor, 19);
        l.key(key(KeyCode::Char('j')), 5);
        assert_eq!(l.cursor, 19);
        l.key(key(KeyCode::Char('g')), 5);
        assert_eq!(l.cursor, 0);
    }

    #[test]
    fn esc_and_q_close_but_esc_first_clears_a_filter() {
        let mut l = list(3);
        assert!(matches!(l.key(key(KeyCode::Char('q')), 5), Action::Close));
        assert!(matches!(l.key(key(KeyCode::Esc), 5), Action::Close));
        l.key(key(KeyCode::Char('/')), 5);
        l.key(key(KeyCode::Char('2')), 5);
        l.key(key(KeyCode::Enter), 5);
        assert_eq!(l.len(), 1);
        assert!(matches!(l.key(key(KeyCode::Esc), 5), Action::None));
        assert_eq!(l.len(), 3);
        assert!(matches!(l.key(key(KeyCode::Esc), 5), Action::Close));
    }

    #[test]
    fn slash_filters_by_name_and_j_k_are_letters_while_typing() {
        let mut l = EmoteList::new(
            vec![sec(Shelf::Room, &["Kappa", "jk", "Pog"])],
            HashSet::new(),
            false,
        );
        l.key(key(KeyCode::Char('/')), 5);
        l.key(key(KeyCode::Char('k')), 5);
        assert_eq!(names(&l), ["Kappa", "jk"]);
        // `j` typed while filtering is a letter, not a move: "kj" matches nothing
        l.key(key(KeyCode::Char('j')), 5);
        assert!(names(&l).is_empty());
        l.key(key(KeyCode::Backspace), 5);
        l.key(key(KeyCode::Backspace), 5);
        l.key(key(KeyCode::Char('j')), 5);
        l.key(key(KeyCode::Char('k')), 5);
        assert_eq!(names(&l), ["jk"]);
        l.key(key(KeyCode::Esc), 5);
        assert_eq!(l.len(), 3);
    }

    #[test]
    fn sections_come_with_headings_and_an_empty_one_after_a_filter_has_none() {
        let l = EmoteList::new(
            vec![
                sec(Shelf::Favorites, &["Fav"]),
                sec(Shelf::Room, &["RoomA", "RoomB"]),
                sec(Shelf::Global("bttv".into()), &["GlobA"]),
            ],
            HashSet::new(),
            false,
        );
        let lines: Vec<String> = l.lines(60, 20).iter().map(text).collect();
        assert!(lines[0].contains("emotes (4)"), "{lines:?}");
        assert!(lines[1].contains("favorites (1)"));
        assert!(lines[2].contains("Fav"));
        assert!(lines[3].contains("this room (2)"));
        assert!(lines[6].contains("globals · bttv (1)"), "{lines:?}");
        let mut f = l;
        f.key(key(KeyCode::Char('/')), 5);
        for c in "globa".chars() {
            f.key(key(KeyCode::Char(c)), 5);
        }
        let lines: Vec<String> = f.lines(60, 20).iter().map(text).collect();
        assert_eq!(
            lines.len(),
            3,
            "a heading with no row left is not drawn: {lines:?}"
        );
        assert!(lines[1].contains("globals"));
    }

    #[test]
    fn the_count_is_of_emotes_not_of_rows() {
        let l = EmoteList::new(
            vec![sec(Shelf::Favorites, &["A"]), sec(Shelf::Room, &["A", "B"])],
            HashSet::new(),
            false,
        );
        assert!(text(&l.lines(60, 5)[0]).contains("emotes (2)"));
    }

    #[test]
    fn a_row_says_its_mark_its_pin_and_its_provider() {
        let mut l = list(2);
        l.pinned.insert(key_of(&em("emote1", "7tv")));
        let lines: Vec<String> = l.lines(60, 10).iter().map(text).collect();
        assert!(lines[2].starts_with("  emote0"), "{:?}", lines[2]);
        assert!(lines[2].contains("  7  7tv"), "{:?}", lines[2]);
        assert!(lines[3].starts_with(" *emote1"), "{:?}", lines[3]);
    }

    #[test]
    fn enter_puts_and_f_pins_the_row_under_the_cursor() {
        let mut l = list(3);
        l.key(key(KeyCode::Char('j')), 5);
        match l.key(key(KeyCode::Enter), 5) {
            Action::Put(e) => assert_eq!(e.name, "emote1"),
            _ => panic!("enter puts"),
        }
        match l.key(key(KeyCode::Char('f')), 5) {
            Action::Pin(e) => assert_eq!(e.name, "emote1"),
            _ => panic!("f pins"),
        }
        let mut none = EmoteList::default();
        assert!(matches!(none.key(key(KeyCode::Enter), 5), Action::None));
        assert!(matches!(none.key(key(KeyCode::Char('f')), 5), Action::None));
    }

    #[test]
    fn a_rebuilt_list_keeps_the_cursor_on_its_emote() {
        let mut l = EmoteList::new(
            vec![sec(Shelf::Room, &["A", "B", "C"])],
            HashSet::new(),
            false,
        );
        l.key(key(KeyCode::Char('j')), 5);
        l.key(key(KeyCode::Char('j')), 5);
        assert_eq!(l.current().unwrap().name, "C");
        l.replace(
            vec![
                sec(Shelf::Favorites, &["C"]),
                sec(Shelf::Room, &["A", "B", "C"]),
            ],
            HashSet::new(),
            false,
        );
        assert_eq!(l.current().unwrap().name, "C");
    }

    #[test]
    fn the_cursor_row_stays_on_screen_and_is_reversed() {
        let mut l = list(50);
        for _ in 0..30 {
            l.key(key(KeyCode::Char('j')), 5);
        }
        let lines = l.lines(60, 10);
        assert!(lines.len() <= 10);
        assert!(text(&lines[0]).contains("emotes (50)"));
        let last = lines.last().unwrap();
        assert!(text(last).contains("emote30"), "{}", text(last));
        assert!(last.spans[0]
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::REVERSED));
    }

    #[test]
    fn nothing_here_and_no_match_are_said() {
        let l = EmoteList::default();
        assert!(text(&l.lines(60, 5)[1]).contains("no emotes"));
        let mut l = list(2);
        l.key(key(KeyCode::Char('/')), 5);
        l.key(key(KeyCode::Char('z')), 5);
        assert!(text(&l.lines(60, 5)[1]).contains("no match"));
    }

    #[test]
    fn a_wide_name_is_cut_by_cells_so_the_row_never_overflows() {
        let wide = "日本語".repeat(20);
        let r = Row {
            emote: em(&wide, "7tv"),
            mark: None,
        };
        let line = row(&r, false, 60, false);
        let head: usize = line.spans[0].content.width();
        assert_eq!(head, 2 + 28 + 2 + 1 + 2, "name column is 28 cells");
    }
}
