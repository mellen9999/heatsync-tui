//! the emoji in the message box, on the bare console. the console's own font has no emoji, so the box's
//! row, which is text, would show each as the dim `::` (conemoji.rs) while its picture sat in the preview
//! strip above. here each emoji of the row takes its picture in the cells it takes in a chat row (the
//! emotes' height by default, [`emojikey::rows`]: `emoji_size=1x` takes it back to the text's one row),
//! its bottom row on the box's own row: the cells are held blank while it builds, and an emoji with no
//! picture keeps the stand-in. the text underneath is never touched: sending and editing read the draft,
//! not the row.

use crate::app::{App, InputMode};
use crate::emote::emojikey;
use crate::emote::fb::{FbEmotes, Slot};
use crate::layout::{EmoteMode, Place};
use heatsync_core::emoji::{pieces, Piece};
use ratatui::style::Style;
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

/// the rows an emoji of the box is drawn tall: a chat row's, so an emoji and an emote of one line are one height.
pub(crate) fn rows(app: &App) -> u16 {
    emojikey::rows(false, app.emoji_small)
}

/// does the box hold an emoji it draws taller than the text's one row (the console tier only: every other
/// terminal draws an emoji itself, as one glyph of its text)? then it is as tall as an emote's block
/// ([`crate::emote::render::EMOTE_H`]), the draft's own words on the bottom row. read off the draft, not off
/// what has loaded, so the box is that tall for the whole of it and nothing moves as a picture lands; an
/// emoji the font has no picture for stays text and the box its one row.
pub(crate) fn tall(app: &App, mode: EmoteMode) -> bool {
    let EmoteMode::Fb(fb) = mode else {
        return false;
    };
    let rows = rows(app);
    app.mode == InputMode::Insert
        && rows > 1
        && pieces(&app.line.text()).any(|p| match p {
            Piece::Emoji(e) => {
                e.width() == usize::from(emojikey::W)
                    && fb.emoji(&emojikey::key(e, rows)) != Slot::Missing
            }
            Piece::Text(_) => false,
        })
}

/// `spans`, the box's row, with each emoji that has a picture (or is getting one) blanked and its place
/// recorded, `rows` tall. `cursor` is the block cursor's style: a span in it stays text, the block over a
/// character is the cursor and an emoji under it is no picture. `width` is the row's: a picture past it is
/// not placed.
pub(crate) fn lay(
    spans: Vec<Span<'static>>,
    fb: &FbEmotes,
    cursor: Style,
    width: u16,
    rows: u16,
) -> (Vec<Span<'static>>, Vec<Place>) {
    let (ew, blank) = (
        emojikey::width(rows),
        " ".repeat(usize::from(emojikey::width(rows))),
    );
    let mut places = Vec::new();
    let mut col = 0u16;
    let mut out = Vec::with_capacity(spans.len());
    for sp in spans {
        if sp.style == cursor || !heatsync_core::emoji::any(&sp.content) {
            col = col.saturating_add(sp.content.width() as u16);
            out.push(sp);
            continue;
        }
        let mut text = String::with_capacity(sp.content.len());
        for p in pieces(&sp.content) {
            let at = col.saturating_add(text.width() as u16);
            match p {
                Piece::Text(t) => text.push_str(t),
                // a picture is two cells: an emoji the text draws in one or three keeps its text
                Piece::Emoji(e) if e.width() != usize::from(emojikey::W) => text.push_str(e),
                Piece::Emoji(e) => {
                    let key = emojikey::key(e, rows);
                    match fb.emoji(&key) {
                        Slot::Ready if at.saturating_add(ew) <= width => {
                            places.push(Place {
                                col: at,
                                w: ew,
                                key,
                            });
                            text.push_str(&blank);
                        }
                        Slot::Loading => text.push_str(&blank),
                        // no picture, or no room for it: the text, which the console draws as the stand-in
                        _ => text.push_str(e),
                    }
                }
            }
        }
        col = col.saturating_add(text.width() as u16);
        out.push(Span::styled(text, sp.style));
    }
    (out, places)
}
