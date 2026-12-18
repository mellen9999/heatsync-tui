//! everything one person has said, without leaving the app: `h` on their card reads their whole
//! history from the public archive (`/api/archive/user/<platform>/<name>/messages`, the page the log
//! site has), newest first, every room, a hundred lines a page. j/k and the page keys scroll; near the
//! end the next page is asked for by itself. `/` searches everything they said: type a word and enter,
//! esc takes the search off (the whole log again), esc again goes back to the card. nothing leaves the machine
//! but the name and platform on the card, to heatsync's own archive.

use std::sync::mpsc::{channel, Receiver};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::tr;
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

/// one line of their log, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    stamp: String,
    room: String,
    text: String,
}

/// a page as rows, and where the next one starts; or why there is none.
pub(crate) type Answer = Result<(Vec<Row>, Option<String>), LogWhy>;
/// how a page is asked for: over the network, or (the demo, a test) from somewhere else.
pub(crate) type Start = fn(Platform, String, Option<String>, Option<String>) -> Receiver<Answer>;

pub(crate) struct Log {
    platform: Platform,
    name: String,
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
        })
        .filter(|r| !r.text.is_empty())
        .collect();
    (rows, p.next_cursor.filter(|c| c.len() <= CURSOR_MAX))
}

/// the archive, on its own thread.
pub(crate) fn ask(
    platform: Platform,
    name: String,
    cursor: Option<String>,
    q: Option<String>,
) -> Receiver<Answer> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ =
            tx.send(http::user_log(platform, &name, cursor.as_deref(), q.as_deref()).map(rows_of));
    });
    rx
}

/// `--mock` never leaves the machine: three made-up lines.
pub(crate) fn mock_ask(
    _: Platform,
    _: String,
    _: Option<String>,
    q: Option<String>,
) -> Receiver<Answer> {
    let (tx, rx) = channel();
    let row = |stamp: &str, room: &str, text: &str| Row {
        stamp: stamp.into(),
        room: room.into(),
        text: text.into(),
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
    let rows = all
        .into_iter()
        .filter(|r| r.text.to_lowercase().contains(&word))
        .collect();
    let _ = tx.send(Ok((rows, None)));
    rx
}

impl Log {
    pub(crate) fn open(platform: Platform, name: &str, start: Start) -> Log {
        Log {
            platform,
            name: name.to_string(),
            rows: Vec::new(),
            next: None,
            asked: None,
            rx: Some(start(platform, name.to_string(), None, None)),
            ended: false,
            why: None,
            q: None,
            typing: None,
            empties: 0,
            top: 0,
            start,
        }
    }

    /// take a finished page, and ask the next when the view is near the end.
    pub(crate) fn pump(&mut self) {
        if let Some(got) = self.rx.as_ref().map(Receiver::try_recv) {
            match got {
                Ok(Ok((rows, next))) => {
                    self.rx = None;
                    self.why = None;
                    self.empties = if rows.is_empty() { self.empties + 1 } else { 0 };
                    let room = MAX_ROWS.saturating_sub(self.rows.len());
                    self.rows.extend(rows.into_iter().take(room));
                    // a cursor that comes back as it went, or a full list, is the end
                    self.ended = next.is_none()
                        || next == self.asked
                        || self.rows.len() >= MAX_ROWS
                        || self.empties >= EMPTY_PAGES;
                    self.next = next;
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
                self.rx = Some((self.start)(
                    self.platform,
                    self.name.clone(),
                    Some(c),
                    self.q.clone(),
                ));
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
        self.rx = Some((self.start)(
            self.platform,
            self.name.clone(),
            None,
            q.clone(),
        ));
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

    /// a key while the log is up; true = go back to the card.
    pub(crate) fn key(&mut self, k: KeyEvent) -> bool {
        if self.typing.is_some() {
            self.typed(k);
            return false;
        }
        let last = self.rows.len().saturating_sub(1);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            // esc takes a search off first: the whole log again, then it goes back
            KeyCode::Esc if self.q.is_some() => self.search(None),
            KeyCode::Char('/') => self.typing = Some(self.q.clone().unwrap_or_default()),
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

    /// the log as lines, `width` x `height`: a head, then rows from `top`, newest first.
    pub(crate) fn lines(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let w = usize::from(width).saturating_sub(2).max(8);
        let mut out = vec![Line::from(vec![
            Span::raw(" "),
            Span::styled(
                self.name.clone(),
                palette::TEXT.add_modifier(
                    ratatui::style::Modifier::BOLD | ratatui::style::Modifier::UNDERLINED,
                ),
            ),
            Span::styled(format!("  {}", tr("userlog.title")), palette::DIM),
        ])];
        // the search: being typed (with its block cursor), or the one that is on, or how to start one
        match (&self.typing, &self.q) {
            (Some(t), _) => {
                out[0].spans.push(Span::raw(format!("  /{t}")));
                out[0].spans.push(Span::styled(
                    " ",
                    ratatui::style::Style::new().add_modifier(ratatui::style::Modifier::REVERSED),
                ));
            }
            (None, Some(q)) => out[0].spans.push(Span::raw(format!("  /{q}"))),
            (None, None) => out[0].spans.push(Span::styled(
                format!("  / {}", tr("draw.h_filter")),
                palette::DIM,
            )),
        }
        let room = usize::from(height).saturating_sub(3).max(1);
        for r in self.rows.iter().skip(self.top).take(room) {
            let line: String = format!("{}  #{}  {}", r.stamp, r.room, r.text)
                .chars()
                .take(w)
                .collect();
            out.push(Line::from(vec![
                Span::raw(" "),
                Span::styled(line, palette::TEXT),
            ]));
        }
        let word = if let Some(why) = self.why {
            Some(tr(match why {
                LogWhy::Hidden => "userlog.hidden",
                LogWhy::Failed => "userlog.failed",
            }))
        } else if self.rx.is_some() {
            Some(tr("userlog.loading"))
        } else if self.rows.is_empty() && self.q.is_some() {
            Some(tr("find.none"))
        } else if self.rows.is_empty() {
            Some(tr("userlog.none"))
        } else if self.ended && self.top + room >= self.rows.len() {
            Some(tr("userlog.end"))
        } else {
            None
        };
        if let Some(t) = word {
            out.push(Line::styled(format!(" {t}"), palette::DIM));
        }
        out
    }
}

#[cfg(test)]
mod tests;
