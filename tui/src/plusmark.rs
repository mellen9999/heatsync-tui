//! the heatsync plus mark: one badge before the name of every active member, after their role badges, from their first day, with
//! art for how long they have been subbed (core `plustenure`: seventeen steps from the first day to ten
//! years, one picture each, served by heatsync.org). it replaces any heatsync badge they picked: one
//! heatsync mark per name.
//!
//! where the terminal draws pictures the mark is that still art, through the same loader and the same
//! slot as every other badge picture; until it is built (or where heatsync.org does not have it) and in a
//! text-only terminal it is an `H` in the step's colour, in the same cells, so a picture landing moves
//! nothing. what it knows of a member is the date the server sent, only while their plus is active.

use ratatui::text::Span;

use heatsync_core::plustenure::art_path;

use crate::emote::fb::FbEmotes;
use crate::emote::render::{badge_key, EmoteStore};
use crate::http::BASE;
use crate::layout::{EmoteMode, Look, Place, Rows};

/// the address of a step's art: heatsync.org's own, the 36px still (a cell's worth is smaller; the loader
/// scales down).
pub(crate) fn url(months: u32) -> String {
    format!("{BASE}{}", art_path(months, true))
}

/// the text mark: an `H` (heatsync's own letter) in the step's colour.
pub(crate) fn text(months: u32) -> Span<'static> {
    Span::styled("H", crate::palette::plus_mark(months))
}

/// a line is on screen: ask the image loader for this mark's picture. only a picture tier asks, and
/// letters (`badges=letters`) ask for nothing.
pub(crate) fn request(
    store: &mut Option<EmoteStore>,
    fb: &Option<FbEmotes>,
    on: bool,
    under: crate::zebra::Under,
    months: u32,
) {
    if !on {
        return;
    }
    let key = crate::zebra::picture_key(badge_key(&url(months)), under.for_loader(store, fb));
    crate::backends::request(store, fb, &key);
}

/// the mark in the row, right against the role badges before it like they stand against each other (one gap
/// for the whole run, before the name): an `H`, or on a picture tier a slot of one fixed width holding the art
/// once it is ready (the `H` until then).
pub(crate) fn lay(b: &mut Rows, months: u32, look: &Look, mode: EmoteMode) {
    let Some(w) = look.badges.and(mode.badge_cells()) else {
        return b.prefix(text(months), 1);
    };
    let held = look.badges.is_some_and(|v| v.held);
    let key = crate::zebra::picture_key(badge_key(&url(months)), b.under);
    if !held && mode.cells(&key) == Some(w) {
        b.places.push(Place { col: b.col, w, key });
        b.prefix(Span::raw(" ".repeat(usize::from(w))), w);
    } else {
        b.prefix(text(months), 1);
        // a line the budget has no picture for holds no slot: the `H` alone
        if w > 1 && !held {
            b.prefix(Span::raw(" ".repeat(usize::from(w) - 1)), w - 1);
        }
    }
}

#[cfg(test)]
mod tests;
