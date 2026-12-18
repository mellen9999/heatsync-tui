//! a panel list on the main area: blocked terms, unban requests, chatters. j/k move, ctrl-d/u
//! half pages, g/G ends, `/` filters, esc or q closes; a and x work on the row under the cursor
//! (a change is asked about first, or takes a note first). nothing here touches the network:
//! a key says what it wants as an [`Act`] and the state (state.rs) does it off the screen's thread.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::modpanel::lists::{Level, Listing, Row, Tools, NOTE_MAX, TERM_MAX, TERM_MIN};
use heatsync_core::modpanel::{self, Cmd, Screen as Kind};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::palette;
use heatsync_core::cmds;

/// a change to ask the server for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    AddTerm(String),
    RemoveTerm(String),
    Resolve {
        id: String,
        approve: bool,
        note: String,
    },
    /// let a held message through, or throw it away.
    Held {
        id: String,
        allow: bool,
    },
    /// shield mode on or off.
    Shield(bool),
    /// automod's overall level.
    Level(u8),
    /// one panel command, typed whole (`/endpoll`), run in the room the list was opened for.
    Cmd(String),
}

/// what a key asks of the screen's owner.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Act {
    None,
    Close,
    Refresh,
    Run(Op),
    /// open another list for the same room.
    Open(Kind),
    /// leave the list and put this command in the box; nothing runs until it is sent from there.
    Fill(String),
}

/// what enter does on a row of the tools screen.
enum Pick {
    /// shield mode flips, after a y.
    Shield(bool),
    /// a read: it runs at once, in this list's room.
    Read(String),
    /// another list opens.
    Open(Kind),
    /// a change that cannot be taken back: the room is named and a y is waited for.
    Ask(String, &'static str),
    /// the command goes to the box to be finished or sent from there.
    Box(String),
    /// nothing (the automod row changes with h and l).
    Nothing,
}

/// a line being typed or a yes/no waiting under the list.
#[derive(Debug)]
enum Ask {
    /// a new blocked term.
    Term(String),
    /// the note that goes with a denial.
    Note {
        id: String,
        who: String,
        text: String,
    },
    /// a change that waits for `y`.
    Sure { op: Op, words: String },
}

/// the most held messages kept: a raid on a busy channel holds far more than anyone reads, and the
/// oldest are the ones twitch has long since let go.
const HELD_MAX: usize = 500;

pub(crate) struct Screen {
    pub(crate) kind: Kind,
    pub(crate) chan: String,
    rows: Vec<Row>,
    total: Option<u64>,
    more: bool,
    cursor: usize,
    filter: String,
    /// typing after `/`: keys edit the filter instead of moving.
    typing: bool,
    loading: bool,
    /// what the last change or read said, and whether it went well.
    notice: Option<(bool, String)>,
    ask: Option<Ask>,
    /// the channel's number, once a read has learned it (a held-message watch is asked by it).
    pub(crate) room: Option<String>,
    /// what the tools screen last read: shield mode, automod's level.
    tools: Tools,
    /// how many times the visible rows were worked out.
    #[cfg(test)]
    filtered: std::cell::Cell<u32>,
}

impl Screen {
    pub(crate) fn new(kind: Kind, chan: String) -> Screen {
        Screen {
            kind,
            chan,
            rows: Vec::new(),
            total: None,
            more: false,
            cursor: 0,
            filter: String::new(),
            typing: false,
            loading: true,
            notice: None,
            ask: None,
            room: None,
            tools: Tools::default(),
            #[cfg(test)]
            filtered: std::cell::Cell::new(0),
        }
    }

    /// a read or a change is out: the next one waits for its answer.
    pub(crate) fn loading(&self) -> bool {
        self.loading
    }

    #[cfg(test)]
    pub(crate) fn rows_kept(&self) -> usize {
        self.rows.len()
    }

    #[cfg(test)]
    pub(crate) fn filtered(&self) -> u32 {
        self.filtered.get()
    }

    /// the id of the row under the cursor.
    #[cfg(test)]
    pub(crate) fn cursor_id(&self) -> Option<String> {
        self.under().map(|r| r.id)
    }

    pub(crate) fn busy(&mut self) {
        self.loading = true;
    }

