//! a painted name, cut into the runs of one colour it is drawn in. a paint is a gradient across the name,
//! a terminal cell has one colour, so the cut is per character; it depends only on the paint, the name, and
//! how many colours the terminal takes, so it is worked out once and kept (the draw asks every frame).
//! a picture paint that moves is cut over the colour the name wears under it, so the colour is part of its key.
//! a paint that moves is cut again for each step of `paintclock` (8 a second), only while it is on screen;
//! one that does not (a plate behind the name is still) is cut once. nothing here reads the network or the
//! clock itself (the frame's instant is `paintclock`'s), and nothing runs on a keystroke.
//!
//! a name inside a line's words (`layout::tagged_parts`) is cut by the same `runs`, through `Look::tag_paint`:
//! that chatter's paint when it is shown here (`paintoff::shown_paint`: not hidden, not 7tv's with 7tv off).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use heatsync_core::paint::Paint;
use ratatui::style::{Color, Style};
use unicode_width::UnicodeWidthChar;

use crate::paintclock;

/// one run: the name's text up to byte `end` (from the end of the run before), its colour, the cell behind
/// it when the paint's scene gives one (a plate, a lit weather cell), its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) end: usize,
    pub(crate) fg: Color,
    pub(crate) bg: Option<Color>,
    pub(crate) width: u16,
}

impl Run {
    /// `style` with this run's colours: the letter's, and the cell behind it unless the style has its own.
    pub(crate) fn dress(&self, style: Style) -> Style {
        match (self.bg, style.bg) {
            (Some(bg), None) => style.fg(self.fg).bg(bg),
            _ => style.fg(self.fg),
        }
    }
}

/// names kept before the memory is let go and refilled by the next frames: a screen shows tens of names,
/// so this is many screens, and a flood of one-line chatters cannot grow it.
const CAP: usize = 2048;

/// the paint, a 24-bit terminal, and the colour under a moving picture paint (black for every other paint).
type Key = (u64, bool, [u8; 3]);

#[derive(Default)]
struct Held {
    /// cuts of a paint that holds still (or is held still): made once.
    by_paint: HashMap<Key, HashMap<Box<str>, Rc<[Run]>>>,
    /// cuts of a paint that moves, for the step `moving_at` only: the next step starts it empty.
    moving: HashMap<Key, HashMap<Box<str>, Rc<[Run]>>>,
    moving_at: u64,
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
    runs_over(p, text, truecolor, Color::Reset)
}

/// [`runs`] for a name whose own colour is `under`: a picture paint that is clear in places (a shine sweeping
/// over the name) shows it there. any other paint is cut the same whatever it is.
pub(crate) fn runs_over(p: &Paint, text: &str, truecolor: bool, under: Color) -> Rc<[Run]> {
    let under = if p.film.is_some() {
        rgb_of(under)
    } else {
        [0, 0, 0]
    };
    let key = (p.key, truecolor, under);
    // the instant it is drawn at: 0 (the rest frame) for a paint that holds still, or when paints are
    // held still; a moving paint on screen says so, and the loop asks for the next step
    let at = if p.animated() { paintclock::at() } else { 0 };
    let moving = at != 0;
    if moving {
        paintclock::touch();
    }
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if moving && h.moving_at != at {
            h.moving.clear();
            h.moving_at = at;
        }
        let held = if moving { &h.moving } else { &h.by_paint };
        if let Some(r) = held.get(&key).and_then(|m| m.get(text)) {
            return r.clone();
        }
        if h.count >= CAP {
            h.by_paint.clear();
            h.moving.clear();
            h.count = 0;
        }
        let r = cut(p, text, truecolor, at, under);
        h.made += 1;
        h.count += 1;
        let into = if moving {
            &mut h.moving
        } else {
            &mut h.by_paint
        };
        into.entry(key).or_default().insert(text.into(), r.clone());
        r
    })
}

fn cut(p: &Paint, text: &str, truecolor: bool, at: u64, under: [u8; 3]) -> Rc<[Run]> {
    let n = text.chars().count();
    let mut out: Vec<Run> = Vec::new();
    for ((i, c), cell) in text.char_indices().zip(p.cells_over(n, at, under)) {
        let fg = tint(cell.fg, truecolor);
        let bg = cell.bg.map(|b| tint(b, truecolor));
        let end = i + c.len_utf8();
        let w = UnicodeWidthChar::width(c).unwrap_or(0) as u16;
        match out.last_mut() {
            Some(last) if last.fg == fg && last.bg == bg => {
                last.end = end;
                last.width += w;
            }
            _ => out.push(Run {
                end,
                fg,
                bg,
                width: w,
            }),
        }
    }
    out.into()
}

/// a name's colour as rgb: exact for a 24-bit one, xterm's own table for an index, white for what names none
/// (the terminal's default text).
fn rgb_of(c: Color) -> [u8; 3] {
    match c {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(i @ 16..=231) => {
            let lvl = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            let n = i - 16;
            [lvl(n / 36), lvl(n / 6 % 6), lvl(n % 6)]
        }
        Color::Indexed(i @ 232..=255) => {
            let v = 8 + (i - 232) * 10;
            [v, v, v]
        }
        _ => [255, 255, 255],
    }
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
