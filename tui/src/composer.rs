//! the message box as the desktop app draws it: no tag, no prompt glyph, the draft wrapped over up to four
//! rows that grow upward from the bottom edge (then it scrolls to keep the cursor in view), a thin bar for
//! a cursor while typing, the words "type to chat" while empty, and `n/limit` at the right end once the
//! draft is within a tenth of what the room takes. a draft that holds emote pictures is the picture box
//! (`boxpics`), one `EMOTE_H` block, drawn by `draw::draw_footer`; the lead, the tail and the counter
//! here are shared with it.

use crate::app::{App, Feed, InputMode};
use crate::draw::{emote_mode, runs};
use crate::layout::EmoteMode;
use crate::palette;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{edit, Channel, Platform, TabKind};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::ops::Range;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// the most rows the box grows to; a longer draft scrolls inside them.
pub(crate) const MAX_ROWS: usize = 4;

/// cells a status or lock message after the draft is always given: the draft wraps early for it.
const TAIL_FIRST_WORDS: usize = 24;

/// the counter shows from this many tenths of the limit (a draft at 9/10 of it).
const COUNT_FROM: usize = 9;

/// is there genuinely no way to send from this tab? the same order `send_line` tries: heatsync login, then
/// the user's own token, then the ws relay. the mock feed echoes locally, so it always composes.
pub(crate) fn readonly(app: &App, here: Option<&Channel>) -> bool {
    let hs = app.hs.is_some();
    here.is_some_and(|ch| match (&app.feed, ch.kind, ch.platform) {
        (Feed::Mock(_), ..) => false,
        // mentions still takes slash commands.
        (_, TabKind::Mentions | TabKind::ModLog, _) => false,
        // the site takes a feed post with no account (talk::post_anon): only a whisper needs the login
        (_, TabKind::Feed, _) => false,
        // a twitch login on this machine sends whispers on its own (a dm still needs the heatsync one)
        (_, TabKind::Whispers, _) => !hs && !crate::devwhispers::device(app),
        // the same ladder the send climbs (input::can_send): the open read socket is no way to send, only the
        // HEATSYNC_TOKEN relay on it is, so a signed-out kick or youtube room says read-only like twitch does
        (_, _, p) => !crate::input::can_send(app, p),
    })
}

/// what stands after the draft: a command's answer, the lock's time left, or (an empty box) the words that
/// say what the box takes. `true` = those words (the placeholder).
pub(crate) struct Tail {
    pub(crate) text: String,
    pub(crate) style: Style,
    pub(crate) hint: bool,
    /// an answer to something done (a command's reply, the lock): the draft leaves it its first words. a
    /// hint is only company and gives way.
    pub(crate) keep: bool,
}

pub(crate) fn tail(app: &App, here: Option<&Channel>) -> Option<Tail> {
    let normal = app.line.mode() == edit::Mode::Normal;
    let said = |text: String, style, keep| Tail {
        text,
        style,
        hint: false,
        keep,
    };
    // a command's reply (usage, "not open: x") has to be visible from the composer: that is where the
    // command was typed
    if let Some(msg) = &app.status {
        Some(said(msg.clone(), palette::WARN, true))
    } else if let Some(why) = crate::lock::line(app) {
        // timed out or banned here: the box says so, with the time left, in place of its hint
        Some(said(why, palette::OVER, true))
    } else if let Some(ch) = here.filter(|_| app.line.is_empty() && !normal) {
        let words: String = match ch.kind {
            TabKind::Feed => tr("draw.hint_feed").into(),
            // one conversation open (`w`): what is typed goes to them
            TabKind::Whispers => match &app.search.with {
                Some(w) => trf("convos.hint_with", &[("name", &w.name)]),
                None => tr("draw.hint_whispers").into(),
            },
            TabKind::Mentions => tr("draw.hint_mentions").into(),
            TabKind::ModLog => tr("draw.hint_modlog").into(),
            TabKind::Replay => tr("draw.hint_replay").into(),
            // a merged tab says where the line goes with its chips, a plain one needs to say nothing but this
            TabKind::Channel => tr("draw.hint_channel").into(),
        };
        Some(Tail {
            text: words,
            style: palette::DIM,
            hint: true,
            keep: false,
        })
    } else if normal {
        Some(said(tr("draw.normal_hint").into(), palette::DIM, false))
    } else {
        None
    }
}

