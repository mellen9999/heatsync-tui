//! a row's platform mark as the platform's logo, where the terminal can draw pictures: twitch's glitch, kick's K,
//! youtube's icon (`emote/logo.rs`), one text row tall, the leftmost badge, each at its own width (youtube's wider, never
//! shrunk), no gap added. everywhere else, and for the `[H]` mark, the letters stay.
//!
//! youtube's icon is drawn only on a line that knows its video (a click on it opens the video); with none the row keeps
//! the letter `[Y]` in its place, the other marks beside it unchanged.
//!
//! it follows the badge pictures: the same tier (pictures on and a graphics terminal), a slot held at its final
//! width while the picture is made so the line never moves (the platform's letter stands in it), and the same
//! frame budget. inside tmux's own sixel, where pictures are counted and the emotes come first, a mark is its
//! letters: it never spends a picture an emote could have had.

use heatsync_core::Platform;
use ratatui::text::Span;

use super::{EmoteMode, Look, Rows};
use crate::emote::logo;
use crate::emote::render::mark_key;
use crate::palette;

/// the marks to draw as pictures for this row, with each one's leg number: `None` = letters (no pictures here,
/// the budget gave this line none, tmux counts its pictures, the terminal's cells are too small for youtube's
/// rules, or the row's mark is `[H]`'s)
pub(super) fn wanted(
    look: &Look,
    mode: &EmoteMode,
    marks: &[(Platform, String)],
    link: Option<&str>,
) -> bool {
    let Some(view) = look.badges else {
        return false;
    };
    let EmoteMode::Term(store) = mode else {
        return false;
    };
    let (_, ch) = store.cell_px();
    marks.iter().any(|(p, _)| logo::pictured(*p, link))
        && !view.held
        && store.picture_cap().is_none()
        && logo::fits(ch)
}

/// lay the marks, each as wide in cells as its own shape says (youtube's the widest), a picture or its letter in
/// those cells until it lands. nothing is added after one: the next badge follows at the badges' own spacing.
/// returns the columns taken, for the hanging indent
pub(super) fn lay(
    b: &mut Rows,
    mode: &EmoteMode,
    marks: &[(Platform, String)],
    link: Option<&str>,
) -> u16 {
    let EmoteMode::Term(store) = mode else {
        return 0;
    };
    let (cw, ch) = store.cell_px();
    let mut took = 0;
    let last = marks.len().saturating_sub(1);
    for (i, (p, n)) in marks.iter().enumerate() {
        // youtube's icon must link to youtube content: with no video to open, its mark stays the letter
        if !logo::pictured(*p, link) {
            let text = format!("[{}{n}]{}", p.letter(), if i == last { " " } else { "" });
            let w = text.len() as u16;
            b.prefix(Span::styled(text, palette::platform(*p)), w);
            took += w;
            continue;
        }
        let key = crate::zebra::picture_key(mark_key(logo::url(*p)), b.under);
        let w = mode.cells(&key).unwrap_or_else(|| logo::cells(*p, cw, ch));
        if mode.cells(&key).is_some() {
            b.places.push(super::Place { col: b.col, w, key });
            b.prefix(Span::raw(" ".repeat(usize::from(w))), w);
        } else {
            mode.want(&key);
            // until it lands: the letter in the first cell, the rest blank, so the line never moves
            b.prefix(
                Span::styled(p.letter().to_string(), palette::platform(*p)),
                1,
            );
            let rest = w.saturating_sub(1);
            b.prefix(Span::raw(" ".repeat(usize::from(rest))), rest);
        }
        took += w;
        if !n.is_empty() {
            let w = n.chars().count() as u16;
            b.prefix(Span::styled(n.clone(), palette::platform(*p)), w);
            took += w;
        }
    }
    took
}
