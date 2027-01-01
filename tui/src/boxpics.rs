//! the message box as the message will be: an emote typed in it is its picture where its word stands,
//! the way a chat row draws it (the site's composer does the same). an overlay emote typed after it lies
//! on the picture before it, an emote or an emoji: core's `stack_ranges` names each stack and the words it
//! stands on, the one reader chat rows use. while the draft holds a picture the box is `EMOTE_H` rows
//! tall, its text on the bottom row and the picture across the block; with none it is one row, as ever.
//!
//! the draft is never changed, only how the row shows it. a picture takes the cells of its words'
//! footprint; a word being typed in (the caret inside it) is shown as typed, and a picture not built yet
//! shows its words, so nothing is ever hidden that is not drawn.
//!
//! a drawn picture is also ONE POSITION of the vi box: `units` hands the editor the very ranges drawn, so
//! a motion, a delete and the highlight cannot disagree about where an emote is. in normal mode the cursor
//! sits on the picture and it is framed by two bars (`frame`); an emote that is only words is lit as words.

use crate::app::{App, InputMode};
use crate::layout::{EmoteMode, Place};
use crate::picbudget::Budget;
use heatsync_core::edit;
use heatsync_core::emote::{stack_ranges, EmoteSet};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Span;

/// one cell a picture stands on in the row's text while the row is cut to the screen: private-use, one column.
const HELD: char = '\u{e000}';
/// the same cell of the picture the normal-mode cursor is on: `place` tells the footer which one to frame.
const HELD_LIT: char = '\u{e001}';

/// a stack of the draft that is drawn: the draft's chars `lo..hi` give way to `w` cells of `key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxPic {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) key: String,
    pub(crate) w: u16,
}

/// the emotes the draft names that the room does not hold (picked from heatsync's search): what is sent with it,
/// so what the box draws and what the line asks the loader for.
pub(crate) fn refs(app: &App, text: &str) -> EmoteSet {
    EmoteSet::from_list(app.picks.sent(text))
}

/// the pictures the box shows now: every stack of the draft that is built, but the one the cursor is in.
/// inside tmux they are counted, all or none (the chat keeps what they leave).
pub(crate) fn pictures(app: &App, mode: EmoteMode, budget: &mut Budget) -> Vec<BoxPic> {
    if app.mode != InputMode::Insert || app.channels.is_empty() || mode.square_cells().is_none() {
        return Vec::new();
    }
    let text = app.line.text();
    if text.is_empty() {
        return Vec::new();
    }
    let at = app.line.cursor();
    // typing inside a word: it is what is being edited, so it shows as typed. in normal mode a picture is
    // a position of its own and stays drawn (the cursor on it is framed).
    let typing = app.line.mode() == edit::Mode::Insert;
    let chars = |bytes: usize| text[..bytes].chars().count();
    let set: &EmoteSet = &app.emotes[app.focus];
    // a lifted box (the picture above its text row) holds its word's own cells in the text row: the row
    // reads as the draft, whole, and the picture above stands over them (`words_under`)
    let lifted = matches!(mode, EmoteMode::Term(s) if s.lifts_box());
    let pics: Vec<BoxPic> = stack_ranges(&text, set, &refs(app, &text))
        .into_iter()
        .filter_map(|(r, stack)| {
            let key = stack.key();
            let w = mode.cells(&key)?;
            let (lo, hi) = (chars(r.start), chars(r.end));
            let inside = typing && lo < at && at < hi;
            let words = u16::try_from(hi - lo).unwrap_or(u16::MAX);
            let w = if lifted { w.max(words) } else { w };
            (!inside).then_some(BoxPic { lo, hi, key, w })
        })
        .collect();
    if pics.is_empty() || !budget.claim(pics.len()) {
        return Vec::new();
    }
    pics
}

/// the pictures as the vi box's positions: the draft's char ranges the box draws now, handed to the editor
/// before each key (they are the ones `pictures` returns, so what a key moves over is what is on screen).
pub(crate) fn units(app: &App) -> Vec<std::ops::Range<usize>> {
    let mode = crate::draw::emote_mode(app);
    let mut budget = crate::draw::frame_budget(app, mode);
    pictures(app, mode, &mut budget)
        .iter()
        .map(|p| p.lo..p.hi)
        .collect()
}

