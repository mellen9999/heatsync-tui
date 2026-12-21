//! the public archive, without leaving the app, three ways:
//! - one person: `h` on their card reads everything they said (`/api/archive/user/<platform>/<name>/messages`,
//!   the page the log site has), newest first, every room. `/` searches it; esc takes the search off, esc
//!   again goes back to the card.
//! - everything: ctrl+k searches the whole archive (`/api/archive/search`, the site's log search), newest
//!   first; tab narrows it to the room of the tab in front and back to every room.
//! - one room around one line: enter on a line of either opens that room's log at that line (what the line's
//!   log link opens on the site, `/api/archive/channel/<room>/messages`), oldest first; esc goes back.
//!
//! a hundred lines a page; j/k and the page keys scroll, and near the end the next page is asked for by
//! itself. nothing leaves the machine but the name, room or words asked about, to heatsync's own archive.

use std::sync::mpsc::{channel, Receiver};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;
use ratatui::text::{Line, Span};

use crate::http::{self, ArchivePage, LogWhy};
use crate::palette;

/// the most lines held (the page keys never ask for more than this); a person's older lines stay on the site.
const MAX_ROWS: usize = 3000;
/// the next page is asked for when this few lines are left below the view.
const NEAR: usize = 30;
/// pages in a row that held nothing (the archive walks day by day) before the walk stops.
const EMPTY_PAGES: u8 = 8;
/// a cursor longer than this is not one the archive hands out.
const CURSOR_MAX: usize = 200;
/// the rows a page key moves.
const PAGE_ROWS: usize = 10;
/// the longest search (the archive takes 200 characters).
const MAX_QUERY: usize = 200;

/// what the view reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Src {
    /// one person, every room.
    Person(Platform, String),
    /// the whole archive, or one room of it (by name): a search, nothing until there is a word.
    Archive(Option<String>),
    /// the lines that said your name while you were away: the account's list, one page.
    Named,
    /// one room around one line (its time, and its id to mark it).
    Around {
        platform: Platform,
        room: String,
        at: String,
        id: Option<String>,
    },
}

/// one line of the log, ready to show.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Row {
    stamp: String,
    room: String,
    text: String,
    /// who said it (the person log leaves it out: it is all theirs).
    who: String,
    platform: Option<Platform>,
    /// when, as the archive wrote it, and the platform's id of the line: where its room's log opens.
    at: String,
    id: Option<String>,
}

/// a page as rows, and where the next one starts; or why there is none.
pub(crate) type Answer = Result<(Vec<Row>, Option<String>), LogWhy>;
/// how a page is asked for: over the network, or (the demo, a test) from somewhere else.
pub(crate) type Start = fn(&Src, Option<String>, Option<String>) -> Receiver<Answer>;

pub(crate) struct Log {
    src: Src,
    rows: Vec<Row>,
    /// where the next page starts; none with `ended` unset = the page just asked for has not said.
    next: Option<String>,
    /// the cursor the page in flight was asked with, so a cursor that repeats is not followed.
    asked: Option<String>,
    rx: Option<Receiver<Answer>>,
    ended: bool,
    why: Option<LogWhy>,
    /// the word searched for, when a search is on.
    q: Option<String>,
    /// the search being typed (`/`), not yet run.
    typing: Option<String>,
    empties: u8,
    top: usize,
    start: Start,
    /// the archive search: the room of the tab it was opened from, what tab narrows it to.
    here: Option<String>,
    /// the view this one was opened from (a room's log opened from a line): esc goes back to it.
    back: Option<Box<Log>>,
}

fn rows_of(p: ArchivePage) -> (Vec<Row>, Option<String>) {
    let rows = p
        .results
        .into_iter()
        .map(|m| Row {
            stamp: m
                .timestamp
                .get(..16)
                .map(|t| t.replace('T', " "))
                .unwrap_or_default(),
            room: heatsync_core::sanitize::clean(&m.channel),
            text: heatsync_core::dupe::strip(&heatsync_core::sanitize::clean(&m.message))
                .to_string(),
            who: heatsync_core::sanitize::clean(
                m.display_name
                    .as_deref()
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or(&m.username),
            ),
            platform: match m.platform.as_str() {
                "twitch" => Some(Platform::Twitch),
                "kick" => Some(Platform::Kick),
                "youtube" => Some(Platform::Youtube),
                _ => None,
            },
            at: m.timestamp.clone(),
            id: m.message_id.clone().filter(|i| !i.is_empty()),
        })
        .filter(|r| !r.text.is_empty())
        .collect();
    (rows, p.next_cursor.filter(|c| c.len() <= CURSOR_MAX))
}

