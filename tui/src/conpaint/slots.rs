//! what each of the console's sixteen colour slots shows, in the two states a console can be in, and
//! whether text in one slot reads on a backdrop in another.
//!
//! the kernel ships a VGA set (slots 1-6 are the dim `aa` colours, 9-15 their bright twins). a program may
//! set its own (`conpal`), and heatsync's is exact: every colour of its palette in a slot of its own. the
//! dim slots then hold the brand's row fills, which is why they are never text.

use crate::palette::{FILL_GREEN, FILL_NAVY, FILL_OLIVE, FILL_PURPLE, FILL_RED, FILL_TEAL};
use crate::palette::{READ, STRIPE};
use ratatui::style::Color;
use std::sync::OnceLock;

pub(crate) type Px = [u8; 3];

const fn px(c: Color) -> Px {
    match c {
        Color::Rgb(r, g, b) => [r, g, b],
        _ => [0, 0, 0],
    }
}

/// the console as the kernel ships it.
pub(crate) const VGA: [Px; 16] = [
    [0x00, 0x00, 0x00],
    [0xaa, 0x00, 0x00],
    [0x00, 0xaa, 0x00],
    [0xaa, 0x55, 0x00],
    [0x00, 0x00, 0xaa],
    [0xaa, 0x00, 0xaa],
    [0x00, 0xaa, 0xaa],
    [0xaa, 0xaa, 0xaa],
    [0x55, 0x55, 0x55],
    [0xff, 0x55, 0x55],
    [0x55, 0xff, 0x55],
    [0xff, 0xff, 0x55],
    [0x55, 0x55, 0xff],
    [0xff, 0x55, 0xff],
    [0x55, 0xff, 0xff],
    [0xff, 0xff, 0xff],
];

/// the console with heatsync's own colours in it: the six dim row fills in 1-6 (a fill is a dark
/// background, and the console has only the eight dark ones), the zebra stripe in 8 (black with blink),
/// the read gray in 7 and the brand's seven accents in 9-15. 16 slots, 16 colours: the lighter gray of
/// a reply line on a stripe (`#bcbcbc`) has no slot, so it is white there.
pub(crate) const EXACT: [Px; 16] = [
    [0x00, 0x00, 0x00],
    px(FILL_RED),
    px(FILL_GREEN),
    px(FILL_OLIVE),
    px(FILL_NAVY),
    px(FILL_PURPLE),
    px(FILL_TEAL),
    px(READ),
    px(STRIPE),
    [0xff, 0x00, 0x00],
    [0x00, 0xff, 0x00],
    [0xff, 0xff, 0x00],
    [0x88, 0x88, 0xff],
    [0xff, 0x00, 0xff],
    [0x00, 0xff, 0xff],
    [0xff, 0xff, 0xff],
];

/// how the console is reached, which decides how a colour is written and what its slots hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tier {
    /// through tmux: its client has 8 colours, so a bright colour is written as its dark twin + bold
    pub via_tmux: bool,
    /// the palette is heatsync's own (`conpal` set it), not the kernel's
    pub exact: bool,
}

impl Tier {
    /// the pixel slot `s` shows: heatsync's colour when it set the palette, the kernel's otherwise.
    pub(crate) fn px(self, s: usize) -> Px {
        if self.exact {
            EXACT[s]
        } else {
            VGA[s]
        }
    }

    /// the slot that holds the dim text gray (`palette::READ`).
    pub(crate) fn dim(self) -> usize {
        if self.exact {
            7
        } else {
            8
        }
    }

    /// the slot text takes when it has no colour of its own.
    pub(crate) fn plain(self) -> usize {
        if self.exact {
            15
        } else {
            7
        }
    }

    /// the contrast ratio (1 to 21) of two slots.
    pub(crate) fn contrast(self, a: usize, b: usize) -> f32 {
        let l = lum(self.exact);
        let (hi, lo) = if l[a] >= l[b] {
            (l[a], l[b])
        } else {
            (l[b], l[a])
        };
        (hi + 0.05) / (lo + 0.05)
    }

    /// text in slot `f` on a backdrop in slot `b` reads. the kernel draws a match as nothing; a
    /// dim colour on a dim colour is as good as one; on plain black a little less is enough.
    pub(crate) fn reads(self, f: usize, b: usize) -> bool {
        if f == b {
            return false;
        }
        let c = self.contrast(f, b);
        let dim = |s: usize| (1..=8).contains(&s);
        if b == 0 {
            c >= 2.5
        } else if dim(f) && dim(b) {
            c >= 3.0
        } else {
            c >= 2.2
        }
    }

    /// the slot to write for text that wants `f` on `b`: `f` if it reads, else its bright twin, the gray,
    /// white or black, whichever reads first (the most readable of them when none does).
    pub(crate) fn lift(self, f: usize, b: usize) -> usize {
        if self.reads(f, b) {
            return f;
        }
        let twin = (f < 8).then_some(f | 8);
        let all = [twin, Some(7), Some(15), Some(0)];
        if let Some(s) = all.iter().flatten().find(|s| self.reads(**s, b)) {
            return *s;
        }
        all.iter()
            .flatten()
            .copied()
            .filter(|s| *s != b)
            .max_by(|x, y| self.contrast(*x, b).total_cmp(&self.contrast(*y, b)))
            .unwrap_or(f)
    }
}

fn lum(exact: bool) -> &'static [f32; 16] {
    static VGA_L: OnceLock<[f32; 16]> = OnceLock::new();
    static EXACT_L: OnceLock<[f32; 16]> = OnceLock::new();
    let (cell, table) = if exact {
        (&EXACT_L, &EXACT)
    } else {
        (&VGA_L, &VGA)
    };
    cell.get_or_init(|| {
        let lin = |c: u8| {
            let v = f32::from(c) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        table.map(|[r, g, b]| 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b))
    })
}