/// read the pictures again into the box's editor: run before every key, so a move or an edit sees the
/// emotes as they are drawn this instant (a picture that finished loading, a word that stopped being one).
pub(crate) fn sync(app: &mut App) {
    let units = units(app);
    app.line.set_units(units);
}

/// the chars of the emote (its words and its overlays) the normal-mode cursor is on, drawn as a picture or
/// not: the words to light when there is no picture to frame.
pub(crate) fn emote_words(app: &App, at: usize) -> Option<std::ops::Range<usize>> {
    if app.channels.is_empty() {
        return None;
    }
    let text = app.line.text();
    let set: &EmoteSet = &app.emotes[app.focus];
    let chars = |bytes: usize| text[..bytes].chars().count();
    stack_ranges(&text, set, &refs(app, &text))
        .into_iter()
        .map(|(r, _)| chars(r.start)..chars(r.end))
        .find(|r| r.contains(&at))
}

/// `w` held cells in `style`: a picture that stands in the line without being one of the draft's (a send chip's
/// logo). placed by [`place`] with the draft's own, the chips' first
pub(crate) fn held(w: u16, style: ratatui::style::Style) -> Span<'static> {
    Span::styled(HELD.to_string().repeat(usize::from(w)), style)
}

/// the cells of the picture the cursor is on, held like any picture's but told apart for `place`.
pub(crate) fn lit_cells(p: &BoxPic) -> Span<'static> {
    Span::raw(HELD_LIT.to_string().repeat(usize::from(p.w)))
}

/// a lifted box (`draw::lifts`) has its pictures in the rows above the text row, so the cells under each picture
/// show its words, dim and cut to the picture's width: the row still reads as the draft, and an emote-only draft
/// does not leave the bar empty.
pub(crate) fn words_under(
    buf: &mut Buffer,
    row: Rect,
    places: &[Place],
    pics: &[BoxPic],
    text: &str,
) {
    let chars: Vec<char> = text.chars().collect();
    let mut left: Vec<&BoxPic> = pics.iter().collect();
    for p in places {
        let Some(i) = left.iter().position(|b| b.key == p.key && b.w == p.w) else {
            continue;
        };
        let b = left.remove(i);
        let words: String = chars[b.lo.min(chars.len())..b.hi.min(chars.len())]
            .iter()
            .collect();
        buf.set_stringn(
            row.x + p.col,
            row.y,
            &words,
            usize::from(p.w),
            crate::palette::DIM_TAG,
        );
    }
}

/// the frame of the picture the cursor is on: its block's left and right neighbours, on every row of the
/// box, in reverse video (the cursor block's own look). cells beside it, not under it, so a picture that
/// covers its whole block (sixel, kitty, the console's pixels) is still framed on every tier.
pub(crate) fn frame(buf: &mut Buffer, area: Rect, (col, w): (u16, u16)) {
    let x = area.x + col;
    for side in [x.checked_sub(1).filter(|_| col > 0), Some(x + w)] {
        let Some(x) = side.filter(|x| *x < area.right()) else {
            continue;
        };
        buf.set_style(
            Rect {
                x,
                y: area.y,
                width: 1,
                height: area.height,
            },
            crate::palette::SEL,
        );
    }
}

/// the draft's chars `range` as spans: `text` is how a run of them is drawn, `pic` the stand-in for a picture's cells.
pub(crate) fn split<'a>(
    range: std::ops::Range<usize>,
    pics: &'a [BoxPic],
    mut text: impl FnMut(std::ops::Range<usize>) -> Vec<Span<'static>> + 'a,
) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut from = range.start;
    for p in pics
        .iter()
        .filter(|p| p.lo >= range.start && p.hi <= range.end)
    {
        out.extend(text(from..p.lo));
        out.push(Span::raw(HELD.to_string().repeat(usize::from(p.w))));
        from = p.hi;
    }
    out.extend(text(from..range.end));
    out
}