/// the said-your-name list as rows.
pub(crate) fn rows_of_named(hits: Vec<heatsync_core::ownname::Hit>) -> Vec<Row> {
    hits.into_iter()
        .map(|h| Row {
            stamp: h
                .at
                .get(..16)
                .map(|t| t.replace('T', " "))
                .unwrap_or_default(),
            room: h.room,
            text: h.text,
            who: h.who,
            platform: Some(h.platform),
            at: h.at,
            id: h.id,
        })
        .collect()
}

/// a room's log opens this long before the line, so the line has the lines before it above it.
const BEFORE_SECS: i64 = 120;
/// and reads on this long after it, a page at a time.
const AFTER_SECS: i64 = 6 * 3600;

#[cfg(test)]
impl Row {
    /// a found line, as the archive search answers it.
    pub(crate) fn found(room: &str, who: &str, text: &str, at: &str, id: &str) -> Row {
        Row {
            stamp: at.get(..16).unwrap_or("").replace('T', " "),
            room: room.into(),
            text: text.into(),
            who: who.into(),
            platform: Some(Platform::Twitch),
            at: at.into(),
            id: Some(id.into()),
        }
    }
}

/// the archive, on its own thread.
pub(crate) fn ask(src: &Src, cursor: Option<String>, q: Option<String>) -> Receiver<Answer> {
    let (tx, rx) = channel();
    let src = src.clone();
    std::thread::spawn(move || {
        let page = match &src {
            Src::Person(platform, name) => {
                http::user_log(*platform, name, cursor.as_deref(), q.as_deref())
            }
            // read by `named` on its own thread, which holds the login; never asked for again
            Src::Named => Ok(ArchivePage {
                results: Vec::new(),
                next_cursor: None,
                coverage: None,
            }),
            Src::Archive(room) => {
                let q: String = q
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(MAX_QUERY)
                    .collect();
                http::search(&q, room.as_deref(), http::ARCHIVE_MAX, cursor.as_deref())
                    .ok_or(LogWhy::Failed)
            }
            Src::Around {
                platform, room, at, ..
            } => {
                let t = heatsync_core::iso::parse(at).unwrap_or(0);
                let iso = |s: i64| heatsync_core::iso::format(s * 1000);
                http::room_log(
                    *platform,
                    room,
                    &iso(t - BEFORE_SECS),
                    &iso(t + AFTER_SECS),
                    cursor.as_deref(),
                )
                .ok_or(LogWhy::Failed)
            }
        };
        let _ = tx.send(page.map(rows_of));
    });
    rx
}

/// `--mock` never leaves the machine: three made-up lines.
pub(crate) fn mock_ask(src: &Src, _: Option<String>, q: Option<String>) -> Receiver<Answer> {
    let (tx, rx) = channel();
    let row = |stamp: &str, room: &str, text: &str| Row {
        stamp: stamp.into(),
        room: room.into(),
        text: text.into(),
        who: if matches!(src, Src::Person(..)) {
            String::new()
        } else {
            "fernlight".into()
        },
        platform: Some(Platform::Twitch),
        at: format!("{}:00.000Z", stamp.replace(' ', "T")),
        id: None,
    };
    let all = vec![
        row(
            "2026-12-17 20:14",
            "pixelpond",
            "that shade of green though",
        ),
        row(
            "2026-12-16 19:02",
            "pixelpond",
            "pond at golden hour is my favourite",
        ),
        row("2026-12-12 21:40", "kiwi_static", "the audio sounds great"),
    ];
    // a search keeps the lines with the word, as the archive would
    let word = q.map(|q| q.trim().to_lowercase()).unwrap_or_default();
    let mut rows: Vec<Row> = all
        .into_iter()
        .filter(|r| r.text.to_lowercase().contains(&word))
        .collect();
    // a room's log is that room's lines, oldest first
    if let Src::Around { room, .. } = src {
        rows.retain(|r| &r.room == room);
        rows.sort_by(|a, b| a.at.cmp(&b.at));
    }
    let _ = tx.send(Ok((rows, None)));
    rx
}