/// what stands before the draft: vi's mode while it is not typing (dim, as the desktop's gutter), a
/// merged tab's chips (lit where the line goes: a reply goes where its line came from), and the reply. the chips
/// that are logos are held cells in the spans, and their built pictures come with them, in order.
pub(crate) fn lead(
    app: &App,
    here: Option<&Channel>,
) -> (Vec<Span<'static>>, Vec<crate::boxpics::BoxPic>) {
    let mut spans = Vec::new();
    let mut pics = Vec::new();
    if app.line.mode() == edit::Mode::Normal {
        spans.push(Span::styled(
            format!("{} ", tr("draw.normal")),
            palette::DIM_TAG,
        ));
    }
    if let Some(ch) = here.filter(|ch| ch.merged() && !ch.kind.is_special()) {
        let from = app
            .reply
            .as_ref()
            .and_then(|(id, _)| crate::input::answered_from(ch, id));
        let row = crate::sendchips::row(app, ch, from.as_ref().map(|(p, c)| (*p, c.as_str())));
        if !row.spans.is_empty() {
            spans.extend(row.spans);
            pics = row.pics;
            spans.push(Span::raw(" "));
        }
    }
    // replying: a dim chip names who, and goes with the message.
    if let Some((_, user)) = &app.reply {
        spans.push(Span::styled(format!("↪@{user} "), palette::DIM_TAG));
    }
    (spans, pics)
}

/// the box's chips as click targets (the mouse only): each on the box's first row, where `lead` draws it.
/// `area` = where the first row is drawn.
pub(crate) fn chip_hits(app: &App, here: Option<&Channel>, area: Rect) {
    if !app.mouse {
        return;
    }
    let Some(ch) = here.filter(|ch| ch.merged() && !ch.kind.is_special()) else {
        return;
    };
    // vi's mode tag stands first in the lead while it is not typing
    let tag = if app.line.mode() == edit::Mode::Normal {
        format!("{} ", tr("draw.normal")).width()
    } else {
        0
    };
    let mut hits = app.hits.borrow_mut();
    for (i, r) in crate::sendchips::cells(app, ch, tag) {
        let x1 = (area.x + r.end).min(area.right());
        if area.x + r.start < x1 {
            hits.push(crate::mouse::Hit {
                y: area.y,
                x0: area.x + r.start,
                x1,
                what: crate::mouse::What::Chip(i),
            });
        }
    }
}

fn cells(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}

/// `n/limit` once the draft is at nine tenths of what the tightest room takes: yellow, red past it.
pub(crate) fn counter(app: &App, here: Option<&Channel>) -> Option<Span<'static>> {
    let text = app.line.text();
    let n = text.chars().count();
    let legs: Vec<Platform> = here
        .map(|ch| crate::input::legs_here(app, ch, None))
        .unwrap_or_default()
        .iter()
        .map(|l| l.0)
        .collect();
    let limit = legs.iter().map(|p| p.max_chars()).min().unwrap_or(500);
    if n * 10 < limit * COUNT_FROM {
        return None;
    }
    let over = heatsync_core::sendto::over_at(&text, &legs).is_some();
    Some(Span::styled(
        format!("{n}/{limit}"),
        if over { palette::OVER } else { palette::WARN },
    ))
}

