//! a painted name, cut into the runs of one colour it is drawn in. a paint is a gradient across the name,
//! a terminal cell has one colour, so the cut is per character; it depends only on the paint, the name, and
//! how many colours the terminal takes, so it is worked out once and kept (the draw asks every frame).
//! nothing here reads the network or the clock, and nothing runs on a keystroke.
//!
//! hook for a name inside a line's words (`layout::tagged_parts`, which draws one colour per name today):
//! the `Tagger` would also hand back that chatter's paint, and the name's slices would be styled from
//! `runs(paint, name, truecolor())` (honouring `paint_drawn()`, `paintoff` and the 7tv switch) instead of one colour.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use heatsync_core::paint::Paint;
use ratatui::style::Color;
use unicode_width::UnicodeWidthChar;

/// one run: the name's text up to byte `end` (from the end of the run before), its colour, its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) end: usize,
    pub(crate) fg: Color,
    pub(crate) width: u16,
}

/// names kept before the memory is let go and refilled by the next frames: a screen shows tens of names,
/// so this is many screens, and a flood of one-line chatters cannot grow it.
const CAP: usize = 2048;

type Key = (u64, bool);

#[derive(Default)]
struct Held {
    by_paint: HashMap<Key, HashMap<Box<str>, Rc<[Run]>>>,
    count: usize,
    /// cuts worked out (a cache miss), for the tests and the cost report.
    made: usize,
}

thread_local! {
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

/// the runs of `text` painted with `p`: exact rgb on a 24-bit terminal, the nearest of 256 elsewhere.
/// the colours are the paint's own, as the desktop app draws them: a dark paint is not lifted.
pub(crate) fn runs(p: &Paint, text: &str, truecolor: bool) -> Rc<[Run]> {
    let key = (p.key, truecolor);
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if let Some(r) = h.by_paint.get(&key).and_then(|m| m.get(text)) {
            return r.clone();
        }
        if h.count >= CAP {
            h.by_paint.clear();
            h.count = 0;
        }
        let r = cut(p, text, truecolor);
        h.made += 1;
        h.count += 1;
        h.by_paint
            .entry(key)
            .or_default()
            .insert(text.into(), r.clone());
        r
    })
}

fn cut(p: &Paint, text: &str, truecolor: bool) -> Rc<[Run]> {
    let n = text.chars().count();
    let mut out: Vec<Run> = Vec::new();
    for ((at, c), rgb) in text.char_indices().zip(p.colors(n)) {
        let fg = tint(rgb, truecolor);
        let end = at + c.len_utf8();
        let w = UnicodeWidthChar::width(c).unwrap_or(0) as u16;
        match out.last_mut() {
            Some(last) if last.fg == fg => {
                last.end = end;
                last.width += w;
            }
            _ => out.push(Run { end, fg, width: w }),
        }
    }
    out.into()
}

fn tint([r, g, b]: [u8; 3], truecolor: bool) -> Color {
    if truecolor {
        Color::Rgb(r, g, b)
    } else {
        Color::Indexed(crate::layout::nearest_256(r, g, b))
    }
}

#[cfg(test)]
pub(crate) fn made() -> usize {
    HELD.with(|h| h.borrow().made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn red_to_blue() -> Paint {
        Paint::from_heatsync(&json!({"base": {"type": "linear", "angle": 90,
            "stops": [{"color": "#ff0000", "pos": 0}, {"color": "#0000ff", "pos": 100}]}}))
        .unwrap()
    }

    #[test]
    fn a_gradient_is_cut_per_character_and_covers_the_whole_name() {
        let r = runs(&red_to_blue(), "mellen", true);
        assert_eq!(r.last().unwrap().end, "mellen".len());
        assert_eq!(r.iter().map(|x| x.width).sum::<u16>(), 6);
        assert!(r.len() > 3);
        assert!(matches!(r[0].fg, Color::Rgb(red, _, _) if red > 200));
        assert!(matches!(r.last().unwrap().fg, Color::Rgb(_, _, blue) if blue > 200));
    }

    #[test]
    fn a_256_terminal_gets_indexes_never_a_24_bit_colour() {
        let r = runs(&red_to_blue(), "mellen", false);
        assert!(r.iter().all(|x| matches!(x.fg, Color::Indexed(_))));
    }

    #[test]
    fn a_solid_paint_is_one_run_and_wide_letters_keep_their_cells() {
        let solid = Paint::from_heatsync(&json!({"base": {"type": "solid",
            "stops": [{"color": "#336699", "pos": 0}]}}))
        .unwrap();
        let r = runs(&solid, "ab猫", true);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].end, r[0].width), (5, 4));
    }

    #[test]
    fn the_same_name_is_cut_once() {
        let p = red_to_blue();
        let before = made();
        let a = runs(&p, "cachedname", true);
        for _ in 0..50 {
            assert!(Rc::ptr_eq(&a, &runs(&p, "cachedname", true)));
        }
        assert_eq!(made() - before, 1);
        // another depth or another name is its own cut
        runs(&p, "cachedname", false);
        runs(&p, "cachedname2", true);
        assert_eq!(made() - before, 3);
    }

    #[test]
    fn an_empty_name_has_no_runs() {
        assert!(runs(&red_to_blue(), "", true).is_empty());
    }
}
