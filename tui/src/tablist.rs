//! the list above the box, for two things: the emotes that match the word under the cursor (tab, with
//! the `L` setting on), and the commands that match a `/word` at the start of the line (always).
//! arrows / tab move, enter picks, esc closes — the same as the site's list, the extension's and the
//! desktop app's.

use crate::palette;
use heatsync_core::cmds;
use heatsync_core::complete::{Ask, Completion, Ranked};
use heatsync_core::emote::Emote;
use heatsync_core::i18n::tr;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

/// rows the list shows at most.
pub(crate) const ROWS: usize = 8;

/// what the list offers.
enum Src {
    Emotes(Completion),
    /// the commands for the first word: the chars it spans, and what each row shows.
    Cmds {
        span: (usize, usize),
        rows: Vec<(String, String, String)>,
        /// the command behind each row
        specs: Vec<&'static cmds::Spec>,
    },
    /// the links of one line, to pick which opens: (ascii host, url) per row.
    Links(Vec<(String, String)>),
    /// the menu of one line (enter in the message cursor): (key, words, action id) per row. a row
    /// does what its key does in the cursor.
    Menu(Vec<(char, String, &'static str)>),
}

pub(crate) struct Pick {
    src: Src,
    sel: usize,
    /// the `:word` list, which follows the box as it is typed (like the `/` command list).
    colon: bool,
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
        emotes: impl FnOnce(&str, Ask) -> Ranked,
    ) -> Option<Pick> {
        let comp = Completion::build(text, cursor, Default::default(), emotes, std::iter::empty())?;
        Some(Pick {
            src: Src::Emotes(comp),
            sel: 0,
            colon: false,
            seen: (text.to_string(), focus),
        })
    }

    /// the commands matching the `/word` the line starts with, while the cursor is still in that
    /// word; None when the line is not that (a space after it, `//`, no match).
    pub fn open_cmds(text: &str, cursor: usize, focus: usize) -> Option<Pick> {
        let word = text
            .strip_prefix('/')?
            .split_whitespace()
            .next()
            .unwrap_or("");
        let end = 1 + word.chars().count();
        if text.starts_with("//")
            || !word.is_empty() && !word.starts_with(|c: char| c.is_ascii_alphabetic())
            || cursor > end
            || text.chars().nth(1).is_some_and(char::is_whitespace)
        {
            return None;
        }
        let found = cmds::matching(word);
        if found.is_empty() {
            return None;
        }
        // the space the pick leaves behind is the one already there, if there is one
        let hi = end + usize::from(text.chars().nth(end) == Some(' '));
        let rows = found
            .iter()
            .map(|s| (format!("/{} ", s.name), s.usage(), tr(s.desc).to_string()))
            .collect();
        Some(Pick {
            src: Src::Cmds {
                span: (0, hi),
                rows,
                specs: found,
            },
            sel: 0,
            colon: false,
            seen: (text.to_string(), focus),
        })
    }

    /// the emotes for the `:word` that ends at the cursor (two letters or more): the pick replaces the
    /// colon and the word. None when there is no such word or no emote matches.
    pub fn open_colon(
        text: &str,
        cursor: usize,
        focus: usize,
        order: heatsync_core::complete::ColonOrder,
        emotes: impl FnOnce(&str, Ask) -> Ranked,
    ) -> Option<Pick> {
        let (mark, word) = heatsync_core::complete::colon_word(text, cursor)?;
        let r = emotes(&word, Ask::ColonList(order));
        let items: Vec<String> = r
            .first
            .iter()
            .chain(&r.rest)
            .take(heatsync_core::complete::COLON_MAX)
            .cloned()
            .collect();
        // a row of `first` or `rest` that is the season's picture of its name
        let alts = (0..items.len())
            .map(|i| {
                let (first, at) = if i < r.first.len() {
                    (true, i)
                } else {
                    (false, i - r.first.len())
                };
                r.alts
                    .iter()
                    .find(|a| a.first == first && a.at == at)
                    .map(|a| a.emote.clone())
            })
            .collect();
        let comp = Completion::over(mark, cursor.min(text.chars().count()) - mark, items)?
            .with_glyphs(r.glyphs)
            .with_alts(alts);
        Some(Pick {
            src: Src::Emotes(comp),
            sel: 0,
            colon: true,
            seen: (text.to_string(), focus),
        })
    }

    /// a list of names that are not this tab's own (heatsync's emote search found them): the pick replaces
    /// the `len` chars from `start`. None when there are none.
    pub fn open_over(
        text: &str,
        focus: usize,
        (start, len): (usize, usize),
        items: Vec<String>,
    ) -> Option<Pick> {
        let comp = Completion::over(start, len, items)?;
        Some(Pick {
            src: Src::Emotes(comp),
            sel: 0,
            colon: false,
            seen: (text.to_string(), focus),
        })
    }

    /// the `:` list over finds of heatsync's emote search alone (nothing here holds the word): each row wears its own
    /// picture. the pick replaces the `len` chars from `start`. None when there are none.
    pub fn open_colon_finds(
        text: &str,
        focus: usize,
        (start, len): (usize, usize),
        finds: Vec<Emote>,
    ) -> Option<Pick> {
        let mut finds = finds.into_iter();
        let first = finds.next()?;
        let mut comp =
            Completion::over(start, len, vec![first.name.clone()])?.with_alts(vec![Some(first)]);
        for e in finds {
            comp.append_find(e);
        }
        Some(Pick {
            src: Src::Emotes(comp),
            sel: 0,
            colon: true,
            seen: (text.to_string(), focus),
        })
    }

    /// finds that came after the `:` list opened go on its end, each with its own picture: no row above them moves.
    pub fn append_finds(&mut self, finds: impl IntoIterator<Item = Emote>) {
        if let Src::Emotes(c) = &mut self.src {
            for e in finds {
                c.append_find(e);
            }
        }
    }

    /// names that came after the list opened go on its end: no row above them moves.
    pub fn append(&mut self, names: impl IntoIterator<Item = String>) {
        if let Src::Emotes(c) = &mut self.src {
            c.append(names);
        }
    }

    /// the names of a list of emotes, in row order (empty for commands and links).
    pub fn emote_names(&self) -> &[String] {
        match &self.src {
            Src::Emotes(c) => c.items(),
            _ => &[],
        }
    }

    /// the season's picture row `i` is, when it is one (an emote list only).
    pub fn alt_at(&self, i: usize) -> Option<&Emote> {
        match &self.src {
            Src::Emotes(c) => c.alt_at(i),
            _ => None,
        }
    }

    /// the season's picture the highlighted row is, when it is one.
    pub fn alt(&self) -> Option<&Emote> {
        self.alt_at(self.sel)
    }

    /// a season's picture that came after the list opened joins its end, as its name's second row.
    pub fn append_alt(&mut self, e: Emote) -> bool {
        match &mut self.src {
            Src::Emotes(c) => c.append_alt(e),
            _ => false,
        }
    }

    /// the names of the rows that wear a picture, in row order: every emote list's (the `:` list and the
    /// tab list), none for commands, links or a menu.
    pub fn pic_names(&self) -> &[String] {
        self.emote_names()
    }

    /// the index of the first visible row, and how many rows show.
    pub fn window(&self) -> (usize, usize) {
        let rows = self.len().min(ROWS);
        ((self.sel + 1).saturating_sub(rows), rows)
    }

    /// the `:word` list, which follows the box as it is typed.
    pub fn is_colon(&self) -> bool {
        self.colon
    }

    /// the links of one line. enter on a row opens that one: the host is shown first, in ascii.
    pub fn open_links(rows: Vec<(String, String)>, text: &str, focus: usize) -> Option<Pick> {
        (!rows.is_empty()).then(|| Pick {
            src: Src::Links(rows),
            sel: 0,
            colon: false,
            seen: (text.to_string(), focus),
        })
    }

    /// the url of the highlighted row, when this is a list of links.
    pub fn link(&self) -> Option<&str> {
        match &self.src {
            Src::Links(rows) => rows.get(self.sel).map(|r| r.1.as_str()),
            _ => None,
        }
    }

    /// the list of links, not emotes or commands.
    pub fn is_links(&self) -> bool {
        matches!(self.src, Src::Links(_))
    }

    /// a line's menu. enter on a row does what its key does.
    pub fn open_menu(rows: Vec<(char, String, &'static str)>, focus: usize) -> Option<Pick> {
        (!rows.is_empty()).then(|| Pick {
            src: Src::Menu(rows),
            sel: 0,
            colon: false,
            seen: (String::new(), focus),
        })
    }

    /// a line's menu, not a list for the box.
    pub fn is_menu(&self) -> bool {
        matches!(self.src, Src::Menu(_))
    }

    /// the key of the highlighted menu row, or of the row whose key is `c` (`None` = the highlighted one).
    pub fn menu_key(&self, c: Option<char>) -> Option<char> {
        let Src::Menu(rows) = &self.src else {
            return None;
        };
        match c {
            Some(c) => rows.iter().find(|r| r.0 == c).map(|r| r.0),
            None => rows.get(self.sel).map(|r| r.0),
        }
    }

    /// the box already holds the highlighted command whole (its name or an alias) and it needs no
    /// argument: nothing is left to complete, so enter should run it.
    pub fn runs_as_typed(&self, text: &str) -> bool {
        let Src::Cmds { specs, .. } = &self.src else {
            return false;
        };
        let s = specs[self.sel];
        let typed = text.trim().to_lowercase();
        let alone = s.args.is_empty() || s.args.starts_with('[');
        // /me goes out as typed, so a bare `/me` is as complete as it gets
        (alone || s.route == cmds::Route::Say)
            && std::iter::once(&s.name)
                .chain(s.aliases)
                .any(|n| typed == format!("/{n}"))
    }

    /// the list of commands, not emotes.
    pub fn is_cmds(&self) -> bool {
        matches!(self.src, Src::Cmds { .. })
    }

    fn len(&self) -> usize {
        match &self.src {
            Src::Emotes(c) => c.items().len(),
            Src::Cmds { rows, .. } => rows.len(),
            Src::Links(rows) => rows.len(),
            Src::Menu(rows) => rows.len(),
        }
    }

    /// the pick of a list with one row is the only thing tab can mean.
    pub fn single(&self) -> bool {
        self.len() == 1
    }

    /// still the line and tab it was opened on.
    pub fn fresh(&self, text: &str, focus: usize) -> bool {
        self.seen.1 == focus && self.seen.0 == text
    }

    pub fn step(&mut self, dir: i32) {
        let n = self.len();
        self.sel = (self.sel + n).saturating_add_signed(dir as isize) % n;
    }

    /// the pick, as the span of the line to replace: (lo, hi, name).
    pub fn take(self) -> (usize, usize, String) {
        match self.src {
            Src::Emotes(mut c) => {
                let (lo, hi, s) = c.choose(self.sel);
                (lo, hi, s.to_string())
            }
            Src::Cmds { span, rows, .. } => (span.0, span.1, rows[self.sel].0.clone()),
            // a link is opened and a menu row acted on, never put into the box
            Src::Links(_) | Src::Menu(_) => (0, 0, String::new()),
        }
    }

    /// rows the list takes above the box.
    pub fn height(&self) -> u16 {
        self.len().min(ROWS) as u16
    }

    /// the visible rows, the pick reversed; the window follows it.
    #[cfg(test)]
    pub fn lines(&self, w: u16) -> Vec<Line<'static>> {
        self.lines_with(w, 0, &|_| None, &|_| None)
    }

    /// `lines` (the test helper) with `source`, the words for where row `i`'s emote comes from, and `pic` cells kept blank before each emote name, for its picture. the gap is
    /// there picture or no picture, so a row never moves when one lands.
    pub fn lines_with(
        &self,
        w: u16,
        pic: u16,
        mark: &dyn Fn(usize) -> Option<char>,
        source: &dyn Fn(usize) -> Option<String>,
    ) -> Vec<Line<'static>> {
        let (first, rows) = self.window();
        let gap = " ".repeat(if matches!(self.src, Src::Emotes(_)) {
            pic as usize
        } else {
            0
        });
        // commands line up in two columns: the usage, then what it does
        let col = match &self.src {
            Src::Cmds { rows, .. } => rows.iter().map(|r| r.1.width()).max().unwrap_or(0).min(34),
            Src::Emotes(_) | Src::Links(_) | Src::Menu(_) => 0,
        };
        (first..first + rows)
            .map(|i| {
                let st = if i == self.sel {
                    palette::SEL
                } else {
                    palette::TEXT
                };
                // a menu row: its key, then its words in the action's colour (the colour is never the
                // only sign: the words are there)
                if let Src::Menu(rows) = &self.src {
                    let (k, words, id) = &rows[i];
                    let text: String = format!(" {k}  {words}").chars().take(w as usize).collect();
                    if i == self.sel {
                        return Line::from(Span::styled(text, st));
                    }
                    let (head, rest) =
                        text.split_at(text.char_indices().nth(2).map_or(text.len(), |c| c.0));
                    let ink = heatsync_core::menuact::kind(id).map_or(palette::TEXT, palette::act);
                    return Line::from(vec![
                        Span::styled(head.to_string(), palette::HEAD),
                        Span::styled(rest.to_string(), ink),
                    ]);
                }
                let text = match &self.src {
                    Src::Menu(_) => String::new(),
                    Src::Emotes(c) => match (c.code_of(&c.items()[i]), c.alt_at(i)) {
                        (Some(code), _) => format!(" {gap}{} {code}", c.items()[i]),
                        // the season's picture of the name, said in words for a terminal with no pictures
                        (None, Some(e)) => format!(
                            " {gap}{} {}{}",
                            c.items()[i],
                            e.season.map_or("", |s| s.mark()),
                            said(mark(i))
                        ),
                        (None, None) => format!(" {gap}{}{}", c.items()[i], said(mark(i))),
                    },
                    Src::Links(rows) => format!(" {}  {}", rows[i].0, rows[i].1),
                    Src::Cmds { rows, .. } => {
                        let (_, usage, desc) = &rows[i];
                        format!(
                            " {usage}{}  {desc}",
                            " ".repeat(col.saturating_sub(usage.width()))
                        )
                    }
                };
                let text: String = text.chars().take(w as usize).collect();
                // where an emote comes from, dim at the row's right end, when the row has room for it
                let said = source(i).filter(|_| matches!(self.src, Src::Emotes(_)));
                match said {
                    Some(word) if text.width() + word.width() + 2 <= w as usize => {
                        let pad = w as usize - text.width() - word.width();
                        let fill = if i == self.sel {
                            st
                        } else {
                            ratatui::style::Style::default()
                        };
                        Line::from(vec![
                            Span::styled(text, st),
                            Span::styled(" ".repeat(pad), fill),
                            Span::styled(word, palette::DIM),
                        ])
                    }
                    _ => Line::from(Span::styled(text, st)),
                }
            })
            .collect()
    }

    /// the action ids of a menu's rows, in order.
    #[cfg(test)]
    pub fn menu_ids(&self) -> Vec<&'static str> {
        match &self.src {
            Src::Menu(rows) => rows.iter().map(|r| r.2).collect(),
            _ => Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn sel(&self) -> usize {
        self.sel
    }
}

/// the letter after a name that says who sees it (`mark::tile_says`): two spaces and the letter, none for
/// an emote everyone sees.
fn said(mark: Option<char>) -> String {
    mark.map_or_else(String::new, |m| format!("  {m}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(n: usize) -> Ranked {
        Ranked {
            first: (0..n).map(|i| format!("pog{i:02}")).collect(),
            rest: Vec::new(),
            glyphs: Vec::new(),
            alts: Vec::new(),
        }
    }

    #[test]
    fn the_window_follows_the_pick_and_the_pick_is_reversed() {
        let mut p = Pick::open("pog", 3, 0, |_, _| ranked(12)).unwrap();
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