/// the row's spans, cut to the screen, with each picture's held cells made blank and placed. a picture the
/// cut took a part of is blank and not placed (its cells are all there is of it), and so is one the width ends.
///
/// the third answer is the placed picture the cursor is on, if it was placed (it is also in the list), as
/// (column, width).
pub(crate) fn place(
    spans: Vec<Span<'static>>,
    pics: &[BoxPic],
    width: u16,
) -> (Vec<Span<'static>>, Vec<Place>, Option<(u16, u16)>) {
    let held = |c: char| c == HELD || c == HELD_LIT;
    // the runs of held cells, in order: the cut takes from the front, so they are the last pictures
    let mut runs: Vec<(u16, u16, bool)> = Vec::new(); // (col, len, lit)
    let mut col = 0u16;
    for sp in &spans {
        let mut run = false;
        for c in sp.content.chars() {
            if held(c) {
                match (run, runs.last_mut()) {
                    (true, Some(r)) => r.1 += 1,
                    _ => runs.push((col, 1, c == HELD_LIT)),
                }
            }
            run = held(c);
            col += 1;
        }
    }
    let first = pics.len().saturating_sub(runs.len());
    let mut lit = None;
    let places: Vec<Place> = runs
        .iter()
        .zip(&pics[first..])
        .filter(|((c, n, _), p)| *n == p.w && c + p.w <= width)
        .map(|((c, _, on), p)| {
            let at = Place {
                col: *c,
                w: p.w,
                key: p.key.clone(),
            };
            if *on {
                lit = Some((at.col, at.w));
            }
            at
        })
        .collect();
    let spans = spans
        .into_iter()
        .map(|sp| {
            if sp.content.contains([HELD, HELD_LIT]) {
                let blank = sp.content.replace([HELD, HELD_LIT], " ");
                Span::styled(blank, sp.style)
            } else {
                sp
            }
        })
        .collect();
    (spans, places, lit)
}

/// the word the cursor is on (the one it is in or just after, as the box edits it): None between words.
fn cursor_word(app: &App) -> Option<String> {
    let chars: Vec<char> = app.line.text().chars().collect();
    // a tab walk in progress: its word is the one the walk put in the line (a space follows it)
    if let Some(c) = &app.completion {
        let (start, len) = c.span();
        if let Some(w) = chars.get(start..start + len).filter(|w| !w.is_empty()) {
            return Some(w.iter().collect());
        }
    }
    let at = app.line.cursor().min(chars.len());
    // normal mode: the block is on a char; insert: the char before the caret
    let on = if app.line.mode() == edit::Mode::Normal
        || at >= chars.len()
        || chars[at].is_whitespace()
    {
        if app.line.mode() == edit::Mode::Normal {
            at
        } else {
            at.checked_sub(1)?
        }
    } else {
        at
    };
    let c = *chars.get(on)?;
    if c.is_whitespace() {
        return None;
    }
    let lo = chars[..on]
        .iter()
        .rposition(|c| c.is_whitespace())
        .map_or(0, |i| i + 1);
    let hi = chars[on..]
        .iter()
        .position(|c| c.is_whitespace())
        .map_or(chars.len(), |i| on + i);
    Some(chars[lo..hi].iter().collect())
}

/// an emote's source as a plate: its words in one cell of room each side, a solid fill in the source's colour
/// with black text (`palette::source`). the one look of the label, in the box and in the emote menu.
pub(crate) fn source_plate(word: &str) -> ratatui::text::Span<'static> {
    ratatui::text::Span::styled(format!(" {word} "), crate::palette::source(word))
}

/// where the emote under the cursor comes from, in the words of core's table (`emote::source`): `None` when
/// the word under the cursor is no emote (or an emoji: `emoji`).
pub(crate) fn source_label(app: &App) -> Option<String> {
    if app.mode != InputMode::Insert || app.channels.is_empty() {
        return None;
    }
    let word = cursor_word(app)?;
    let set = app.line_set();
    let named = |w: &str| {
        set.get(w)
            .cloned()
            .or_else(|| app.picks.sent(w).into_iter().next())
    };
    // `name0` is the overlay of `name` unless an emote is really named so
    let emote = named(&word).or_else(|| word.strip_suffix('0').and_then(named));
    if let Some(e) = emote {
        return Some(set.source_of(&e, &app.inventory)).filter(|w| !w.is_empty());
    }
    let bare = word.strip_suffix('0').unwrap_or(&word);
    let one_emoji = |w: &str| {
        matches!(
            heatsync_core::emoji::pieces(w).collect::<Vec<_>>()[..],
            [heatsync_core::emoji::Piece::Emoji(_)]
        )
    };
    (one_emoji(&word) || one_emoji(bare)).then(|| heatsync_core::emote::source::EMOJI.to_string())
}
