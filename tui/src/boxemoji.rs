//! the emoji in the message box, on the bare console. the console's own font has no emoji, so the box's
//! row, which is text, would show each as the dim `::` (conemoji.rs) while its picture sat in the preview
//! strip above. here each emoji of the row takes its picture in the two cells its text takes, on the
//! box's own row: the cells are held blank while it builds, and an emoji with no picture keeps the
//! stand-in. the text underneath is never touched: sending and editing read the draft, not the row.

use crate::emote::emojikey;
use crate::emote::fb::{FbEmotes, Slot};
use crate::layout::Place;
use heatsync_core::emoji::{pieces, Piece};
use ratatui::style::Style;
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

/// `spans`, the box's row, with each emoji that has a picture (or is getting one) blanked and its place
/// recorded. `cursor` is the block cursor's style: a span in it stays text, the block over a character
/// is the cursor and an emoji under it is no picture. `width` is the row's: a picture past it is not placed.
pub(crate) fn lay(
    spans: Vec<Span<'static>>,
    fb: &FbEmotes,
    cursor: Style,
    width: u16,
) -> (Vec<Span<'static>>, Vec<Place>) {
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
                    let key = emojikey::key(e, false);
                    match fb.emoji(&key) {
                        Slot::Ready if at.saturating_add(emojikey::W) <= width => {
                            places.push(Place {
                                col: at,
                                w: emojikey::W,
                                key,
                            });
                            text.push_str("  ");
                        }
                        Slot::Loading => text.push_str("  "),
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
