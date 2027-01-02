//! a row's platform mark as the platform's logo, where the terminal can draw pictures: twitch's glitch, kick's K,
//! youtube's icon (`emote/logo.rs`), one text row tall, the leftmost badge, each at its own width (youtube's wider, never
//! shrunk), no gap added. everywhere else the letters stay (heatsync has no mark).
//!
//! youtube's icon is drawn only on a line that knows its video (a click on it opens the video); with none the row keeps
//! the letter `[Y]` in its place, the other marks beside it unchanged.
//!
//! it follows the badge pictures: the same tier (pictures on and a graphics terminal), a slot held at its final
//! width while the picture is made so the line never moves (the platform's letter stands in it), and the same
//! frame budget. inside tmux's own sixel, where pictures are counted and the emotes come first, a mark is one
//! picture of the line's like its badge run: it is the logo on every line the budget gives pictures (`held`
//! false) and its letters on the lines it does not, so the logo draws wherever the line's badges do.

use heatsync_core::Platform;
use ratatui::text::Span;

use super::{EmoteMode, Look, Rows};
use crate::emote::logo;
use crate::emote::render::mark_key;
use crate::palette;

/// whether this row draws its marks as pictures: false = letters (no pictures here, the budget gave this line
/// none, the terminal's cells are too small, or no mark of the row has a picture)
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
    marks.iter().any(|(p, _)| logo::pictured(*p, link)) && !view.held && logo::fits(ch)
}

/// the one mark a row's first badge run takes into its picture (`badgepics::lay`): inside tmux's own sixel a picture
/// is counted, and a line's logo and badges side by side are ONE picture, so the logo costs the frame nothing more
/// where the line has badge pictures. only a single mark with no leg number (`[T2]` is text after the logo) joins,
/// and only on a line where nothing stands between the mark and the badges (no shared-chat label, no event row).
pub(super) fn folds(
    look: &Look,
    mode: &EmoteMode,
    m: &heatsync_core::Message,
    marks: &[(Platform, String)],
    link: Option<&str>,
) -> Option<Platform> {
    let [(p, n)] = marks else {
        return None;
    };
    // youtube's icon is a click target (`mouse::logo_hit`): it stays a picture of its own, whose cells are the click
    (n.is_empty()
        && *p != Platform::Youtube
        && logo::pictured(*p, link)
        && mode.joins_badges()
        && wanted(look, mode, marks, link)
        && m.extra.shared.is_empty()
        && m.note.is_none()
        && !m.extra.run.as_deref().is_some_and(|r| r.many()))
    .then_some(*p)
}

/// the cells a mark takes: the width its file's shape gives it, which its built picture has too.
pub(crate) fn width(mode: &EmoteMode, p: Platform) -> u16 {
    let EmoteMode::Term(store) = mode else {
        return 0;
    };
    let (cw, ch) = store.cell_px();
    logo::cells(p, cw, ch)
}

/// a mark's letter in the first cell of the `w` its picture will fill, the rest blank: the line never moves.
pub(crate) fn letter(b: &mut Rows, p: Platform, w: u16) {
    b.prefix(
        Span::styled(p.letter().to_string(), palette::platform(p)),
        1,
    );
    let rest = w.saturating_sub(1);
    b.prefix(Span::raw(" ".repeat(usize::from(rest))), rest);
}

/// lay the marks, each as wide in cells as its own shape says (youtube's the widest), a picture or its letter in
/// those cells until it lands. nothing is added after one: the next badge follows at the badges' own spacing.
/// returns the columns taken, for the hanging indent
pub(crate) fn lay(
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
        // a row that wears a fill has the logo on its own black square (opaque, so the fill's copy is the same picture)
        let key = if b.cut {
            mark_key(logo::url_on_black(*p))
        } else {
            crate::zebra::picture_key(mark_key(logo::url(*p)), b.under)
        };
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
