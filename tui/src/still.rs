//! a youtube link's still under its line: the video's 320x180 picture with a play mark, where the terminal
//! can draw pictures (kitty, sixel, iterm, the console's framebuffer); a text-only terminal keeps the link.
//!
//! the link's first youtube address names the video (core `ytstill`: watch, youtu.be, shorts, live, an id of
//! exactly 11 characters, nothing else). the picture is fetched through heatsync.org's picture route, as the
//! desktop app and the extension do, so youtube never sees you: it is an ordinary picture of the store (one
//! key, one loader job, built off the main thread), and drawing only ever reads what is built.
//!
//! the rows are decided here, before the picture loads: a block of cells made from the cell's pixel size and
//! the room the pane has, 16:9, about 320x180 pixels, never over [`MAX_ROWS`] rows. while the picture loads
//! the rows are held empty; a picture that failed, a text terminal, or a pane too narrow holds none. whether
//! the frame has a picture to spare for it is the budget's say (picbudget.rs, draw.rs `pictured`).

use crate::emote::stillkey::still_key;
use crate::layout::{EmoteMode, Place, RowPlan};
use ratatui::text::Line;

/// the rows a still never passes: a small pane is not swamped.
pub(crate) const MAX_ROWS: u16 = 8;
/// under this the picture is a smudge: the line shows just its link.
const MIN_ROWS: u16 = 3;
/// the picture's own size, in pixels: what the cells are made up to, never past.
const PX_W: u32 = 320;
const PX_H: u32 = 180;

/// the video the first link of `text` names, when it is a youtube one.
pub(crate) fn video_of(text: &str) -> Option<String> {
    if !may_link_youtube(text) {
        return None;
    }
    let first = heatsync_core::links::find(text).into_iter().next()?;
    heatsync_core::ytstill::video_id(&first.url).map(str::to_string)
}

/// can this text name a youtube video at all? (the cheap look before any link is parsed: nearly every
/// line says no without an allocation)
pub(crate) fn may_link_youtube(text: &str) -> bool {
    text.as_bytes()
        .windows(5)
        .any(|w| w.eq_ignore_ascii_case(b"youtu"))
}

/// where the picture is fetched from: the video's still, through heatsync.org's picture route.
pub(crate) fn fetch_url(id: &str) -> Option<String> {
    let still = heatsync_core::ytstill::still_url(id)?;
    // the id is 11 of [A-Za-z0-9_-], so the address needs no more escaping than its `:` and `/`
    let escaped = still.replace(':', "%3A").replace('/', "%2F");
    Some(format!("{}/api/img?url={escaped}", crate::http::BASE))
}

/// the block, in cells, a still takes: 16:9 in pixels, as near 320x180 as the cell size and the `room` columns
/// allow, at most [`MAX_ROWS`] rows. `None` when not even [`MIN_ROWS`] rows of it fit across `room`.
pub(crate) fn block((cw, ch): (u16, u16), room: u16) -> Option<(u16, u16)> {
    let (cw, ch) = (u32::from(cw.max(1)), u32::from(ch.max(1)));
    (MIN_ROWS..=MAX_ROWS).rev().find_map(|rows| {
        let h = u32::from(rows) * ch;
        // the width of a 16:9 picture that tall, rounded to a whole cell
        let cols = (2 * h * 16 + 9 * cw) / (18 * cw);
        let fits = h <= PX_H && cols * cw <= PX_W && cols >= 1 && cols <= u32::from(room);
        fits.then_some((cols as u16, rows))
    })
}

/// the still row of a line whose text links a youtube video: `indent` columns in, under everything else the
/// line has. `None` where it takes no rows (no picture tier, no video, a pane too narrow, a picture that
/// failed). a still not built yet holds its rows empty and is asked for; a built one is drawn.
pub(crate) fn row(text: &str, mode: EmoteMode, maxw: u16, indent: u16) -> Option<RowPlan> {
    let cell = mode.cell_px()?;
    let (cols, rows) = block(cell, maxw.saturating_sub(indent))?;
    let url = fetch_url(&video_of(text)?)?;
    let key = still_key(&url, cols, rows);
    if mode.failed(&key) {
        return None;
    }
    let ready = mode.cells(&key) == Some(cols);
    if !ready {
        mode.want_still(&key);
    }
    Some(RowPlan {
        line: Line::default(),
        places: if ready {
            vec![Place {
                col: indent,
                w: cols,
                key,
            }]
        } else {
            Vec::new()
        },
        h: rows,
    })
}

#[cfg(test)]
mod tests;
