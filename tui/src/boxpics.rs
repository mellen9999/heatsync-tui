//! the message box as the message will be: an emote typed in it is its picture where its word stands,
//! the way a chat row draws it (the site's composer does the same). an overlay emote typed after it lies
//! on the picture before it, an emote or an emoji: core's `stack_ranges` names each stack and the words it
//! stands on, the one reader chat rows use. while the draft holds a picture the box is `EMOTE_H` rows
//! tall, its text on the bottom row and the picture across the block; with none it is one row, as ever.
//!
//! the draft is never changed, only how the row shows it. a picture takes the cells of its words'
//! footprint; the word under the cursor is shown as typed (an edit has to see what it edits), and a
//! picture not built yet shows its words, so nothing is ever hidden that is not drawn.

use crate::app::{App, InputMode};
use crate::layout::{EmoteMode, Place};
use crate::picbudget::Budget;
use heatsync_core::edit;
use heatsync_core::emote::{stack_ranges, EmoteSet};
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

/// one cell a picture stands on in the row's text while the row is cut to the screen: private-use, one column.
const HELD: char = '\u{e000}';

/// a stack of the draft that is drawn: the draft's chars `lo..hi` give way to `w` cells of `key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxPic {
    pub(crate) lo: usize,
    pub(crate) hi: usize,
    pub(crate) key: String,
    pub(crate) w: u16,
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
    let normal = app.line.mode() == edit::Mode::Normal;
    let chars = |bytes: usize| text[..bytes].chars().count();
    let set: &EmoteSet = &app.emotes[app.focus];
    let pics: Vec<BoxPic> = stack_ranges(&text, set, EmoteSet::none())
        .into_iter()
        .filter_map(|(r, stack)| {
            let key = stack.key();
            let w = mode.cells(&key)?;
            let (lo, hi) = (chars(r.start), chars(r.end));
            // the cursor in the words (the block on one, or between two): they show as typed
            let inside = if normal {
                (lo..hi).contains(&at)
            } else {
                lo < at && at < hi
            };
            (!inside).then_some(BoxPic { lo, hi, key, w })
        })
        .collect();
    if pics.is_empty() || !budget.claim(pics.len()) {
        return Vec::new();
    }
    pics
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
pub(crate) fn place(
    spans: Vec<Span<'static>>,
    pics: &[BoxPic],
    width: u16,
) -> (Vec<Span<'static>>, Vec<Place>) {
    let held = |c: char| c == HELD;
    // the runs of held cells, in order: the cut takes from the front, so they are the last pictures
    let mut runs: Vec<(u16, u16)> = Vec::new(); // (col, len)
    let mut col = 0u16;
    for sp in &spans {
        let mut run = false;
        for c in sp.content.chars() {
            if held(c) {
                match (run, runs.last_mut()) {
                    (true, Some(r)) => r.1 += 1,
                    _ => runs.push((col, 1)),
                }
            }
            run = held(c);
            col += 1;
        }
    }
    let first = pics.len().saturating_sub(runs.len());
    let places: Vec<Place> = runs
        .iter()
        .zip(&pics[first..])
        .filter(|((c, n), p)| *n == p.w && c + p.w <= width)
        .map(|((c, _), p)| Place {
            col: *c,
            w: p.w,
            key: p.key.clone(),
        })
        .collect();
    let spans = spans
        .into_iter()
        .map(|sp| {
            if sp.content.contains(HELD) {
                let blank = sp.content.replace(HELD, " ");
                Span::styled(blank, sp.style)
            } else {
                sp
            }
        })
        .collect();
    (spans, places)
}

/// cells of the row's spans (what `place` counts)
#[allow(dead_code)]
pub(crate) fn width(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}