impl Log {
    fn new(src: Src, start: Start) -> Log {
        Log {
            src,
            rows: Vec::new(),
            next: None,
            asked: None,
            rx: None,
            ended: false,
            why: None,
            q: None,
            typing: None,
            empties: 0,
            top: 0,
            start,
            here: None,
            back: None,
        }
    }

    /// one person's log, from their newest line.
    pub(crate) fn open(platform: Platform, name: &str, start: Start) -> Log {
        let mut l = Log::new(Src::Person(platform, name.to_string()), start);
        l.rx = Some(start(&l.src, None, None));
        l
    }

    /// the archive search, waiting for its words; `here` is the room tab narrows it to.
    pub(crate) fn archive(here: Option<String>, start: Start) -> Log {
        let mut l = Log::new(Src::Archive(None), start);
        l.typing = Some(String::new());
        l.here = here;
        l
    }

    /// the said-your-name list: `page` is the account's answer, read on its own thread (it holds the login);
    /// a room's log opened from a line is asked the ordinary way, with `start`.
    pub(crate) fn named(page: Receiver<Answer>, start: Start) -> Log {
        let mut l = Log::new(Src::Named, start);
        l.rx = Some(page);
        l
    }

    /// enter: the room's log at the line on top (the selected one), over this view; esc comes back.
    fn open_around(&mut self) {
        if matches!(self.src, Src::Around { .. }) {
            return;
        }
        let Some(r) = self.rows.get(self.top) else {
            return;
        };
        let platform = match (&self.src, r.platform) {
            (_, Some(p)) => p,
            (Src::Person(p, _), None) => *p,
            _ => return,
        };
        if r.room.is_empty() || heatsync_core::iso::parse(&r.at).is_none() {
            return;
        }
        let src = Src::Around {
            platform,
            room: r.room.clone(),
            at: r.at.clone(),
            id: r.id.clone(),
        };
        let mut around = Log::new(src, self.start);
        around.rx = Some((self.start)(&around.src, None, None));
        let back = std::mem::replace(self, around);
        self.back = Some(Box::new(back));
    }

    /// tab on the archive search: only the room of the tab it came from, or every room again.
    fn toggle_room(&mut self) {
        let Src::Archive(room) = &self.src else {
            return;
        };
        let Some(here) = self.here.clone() else {
            return;
        };
        self.src = Src::Archive(if room.is_some() { None } else { Some(here) });
        if self.q.is_some() {
            self.search(self.q.clone());
        }
    }

    /// the line a room's log was opened at: its place, by id, else the first at or after its time.
    fn marked(&self) -> Option<usize> {
        let Src::Around { at, id, .. } = &self.src else {
            return None;
        };
        if let Some(i) = id
            .as_ref()
            .and_then(|id| self.rows.iter().position(|r| r.id.as_ref() == Some(id)))
        {
            return Some(i);
        }
        let t = heatsync_core::iso::parse(at)?;
        self.rows
            .iter()
            .position(|r| heatsync_core::iso::parse(&r.at).is_some_and(|x| x >= t))
    }