    /// the list landed (or could not be read: what showed stays, and the words say why).
    pub(crate) fn set(&mut self, got: Result<Listing, String>) {
        self.loading = false;
        match got {
            Ok(l) => {
                let rows = match l.tools {
                    Some(t) => {
                        self.tools = t;
                        tool_rows(&t)
                    }
                    None => l.rows,
                };
                self.keeping(|s| {
                    s.rows = rows;
                    s.cap();
                });
                if let Some(n) = l.note {
                    self.notice = Some((false, n));
                }
                self.total = l.total;
                self.more = l.more;
                self.room = l.room.or(self.room.take());
            }
            Err(e) => self.notice = Some((false, e)),
        }
        self.clamp();
    }

    /// a change answered.
    pub(crate) fn said(&mut self, ok: bool, text: String) {
        self.notice = Some((ok, text));
    }

    /// a message automod just held, shown at the top (one already shown stays as it is).
    pub(crate) fn hold(&mut self, row: Row) {
        if self.kind == Kind::Held && !self.rows.iter().any(|r| r.id == row.id) {
            self.keeping(|s| {
                s.rows.insert(0, row);
                s.cap();
            });
        }
    }

    /// a held message was settled (by anyone): it leaves the list.
    pub(crate) fn settle(&mut self, id: &str) {
        self.keeping(|s| s.rows.retain(|r| r.id != id));
    }

    /// a held list keeps its newest `HELD_MAX` rows (the oldest are last).
    fn cap(&mut self) {
        if self.kind == Kind::Held {
            self.rows.truncate(HELD_MAX);
        }
    }

    /// change the rows, then put the cursor back on the message it was on, found by its id: the
    /// cursor counts visible rows, so a row that came or went above it, or one a typed filter
    /// hides, must not move what the next key acts on. a row that is gone leaves it where it was.
    fn keeping(&mut self, change: impl FnOnce(&mut Screen)) {
        let id = self.under().map(|r| r.id);
        change(self);
        let at = id.and_then(|id| self.visible().iter().position(|r| r.id == id));
        match at {
            Some(i) => self.cursor = i,
            None => self.clamp(),
        }
    }

    fn visible(&self) -> Vec<&Row> {
        #[cfg(test)]
        self.filtered.set(self.filtered.get() + 1);
        let q = self.filter.trim().to_lowercase();
        self.rows
            .iter()
            .filter(|r| q.is_empty() || r.text.to_lowercase().contains(&q))
            .collect()
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.visible().len().saturating_sub(1));
    }

    fn step(&mut self, delta: isize) {
        let n = self.visible().len();
        if n > 0 {
            self.cursor = self.cursor.saturating_add_signed(delta).min(n - 1);
        }
    }

    fn under(&self) -> Option<Row> {
        self.visible().get(self.cursor).map(|r| (*r).clone())
    }

    /// the keys this list answers, for the footer: (key, words' locale key).
    pub(crate) fn hints(&self) -> Vec<(&'static str, &'static str)> {
        if self.ask.is_some() {
            return vec![("enter", "panel.h_send"), ("esc", "panel.h_cancel")];
        }
        let mut h = vec![("jk", "draw.h_move"), ("/", "draw.h_filter")];
        match self.kind {
            Kind::Blocked => h.extend([("a", "panel.h_add"), ("x", "panel.h_remove")]),
            Kind::Unban => h.extend([("y", "panel.h_approve"), ("x", "panel.h_deny")]),
            Kind::Held => h.extend([("a", "panel.h_allow"), ("x", "panel.h_deny")]),
            Kind::Tools => {
                h.push(match self.pick_of() {
                    Pick::Nothing => ("hl", "panel.h_level"),
                    Pick::Read(_) | Pick::Open(_) => ("enter", "panel.h_run"),
                    Pick::Ask(..) | Pick::Shield(_) => ("enter", "panel.h_ask"),
                    Pick::Box(_) => ("enter", "panel.h_box"),
                });
                if !matches!(self.pick_of(), Pick::Nothing) {
                    h.push(("hl", "panel.h_level"));
                }
            }
            Kind::Chatters => {}
        }
        h.extend([("r", "panel.h_refresh"), ("esc", "draw.h_close")]);
        h
    }