/// the draft's rows as char ranges, wrapped at `width` cells, the first row with `lead` of them taken. a
/// word that fits moves to the next row whole; one longer than a row is cut at the edge. a space may hang
/// past the edge (it is never what starts a row). the draft's end always has a cell of its own for the
/// cursor, a row more when the last is full.
pub(crate) fn wrap(chars: &[char], lead: usize, width: usize) -> Vec<Range<usize>> {
    let cw = |c: char| UnicodeWidthChar::width(c).unwrap_or(0);
    let mut cap = width.saturating_sub(lead).max(1);
    let mut rows = Vec::new();
    let (mut start, mut used, mut word) = (0, 0, None::<usize>);
    for (i, &c) in chars.iter().enumerate() {
        let w = cw(c);
        if c != ' ' && used + w > cap && i > start {
            let cut = word.filter(|&b| b > start).unwrap_or(i);
            rows.push(start..cut);
            start = cut;
            cap = width.max(1);
            used = chars[cut..i].iter().map(|&c| cw(c)).sum();
            word = None;
        }
        used += w;
        if c == ' ' {
            word = Some(i + 1);
        }
    }
    if used + 1 > cap && !chars.is_empty() {
        rows.push(start..chars.len());
        start = chars.len();
    }
    rows.push(start..chars.len());
    rows
}

/// the row and the cell in it the char `at` stands in.
pub(crate) fn cell_of(
    chars: &[char],
    rows: &[Range<usize>],
    lead: usize,
    at: usize,
) -> (usize, usize) {
    let row = rows
        .iter()
        .position(|r| at < r.end)
        .unwrap_or(rows.len().saturating_sub(1));
    let from = rows.get(row).map_or(0, |r| r.start);
    let before: usize = chars[from..at.min(chars.len()).max(from)]
        .iter()
        .map(|c| UnicodeWidthChar::width(*c).unwrap_or(0))
        .sum();
    (row, before + if row == 0 { lead } else { 0 })
}

/// the box laid out for a width: what is drawn, and so how tall.
struct Plan {
    lead: Vec<Span<'static>>,
    /// the chips' logos that are built, for the first row
    chip_pics: Vec<crate::boxpics::BoxPic>,
    chars: Vec<char>,
    rows: Vec<Range<usize>>,
    tail: Option<Tail>,
    counter: Option<Span<'static>>,
    readonly: bool,
}

fn plan(app: &App, width: u16) -> Plan {
    let here = app.channels.get(app.focus);
    let readonly = readonly(app, here) && app.line.text().is_empty();
    let chars: Vec<char> = app.line.text().chars().collect();
    let (lead, chip_pics) = lead(app, here);
    let tail = (!readonly).then(|| tail(app, here)).flatten();
    let counter = counter(app, here);
    // the draft never runs under the counter, and leaves a message after it its first words
    let mut reserve = counter.as_ref().map_or(0, |c| c.content.width() + 1);
    if let Some(t) = tail.as_ref().filter(|t| t.keep && !chars.is_empty()) {
        reserve += (t.text.width() + 3).min(TAIL_FIRST_WORDS + 3);
    }
    let room = usize::from(width).saturating_sub(reserve).max(1);
    let rows = wrap(&chars, cells(&lead), room);
    Plan {
        lead,
        chip_pics,
        chars,
        rows,
        tail,
        counter,
        readonly,
    }
}

/// does the box draw as the text box (not the picture box or the console's emoji row)?
pub(crate) fn text_box(app: &App, pics_empty: bool, mode: EmoteMode) -> bool {
    app.mode == InputMode::Insert && pics_empty && !matches!(mode, EmoteMode::Fb(_))
}

/// rows the box needs at `width`, at most `MAX_ROWS` and what the screen can spare.
pub(crate) fn height(app: &App, width: u16, screen_h: u16) -> u16 {
    let mode = emote_mode(app);
    if !text_box(app, true, mode) {
        return 1;
    }
    let rows = plan(app, width).rows.len().min(MAX_ROWS) as u16;
    rows.min((screen_h / 3).max(1))
}

