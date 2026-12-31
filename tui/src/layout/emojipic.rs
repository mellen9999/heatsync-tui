//! an emoji of a chat line on the terminals that draw pictures (kitty, sixel, iterm2): the same picture an
//! overlay emote lays on (`emote/emojilayer.rs`, the colour emoji font the machine already has, never a
//! download), drawn as tall as an emote and held in the same square footprint while it is built. it is the
//! emote path end to end: one cache key per emoji, built once on the loaders, blitted by the render thread,
//! so scrolling and typing cost what they cost for an emote. no font, or a picture the font lacks, keeps the
//! emoji as the text it always was.

use super::{cols, fit_exact, EmoteMode, Place, Rows};
use crate::emote::emojilayer;
use crate::emote::render::big_key;
use heatsync_core::emoji::{layer_url, pieces, Piece};
use ratatui::style::Style;
use ratatui::text::Span;

/// what one emoji of a word is on this tier.
enum Slot {
    /// a picture `w` cells wide under `key`: built (`ready`) or held blank-ish while it loads.
    Pic { key: String, w: u16, ready: bool },
    /// the text it is (no font, no picture in it, or the load failed).
    Text,
}

/// one piece of a word with emoji in it.
enum Item<'a> {
    Text(&'a str),
    Emoji(&'a str, Slot),
}

impl Rows {
    /// the cache key of `cluster` drawn on this row as a picture: its own layer url (the key of a stack of
    /// that one emoji), big on a big line, flattened onto the stripe or fill the row wears.
    fn emoji_key(&self, cluster: &str) -> String {
        let key = layer_url(cluster);
        let key = if self.big { big_key(&key) } else { key };
        crate::zebra::picture_key(key, self.under)
    }

    /// the slot of `cluster`, asking for its picture when nobody has.
    fn emoji_slot(&self, cluster: &str, mode: EmoteMode) -> Slot {
        if emojilayer::missing() {
            return Slot::Text;
        }
        let key = self.emoji_key(cluster);
        if mode.failed(&key) {
            return Slot::Text;
        }
        if let Some(w) = mode.cells(&key) {
            return Slot::Pic {
                key,
                w,
                ready: true,
            };
        }
        let square = if self.big {
            mode.big_square_cells()
        } else {
            mode.square_cells()
        };
        let Some(w) = square else {
            return Slot::Text;
        };
        mode.want(&key);
        Slot::Pic {
            key,
            w,
            ready: false,
        }
    }

    /// a word with emoji in it: its text as text, each emoji a picture. it wraps as one word, and one wider
    /// than a row breaks between its pieces.
    pub(super) fn emoji_word_pic(&mut self, word: &str, style: Style, mode: EmoteMode) {
        if self.full {
            return;
        }
        let items: Vec<Item> = pieces(word)
            .map(|p| match p {
                Piece::Text(t) => Item::Text(t),
                Piece::Emoji(e) => Item::Emoji(e, self.emoji_slot(e, mode)),
            })
            .collect();
        let ww = items.iter().fold(0u16, |n, i| {
            n.saturating_add(match i {
                Item::Text(t) => cols(t),
                Item::Emoji(_, Slot::Pic { w, .. }) => *w,
                Item::Emoji(e, Slot::Text) => cols(e),
            })
        });
        let lead = u16::from(!self.at_row_start());
        if self.col.saturating_add(lead).saturating_add(ww) > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return;
            }
        }
        if !self.at_row_start() {
            self.spans.push(Span::raw(" "));
            self.col += 1;
        }
        for item in items {
            if self.full {
                return;
            }
            match item {
                Item::Text(t) | Item::Emoji(t, Slot::Text) => self.text_piece(t, style),
                Item::Emoji(e, Slot::Pic { key, w, ready }) => self.pic(e, key, w, ready, style),
            }
        }
    }

    /// one emoji's picture slot, on this row or the next.
    fn pic(&mut self, e: &str, key: String, w: u16, ready: bool, style: Style) {
        if self.col.saturating_add(w) > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return;
            }
        }
        if self.col.saturating_add(w) > self.maxw {
            // no row holds it: a big line goes normal, a normal one keeps the glyph
            self.big_miss |= self.big;
            self.text_piece(e, style);
            return;
        }
        self.has_stack = true;
        if ready {
            self.places.push(Place {
                col: self.col,
                w,
                key,
            });
            self.spans.push(Span::raw(" ".repeat(usize::from(w))));
        } else {
            // loading: the glyph in the footprint the picture will have, so the picture swaps in place
            self.spans.push(Span::styled(fit_exact(e, w), style));
        }
        self.col += w;
    }
}