    /// take a finished page, and ask the next when the view is near the end.
    pub(crate) fn pump(&mut self) {
        if let Some(got) = self.rx.as_ref().map(Receiver::try_recv) {
            match got {
                Ok(Ok((rows, next))) => {
                    self.rx = None;
                    self.why = None;
                    // a room's log opens with its line a few rows down, the lines before it above
                    let first = self.rows.is_empty();
                    self.empties = if rows.is_empty() { self.empties + 1 } else { 0 };
                    let room = MAX_ROWS.saturating_sub(self.rows.len());
                    self.rows.extend(rows.into_iter().take(room));
                    // a cursor that comes back as it went, or a full list, is the end
                    self.ended = next.is_none()
                        || next == self.asked
                        || self.rows.len() >= MAX_ROWS
                        || self.empties >= EMPTY_PAGES;
                    self.next = next;
                    if let (true, Some(i)) = (first, self.marked()) {
                        self.top = i.saturating_sub(3);
                    }
                }
                Ok(Err(why)) => {
                    self.rx = None;
                    self.why = Some(why);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                    self.why = Some(LogWhy::Failed);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.rx.is_none()
            && !self.ended
            && self.why.is_none()
            && self.top + NEAR >= self.rows.len()
        {
            if let Some(c) = self.next.clone() {
                self.asked = Some(c.clone());
                self.rx = Some((self.start)(&self.src, Some(c), self.q.clone()));
            }
        }
    }

    /// start over from the newest line: for `q`, or all of it when none.
    fn search(&mut self, q: Option<String>) {
        self.rows.clear();
        self.next = None;
        self.asked = None;
        self.ended = false;
        self.why = None;
        self.empties = 0;
        self.top = 0;
        // the archive search reads nothing without a word: it waits for one
        let waits = matches!(self.src, Src::Archive(_)) && q.is_none();
        self.rx = (!waits).then(|| (self.start)(&self.src, None, q.clone()));
        self.q = q;
    }

    /// a key while the search is being typed.
    fn typed(&mut self, k: KeyEvent) {
        let Some(mut t) = self.typing.take() else {
            return;
        };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => return,
            KeyCode::Enter => {
                let q = t.trim().to_string();
                let q = (!q.is_empty()).then_some(q);
                if q != self.q {
                    self.search(q);
                }
                return;
            }
            KeyCode::Backspace => {
                t.pop();
            }
            KeyCode::Char('u') if ctrl => t.clear(),
            KeyCode::Char(c) if !ctrl && t.chars().count() < MAX_QUERY => t.push(c),
            _ => {}
        }
        self.typing = Some(t);
    }

    /// a key while the log is up; true = close it (go back to the card, or to the chat).
    pub(crate) fn key(&mut self, k: KeyEvent) -> bool {
        if self.typing.is_some() {
            // the archive search that never had a word: esc while typing the first one closes it
            if k.code == KeyCode::Esc && matches!(self.src, Src::Archive(_)) && self.q.is_none() {
                return true;
            }
            self.typed(k);
            return false;
        }
        let last = self.rows.len().saturating_sub(1);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let around = matches!(self.src, Src::Around { .. });
        let archive = matches!(self.src, Src::Archive(_));
        let named = matches!(self.src, Src::Named);
        match k.code {
            // a room's log goes back to the view it was opened from
            KeyCode::Esc | KeyCode::Char('q' | 'h') if self.back.is_some() => {
                if let Some(b) = self.back.take() {
                    *self = *b;
                }
            }
            KeyCode::Enter => self.open_around(),
            KeyCode::Tab if archive => self.toggle_room(),
            // the archive search has no "all of it" to fall back to: esc closes it
            KeyCode::Char('/') if !around && !named => {
                self.typing = Some(self.q.clone().unwrap_or_default())
            }
            // esc takes a person's search off first: the whole log again, then it goes back
            KeyCode::Esc if self.q.is_some() && !archive => self.search(None),
            KeyCode::Esc | KeyCode::Char('q' | 'h') => return true,
            KeyCode::Char('j') | KeyCode::Down => self.top = (self.top + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => self.top = self.top.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.top = (self.top + PAGE_ROWS).min(last),
            KeyCode::Char('d') if ctrl => self.top = (self.top + PAGE_ROWS).min(last),
            KeyCode::PageUp => self.top = self.top.saturating_sub(PAGE_ROWS),
            KeyCode::Char('u') if ctrl => self.top = self.top.saturating_sub(PAGE_ROWS),
            KeyCode::Char('g') | KeyCode::Home => self.top = 0,
            KeyCode::Char('G') | KeyCode::End => self.top = last,
            _ => {}
        }
        false
    }

    /// the head: whose log, or what is searched, or which room; then the search (being typed, with its
    /// block cursor, or the one that is on, or how to start one).
    fn head(&self) -> Line<'static> {
        let strong = palette::TEXT
            .add_modifier(ratatui::style::Modifier::BOLD | ratatui::style::Modifier::UNDERLINED);
        let mut out = match &self.src {
            Src::Person(_, name) => vec![
                Span::raw(" "),
                Span::styled(name.clone(), strong),
                Span::styled(format!("  {}", tr("userlog.title")), palette::DIM),
            ],
            Src::Archive(room) => {
                let mut v = vec![
                    Span::raw(" "),
                    Span::styled(tr("archive.title").to_string(), strong),
                ];
                if let Some(r) = room {
                    v.push(Span::styled(
                        format!("  {}", trf("archive.in_room", &[("room", r)])),
                        palette::DIM,
                    ));
                }
                v
            }
            Src::Named => vec![
                Span::raw(" "),
                Span::styled(tr("named.title").to_string(), strong),
            ],
            Src::Around { room, at, .. } => vec![
                Span::raw(" "),
                Span::styled(format!("#{room}"), strong),
                Span::styled(
                    format!(
                        "  {}",
                        trf("archive.around", &[("day", at.get(..10).unwrap_or(""))])
                    ),
                    palette::DIM,
                ),
            ],
        };
        match (&self.typing, &self.q, &self.src) {
            (Some(t), _, _) => {
                out.push(Span::raw(format!("  /{t}")));
                out.push(Span::styled(
                    " ",
                    ratatui::style::Style::new().add_modifier(ratatui::style::Modifier::REVERSED),
                ));
            }
            (None, Some(q), _) => out.push(Span::raw(format!("  /{q}"))),
            (None, None, Src::Around { .. } | Src::Named) => {}
            (None, None, _) => out.push(Span::styled(
                format!("  / {}", tr("draw.h_filter")),
                palette::DIM,
            )),
        }
        Line::from(out)
    }

    /// the log as lines, `width` x `height`: a head, then rows from `top`. the top row is the one enter
    /// opens (reversed); in a room's log, the line it was opened at is.
    pub(crate) fn lines(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let w = usize::from(width).saturating_sub(2).max(8);
        let mut out = vec![self.head()];
        let room = usize::from(height).saturating_sub(3).max(1);
        let pick = match self.src {
            Src::Around { .. } => self.marked(),
            _ => Some(self.top),
        };
        for (i, r) in self.rows.iter().enumerate().skip(self.top).take(room) {
            let text = match &self.src {
                Src::Person(..) => format!("{}  #{}  {}", r.stamp, r.room, r.text),
                Src::Archive(_) | Src::Named => {
                    format!("{}  #{}  {}: {}", r.stamp, r.room, r.who, r.text)
                }
                Src::Around { .. } => {
                    format!("{}  {}: {}", r.at.get(11..19).unwrap_or(""), r.who, r.text)
                }
            };
            let line: String = text.chars().take(w).collect();
            let style = if pick == Some(i) {
                palette::SEL
            } else {
                palette::TEXT
            };
            out.push(Line::from(vec![Span::raw(" "), Span::styled(line, style)]));
        }
        let archive = matches!(self.src, Src::Archive(_));
        let word = if let Some(why) = self.why {
            Some(match (why, &self.src) {
                (LogWhy::Hidden, _) => tr("userlog.hidden"),
                (LogWhy::Failed, Src::Person(..)) => tr("userlog.failed"),
                (LogWhy::Named(key), _) => tr(key),
                (LogWhy::Failed, _) => tr("archive.failed"),
            })
        } else if self.rx.is_some() {
            Some(tr("userlog.loading"))
        } else if archive && self.q.is_none() && self.typing.is_none() {
            Some(tr("archive.type"))
        } else if self.rows.is_empty() && self.q.is_some() {
            Some(tr("find.none"))
        } else if self.rows.is_empty() && matches!(self.src, Src::Around { .. }) {
            Some(tr("archive.around_none"))
        } else if self.rows.is_empty() && !archive {
            Some(tr("userlog.none"))
        } else if self.ended && !self.rows.is_empty() && self.top + room >= self.rows.len() {
            Some(tr("userlog.end"))
        } else {
            None
        };
        if let Some(t) = word {
            out.push(Line::styled(format!(" {t}"), palette::DIM));
        }
        out
    }

    /// the archive search is narrowed to a room, and which; or it can be (tab), or neither.
    pub(crate) fn scope(&self) -> Option<bool> {
        match &self.src {
            Src::Archive(room) if self.here.is_some() => Some(room.is_some()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