    pub(crate) fn key(&mut self, k: KeyEvent, half: usize) -> Act {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.ask.is_some() {
            return self.answer(k, ctrl);
        }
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
                KeyCode::Char(c) if !ctrl && !c.is_control() => self.filter.push(c),
                _ => {}
            }
            self.cursor = 0;
            return Act::None;
        }
        self.notice = None;
        let end = self.visible().len().saturating_sub(1);
        match k.code {
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.cursor = 0;
            }
            KeyCode::Esc | KeyCode::Char('q') => return Act::Close,
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::Char('d') if ctrl => self.step(half as isize),
            KeyCode::Char('u') if ctrl => self.step(-(half as isize)),
            KeyCode::Char('g') | KeyCode::Home => self.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => self.cursor = end,
            KeyCode::Char('/') => self.typing = true,
            KeyCode::Char('r') if !ctrl => return Act::Refresh,
            KeyCode::Char('a') if !ctrl && self.kind == Kind::Blocked => {
                self.ask = Some(Ask::Term(String::new()))
            }
            KeyCode::Char('x') | KeyCode::Delete if self.kind == Kind::Blocked => {
                if let Some(r) = self.under() {
                    let words = trf("panel.q_remove", &[("item", &r.text)]);
                    self.ask = Some(Ask::Sure {
                        op: Op::RemoveTerm(r.id),
                        words,
                    });
                }
            }
            KeyCode::Enter if self.kind == Kind::Tools => return self.pick(),
            KeyCode::Char('h' | 'l') | KeyCode::Left | KeyCode::Right
                if self.kind == Kind::Tools =>
            {
                let more = matches!(k.code, KeyCode::Char('l') | KeyCode::Right);
                if let (Some(r), Some(Level::Overall(n))) = (self.under(), self.tools.level) {
                    if r.id == "automod" {
                        let to = if more {
                            n.saturating_add(1).min(4)
                        } else {
                            n.saturating_sub(1)
                        };
                        if to != n {
                            return Act::Run(Op::Level(to));
                        }
                    }
                }
            }
            KeyCode::Char(c @ ('a' | 'x')) if !ctrl && self.kind == Kind::Held => {
                if let Some(r) = self.under() {
                    return Act::Run(Op::Held {
                        id: r.id,
                        allow: c == 'a',
                    });
                }
            }
            KeyCode::Char('y') if self.kind == Kind::Unban => {
                if let Some(r) = self.under() {
                    let words = trf("panel.q_approve", &[("item", &who(&r))]);
                    self.ask = Some(Ask::Sure {
                        op: Op::Resolve {
                            id: r.id,
                            approve: true,
                            note: String::new(),
                        },
                        words,
                    });
                }
            }
            KeyCode::Char('x') if self.kind == Kind::Unban => {
                if let Some(r) = self.under() {
                    self.ask = Some(Ask::Note {
                        who: who(&r),
                        id: r.id,
                        text: String::new(),
                    });
                }
            }
            _ => {}
        }
        Act::None
    }

    /// what enter does on the row under the cursor.
    fn pick_of(&self) -> Pick {
        let Some(r) = self.under() else {
            return Pick::Nothing;
        };
        match r.id.as_str() {
            "shield" => self
                .tools
                .shield
                .map_or(Pick::Nothing, |on| Pick::Shield(!on)),
            "automod" => Pick::Nothing,
            cmd => match modpanel::parse(cmd) {
                Some(Ok(Cmd::Screen(k))) => Pick::Open(k),
                Some(Ok(Cmd::Modes | Cmd::Predictions)) => Pick::Read(cmd.to_string()),
                Some(Ok(Cmd::EndPoll)) => Pick::Ask(cmd.to_string(), "panel.q_endpoll"),
                Some(Ok(Cmd::Lock)) => Pick::Ask(cmd.to_string(), "panel.q_lock"),
                Some(Ok(Cmd::Cancel)) => Pick::Ask(cmd.to_string(), "panel.q_cancel"),
                _ => Pick::Box(cmd.to_string()),
            },
        }
    }

    /// enter on a row of the tools screen: a read runs, a change asks first, the rest goes to the box.
    fn pick(&mut self) -> Act {
        match self.pick_of() {
            Pick::Nothing => Act::None,
            Pick::Open(k) => Act::Open(k),
            Pick::Read(cmd) => Act::Run(Op::Cmd(cmd)),
            Pick::Box(cmd) => Act::Fill(cmd),
            Pick::Shield(on) => {
                let words = trf(
                    if on {
                        "panel.q_shield_on"
                    } else {
                        "panel.q_shield_off"
                    },
                    &[("chan", &self.chan)],
                );
                self.ask = Some(Ask::Sure {
                    op: Op::Shield(on),
                    words,
                });
                Act::None
            }
            Pick::Ask(cmd, key) => {
                let words = trf(key, &[("chan", &self.chan)]);
                self.ask = Some(Ask::Sure {
                    op: Op::Cmd(cmd),
                    words,
                });
                Act::None
            }
        }
    }

    /// a key while a line is being typed or a yes/no waits.
    fn answer(&mut self, k: KeyEvent, ctrl: bool) -> Act {
        let Some(ask) = self.ask.take() else {
            return Act::None;
        };
        let (mut buf, max) = match &ask {
            Ask::Sure { op, .. } => {
                // only a y says yes: anything else is a no, and nothing was changed
                return match (k.code, op) {
                    (KeyCode::Char('y'), op) if !ctrl => Act::Run(op.clone()),
                    _ => Act::None,
                };
            }
            Ask::Term(t) => (t.clone(), TERM_MAX),
            Ask::Note { text, .. } => (text.clone(), NOTE_MAX),
        };
        match k.code {
            KeyCode::Esc => return Act::None,
            KeyCode::Enter => match ask {
                Ask::Term(_) => {
                    let term = buf.trim().to_string();
                    if term.chars().count() < TERM_MIN {
                        self.notice = Some((false, tr("panel.term_short").to_string()));
                        self.ask = Some(Ask::Term(buf));
                        return Act::None;
                    }
                    return Act::Run(Op::AddTerm(term));
                }
                Ask::Note { id, .. } => {
                    return Act::Run(Op::Resolve {
                        id,
                        approve: false,
                        note: buf.trim().to_string(),
                    })
                }
                Ask::Sure { .. } => unreachable!("handled above"),
            },
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char('u') if ctrl => buf.clear(),
            KeyCode::Char(c) if !ctrl && !c.is_control() && buf.chars().count() < max => {
                buf.push(c)
            }
            _ => {}
        }
        self.ask = Some(match ask {
            Ask::Term(_) => Ask::Term(buf),
            Ask::Note { id, who, .. } => Ask::Note { id, who, text: buf },
            sure => sure,
        });
        Act::None
    }

    /// the header line, a notice, as many rows as fit in `h` (scrolled to keep the cursor on
    /// screen, the cursor row reversed), and the question or the line being typed at the bottom.
    pub(crate) fn lines(&self, w: u16, h: u16) -> Vec<Line<'static>> {
        let w = w as usize;
        let shown = self.visible();
        let n = shown.len();
        let count = match (self.kind, self.total) {
            (Kind::Tools, _) => String::new(),
            (_, Some(t)) => format!(" · {t}"),
            (_, None) => format!(" · {}{}", self.rows.len(), if self.more { "+" } else { "" }),
        };
        let mut head = vec![
            Span::styled(format!(" {} ", self.title()), palette::TAG),
            Span::styled(format!(" {}{count}", self.chan), palette::DIM),
        ];
        if self.typing || !self.filter.is_empty() {
            head.push(Span::styled(format!("  /{}", self.filter), palette::TEXT));
            if self.typing {
                head.push(Span::styled("\u{2588}", palette::TEXT));
            }
        }
        if self.loading {
            head.push(Span::styled(
                format!("   {}", tr("picker.loading")),
                palette::DIM,
            ));
        }
        let mut out = vec![Line::from(head)];
        if let Some((ok, text)) = &self.notice {
            let style = if *ok { palette::LIVE } else { palette::WARN };
            out.push(Line::from(Span::styled(format!(" {text}"), style)));
        }
        if n == 0 && !self.loading {
            let msg = if self.rows.is_empty() {
                tr("panel.list_empty")
            } else {
                tr("inventory.list_no_match")
            };
            out.push(Line::from(Span::styled(format!(" {msg}"), palette::DIM)));
        }
        let prompt = self.prompt();
        let room = (h as usize).saturating_sub(out.len() + usize::from(prompt.is_some()));
        let start = if self.cursor < room {
            0
        } else {
            self.cursor + 1 - room
        };
        for (i, r) in shown.into_iter().enumerate().skip(start).take(room) {
            out.push(row(r, w, i == self.cursor));
        }
        if let Some(p) = prompt {
            while out.len() + 1 < h as usize {
                out.push(Line::default());
            }
            out.push(p);
        }
        out
    }

    fn title(&self) -> &'static str {
        tr(match self.kind {
            Kind::Blocked => "panel.mode_blocked",
            Kind::Unban => "panel.mode_unban",
            Kind::Chatters => "panel.mode_chatters",
            Kind::Held => "panel.mode_held",
            Kind::Tools => "panel.mode_tools",
        })
    }

    fn prompt(&self) -> Option<Line<'static>> {
        let (text, typing) = match self.ask.as_ref()? {
            Ask::Term(t) => (format!(" {}: {t}", tr("panel.p_term")), true),
            Ask::Note { who, text, .. } => (
                format!(" {}: {text}", trf("panel.p_note", &[("who", who)])),
                true,
            ),
            Ask::Sure { words, .. } => (format!(" {words}"), false),
        };
        let mut spans = vec![Span::styled(text, palette::HEAD)];
        if typing {
            spans.push(Span::styled("\u{2588}", palette::TEXT));
        }
        Some(Line::from(spans))
    }
}