/// the text box, `area.height` rows of it: the rows that hold the cursor.
pub(crate) fn draw(f: &mut Frame, area: Rect, app: &App) {
    let mode = emote_mode(app);
    let p = plan(app, area.width);
    let normal = app.line.mode() == edit::Mode::Normal;
    let bar = !normal && crate::cursorbar::active(mode);
    let n = p.chars.len();
    let at = app.line.cursor().min(n);
    let lead_w = cells(&p.lead);
    let (crow, ccol) = cell_of(&p.chars, &p.rows, lead_w, at);
    let h = usize::from(area.height).max(1);
    let first = (crow + 1)
        .saturating_sub(h)
        .min(p.rows.len().saturating_sub(h));
    let last = (first + h).min(p.rows.len());
    // past the platform's limit the words go red (site: composer char counter)
    let legs: Vec<Platform> = app
        .channels
        .get(app.focus)
        .map(|ch| crate::input::legs_here(app, ch, None))
        .unwrap_or_default()
        .iter()
        .map(|l| l.0)
        .collect();
    let over = heatsync_core::sendto::over_at(&app.line.text(), &legs).unwrap_or(n);
    // vi's normal mode (and the console) has a block ON a letter, or an emote's words
    let hot: Option<Range<usize>> = if bar || p.readonly {
        None
    } else if normal {
        crate::boxpics::emote_words(app, at).or((at < n).then_some(at..at + 1))
    } else {
        Some(at..at)
    };
    if first == 0 {
        chip_hits(app, app.channels.get(app.focus), area);
    }
    for r in first..last {
        let range = p.rows[r].clone();
        let mut spans: Vec<Span<'static>> = if r == 0 { p.lead.clone() } else { Vec::new() };
        if p.readonly {
            spans.push(Span::styled(tr("draw.readonly"), palette::WARN));
        } else {
            let (lo, hi) = (range.start, range.end);
            match &hot {
                Some(h) => {
                    let (a, b) = (h.start.clamp(lo, hi), h.end.clamp(lo, hi));
                    spans.extend(runs(&p.chars, lo..a, over, palette::TEXT));
                    if a < b {
                        spans.push(Span::styled(
                            p.chars[a..b].iter().collect::<String>(),
                            palette::SEL,
                        ));
                    }
                    spans.extend(runs(&p.chars, b..hi, over, palette::TEXT));
                    // the block at the draft's end is a cell of its own
                    if h.is_empty() && r + 1 == p.rows.len() && h.start >= lo {
                        spans.push(Span::styled(" ", palette::SEL));
                    }
                }
                None => spans.extend(runs(&p.chars, lo..hi, over, palette::TEXT)),
            }
        }
        if r + 1 == p.rows.len() && !p.readonly {
            if !app.line.pending().is_empty() {
                spans.push(Span::styled(
                    format!("  {}", app.line.pending()),
                    palette::HEAD,
                ));
            }
            if let Some(t) = &p.tail {
                // the words of an empty box start where the bar stands, a block's cell leaves one between
                let gap = if t.hint && bar {
                    0
                } else if t.hint {
                    1
                } else {
                    3
                };
                let room = usize::from(area.width).saturating_sub(cells(&spans) + gap);
                spans.push(Span::raw(" ".repeat(gap.min(usize::from(area.width)))));
                spans.push(Span::styled(crate::picker::clip(&t.text, room), t.style));
            }
        }
        if r + 1 == last {
            let mut right: Vec<Span<'static>> = Vec::new();
            // where the emote under the cursor comes from, a plate in its source's colour: the text wins when
            // there is no room for both
            if let Some(word) = crate::boxpics::source_label(app) {
                right.push(crate::boxpics::source_plate(&word));
                right.push(Span::raw(" "));
            }
            if let Some(c) = &p.counter {
                right.push(c.clone());
            }
            let need = cells(&right);
            let room = usize::from(area.width).saturating_sub(cells(&spans));
            if need > 0 && room > need {
                spans.push(Span::raw(" ".repeat(room - need)));
                spans.extend(right);
            }
        }
        let row = Rect::new(area.x, area.y + (r - first) as u16, area.width, 1);
        if r == 0 && !p.chip_pics.is_empty() {
            // the chips' logos stand over their held cells; the rest of the row is text as ever
            let (spans, places, _) = crate::boxpics::place(spans, &p.chip_pics, area.width);
            crate::draw::draw_planned(f, mode, row, row.y, Line::from(spans), &places, 1);
        } else {
            f.render_widget(Paragraph::new(Line::from(spans)), row);
        }
    }
    if bar && !p.readonly && (first..last).contains(&crow) {
        let x = (ccol as u16).min(area.width.saturating_sub(1));
        f.set_cursor_position((area.x + x, area.y + (crow - first) as u16));
    }
}