/// the tools screen: shield and automod live, then every mod command with what it does. a
/// command's id is the command itself, so enter can take it to the box.
fn tool_rows(t: &Tools) -> Vec<Row> {
    let state = |on: Option<bool>| match on {
        Some(true) => tr("panel.t_on"),
        Some(false) => tr("panel.t_off"),
        None => tr("panel.t_unknown"),
    };
    let level = match t.level {
        Some(Level::Overall(n)) => format!("{n}/4 · {}", tr("panel.t_hl")),
        Some(Level::ByCategory) => tr("panel.t_custom").to_string(),
        None => tr("panel.t_unknown").to_string(),
    };
    let mut rows = vec![
        Row {
            id: "shield".into(),
            text: tr("panel.t_shield").into(),
            meta: format!("{} · {}", state(t.shield), tr("panel.t_flip")),
        },
        Row {
            id: "automod".into(),
            text: tr("panel.t_automod").into(),
            meta: level,
        },
    ];
    let mods: Vec<_> = cmds::TABLE
        .iter()
        .filter(|s| s.group == cmds::Group::Mod)
        .collect();
    let wide = mods.iter().map(|s| s.usage().width()).max().unwrap_or(0);
    let wide = wide.max(rows.iter().map(|r| r.text.width()).max().unwrap_or(0));
    for r in &mut rows {
        let pad = wide.saturating_sub(r.text.width());
        r.text.push_str(&" ".repeat(pad));
    }
    rows.extend(mods.iter().map(|s| {
        let pad = wide.saturating_sub(s.usage().width());
        Row {
            id: format!("/{}", s.name),
            text: format!("{}{}", s.usage(), " ".repeat(pad)),
            meta: tr(s.desc).to_string(),
        }
    }));
    rows
}

/// who a request is from: the name before its colon.
fn who(r: &Row) -> String {
    r.text.split(':').next().unwrap_or("").to_string()
}

fn row(r: &Row, w: usize, selected: bool) -> Line<'static> {
    // cut by what the terminal shows (a wide character is two cells), not by count
    let meta = if r.meta.is_empty() {
        String::new()
    } else {
        format!("  {}", r.meta)
    };
    let room = w.saturating_sub(meta.width() + 2);
    let mut text = String::new();
    for c in r.text.chars() {
        if text.width() + c.width().unwrap_or(0) > room {
            break;
        }
        text.push(c);
    }
    if selected {
        let line = format!(" {text}{meta}");
        let fill = w.saturating_sub(line.width());
        return Line::from(Span::styled(
            format!("{line}{}", " ".repeat(fill)),
            palette::SEL,
        ));
    }
    Line::from(vec![
        Span::styled(format!(" {text}"), palette::TEXT),
        Span::styled(meta, palette::DIM),
    ])
}
