//! the linux console's colours, settled by us. fbcon has 8 backgrounds and 16
//! foregrounds, and a truecolor value is folded by the kernel itself — which also
//! RESETS the bold we asked for (`max(r,g,b) > 0xaa` is bright, else normal) and
//! drops a dim background to black (`r & 0x80`). so a dim purple name on the purple
//! fill landed on the fill's own colour (invisible) and the dim red fill was black.
//! one law, on the finished frame, console tier only: every colour becomes a named
//! console colour chosen here (bright is a colour, not an attribute the kernel may
//! drop), a fill keeps its hue, and text is never the colour of what it sits on.
//!
//! the sixteen slots, as the app uses them (`slots::EXACT` is what `conpal` sets):
//! 0 black · 1-6 the dim fills (red, green, olive, navy, purple, teal; never text) · 7 the dim gray
//! text (the plain console's light gray) · 8 the zebra stripe, the one dark grey (black + blink; the plain
//! console's dim text) · 9-15 the accents: red, green, yellow, blue, magenta, cyan, white. a role badge's
//! backdrop is its bright slot, drawn with blink (the console's bright background). with the console's
//! own palette the same slots hold the kernel's VGA colours and the same law applies, folded to the
//! nearest of those.

use crate::palette::{READ, READ_STRIPE};
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

mod slots;
#[cfg(test)]
pub(crate) use slots::VGA;
pub(crate) use slots::{Tier, EXACT};

/// the console's sixteen in its own order (8-15 = the bright twins): the ratatui
/// name that crossterm writes as exactly that console colour.
const NAMED: [Color; 16] = [
    Color::Black,
    Color::Red,
    Color::Green,
    Color::Yellow,
    Color::Blue,
    Color::Magenta,
    Color::Cyan,
    Color::Gray,
    Color::DarkGray,
    Color::LightRed,
    Color::LightGreen,
    Color::LightYellow,
    Color::LightBlue,
    Color::LightMagenta,
    Color::LightCyan,
    Color::White,
];

/// the console slot (0-15) a colour means; None = the terminal's own default. the heatsync palette's
/// accents are the bright twins (the app's red is `#ff0000`, never the console's dim `aa0000`), and
/// the dim slots are fills.
fn raw(c: Color, t: Tier) -> Option<usize> {
    match c {
        Color::Reset => None,
        // twitch's purple: its blue channel is the strong one, so the fold would say blue. magenta is the
        // console colour nearest to purple (it is also a mention, a vip and a gift: the `[T]` beside it
        // tells them apart)
        c if c == crate::palette::TWITCH => Some(13),
        // plain yellow (3) is brown on the console: only the bright twin is yellow. a background is read
        // `& 7`, so the dim yellow of a fill stays as it is
        Color::Yellow | Color::Indexed(3) => Some(11),
        // the dim text gray
        c if c == READ || c == READ_STRIPE => Some(t.dim()),
        Color::Rgb(r, g, b) => Some(fold(r, g, b, t)),
        Color::Indexed(n) if n < 16 => Some(n as usize),
        Color::Indexed(n) => {
            let (r, g, b) = xterm(n);
            Some(fold(r, g, b, t))
        }
        named => Some(accent(NAMED.iter().position(|n| *n == named).unwrap_or(7))),
    }
}

/// a named colour as the app means it: red, green, blue, magenta and cyan are the bright slots.
fn accent(i: usize) -> usize {
    if (1..=6).contains(&i) {
        i | 8
    } else {
        i
    }
}

/// text: a colour's slot. with the exact palette slot 8 is the zebra stripe, so a dark grey is the read gray.
fn fg_slot(c: Color, t: Tier) -> Option<usize> {
    raw(c, t).map(|i| if t.exact && i == 8 { 7 } else { i })
}

/// a backdrop: a named colour is its own slot (a role badge's red is the bright one, the dim slots
/// hold fills), a mixed colour is the dark one it is nearest to, and the one dark grey is bright
/// black (the zebra stripe; 8 and up are drawn with blink, the console's bright background).
fn bg_slot(c: Color, t: Tier) -> Option<usize> {
    match c {
        // yellow, and heatsync's orange (its source label): the console's own brown is the nearest of its
        // colours to the orange, and the bright yellow with heatsync's palette
        Color::Yellow => Some(if t.exact { 11 } else { 3 }),
        c if c == crate::palette::HS_ORANGE => Some(if t.exact { 11 } else { 3 }),
        c if NAMED.contains(&c) => raw(c, t),
        c => raw(c, t).map(|i| if i == 8 { 8 } else { i & 7 }),
    }
}

/// the pixel a backdrop colour shows on the console, in the palette the console holds (`t`): the slot
/// `bg_slot` settles it to, as that palette draws it.
pub(crate) fn bg_px(c: Color, t: Tier) -> slots::Px {
    bg_slot(c, t).map_or([0, 0, 0], |s| t.px(s))
}

fn xterm(n: u8) -> (u8, u8, u8) {
    match n {
        16..=231 => {
            let k = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            let n = n - 16;
            (k(n / 36), k(n / 6 % 6), k(n % 6))
        }
        _ => {
            let v = 8 + 10 * (n - 232);
            (v, v, v)
        }
    }
}

/// a colour as one of the console's sixteen, hue first. the white in it is taken
/// out before the hue is read, so a pale violet is blue: nearest-colour maths sent
/// every mid-strength name colour to grey, and bold made that white, the colour of
/// the words after the name. bright past the point halfway to the dim twin's strength (the
/// kernel's own line, 0xaa, on its default palette). a colour with next to no hue goes on the grey ladder.
fn fold(r: u8, g: u8, b: u8, t: Tier) -> usize {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let spread = max - min;
    if u16::from(spread) * 8 < u16::from(max) || max == 0 {
        return grey(max, t);
    }
    // the console's own slot 3 is brown, which is the orange the palette has none of: a name that is
    // red with a quarter to two thirds of yellow in it (coral, orange red, chocolate) is that
    let yellow = u16::from(g - min) * 12;
    if !t.exact
        && r == max
        && u16::from(b - min) * 8 <= u16::from(spread)
        && (u16::from(spread) * 3..=u16::from(spread) * 8).contains(&yellow)
    {
        return 3;
    }
    let on = |c: u8| usize::from(c - min > spread / 2);
    let bright = if t.exact { 0xbf } else { 0xaa };
    (on(r) | on(g) << 1 | on(b) << 2) + if max > bright { 8 } else { 0 }
}

/// the slot whose grey is nearest.
fn grey(max: u8, t: Tier) -> usize {
    if t.exact {
        match max {
            0..=0x1f => 0,
            0x20..=0x5f => 8,
            0x60..=0xbf => 7,
            _ => 15,
        }
    } else {
        match max {
            0 => 0,
            1..=0x55 => 8,
            0x56..=0xaa => 7,
            _ => 15,
        }
    }
}

/// the console cannot draw these, so the kernel swaps the text colour for them
/// (vt.c build_attr: underline → cyan, italic → green, italic wins, the bright bit
/// kept). we do the swap ourselves, so the colour is ours and the check below sees it.
const UNDERLINE_HUE: usize = 6;

/// attributes the console has no glyphs for: settled into colours, then dropped.
const DROPPED: Modifier = Modifier::BOLD
    .union(Modifier::UNDERLINED)
    .union(Modifier::ITALIC);

/// settle every cell of a finished frame, for the console itself with its own palette (what the tests read).
#[cfg(test)]
pub(crate) fn settle(buf: &mut Buffer) {
    settle_in(buf, Tier::default());
}

/// settle every cell of a finished frame. `via_tmux`: the console is reached through tmux, whose client has
/// 8 colours and drops a bright colour to its dark twin (bright cyan on cyan became cyan on cyan). the
/// console's own way to say bright is bold, which tmux passes on, so a bright text colour is written as
/// its dark twin made bold. the picture on screen is the same. `exact`: heatsync's own palette is in
/// the console's slots (`conpal`), so a colour is the slot that holds exactly it.
pub(crate) fn settle_in(buf: &mut Buffer, t: Tier) {
    for cell in &mut buf.content {
        if cell.modifier.contains(Modifier::REVERSED) {
            settle_reversed(cell, t);
            continue;
        }
        // blink is the console's bright background: 8 and up
        let mut bg = bg_slot(cell.bg, t);
        if cell.modifier.contains(Modifier::SLOW_BLINK) {
            bg = bg.map(|b| b | 8);
        }
        let blank = cell.symbol().trim().is_empty();
        let mut fg = fg_slot(cell.fg, t);
        // default-coloured text keeps whatever intensity was drawn before it (a
        // colour reset does not reset it), so it is said out loud
        if fg.is_none() && !blank {
            fg = Some(t.plain());
        }
        // bold is the bright twin on the console; say it as a colour instead
        if cell.modifier.contains(Modifier::BOLD) {
            fg = Some(brighter(fg.unwrap_or(t.plain())));
        }
        // underline reads cyan (the bright twin if the text is bright); italic
        // keeps our colour
        if cell.modifier.contains(Modifier::UNDERLINED) && !cell.modifier.contains(Modifier::ITALIC)
        {
            fg = Some(UNDERLINE_HUE | (fg.unwrap_or(t.plain()) & 8));
        }
        cell.modifier.remove(DROPPED);
        // text is never its own backdrop, and a dim colour is never left on a dim colour
        // (black on the terminal's own black is a spacer, left as it is)
        if let (Some(f), false) = (fg, blank) {
            if bg.is_some() || f != 0 {
                fg = Some(t.lift(f, bg.unwrap_or(0)));
            }
        }
        if let Some(b) = bg {
            cell.bg = NAMED[b & 7];
            if b >= 8 {
                cell.modifier.insert(Modifier::SLOW_BLINK);
            }
        }
        if let Some(f) = fg {
            if t.via_tmux && f >= 8 {
                cell.fg = NAMED[f & 7];
                cell.modifier.insert(Modifier::BOLD);
            } else {
                cell.fg = NAMED[f];
            }
        }
    }
}

/// bold: the bright twin of a slot (the dim gray of the plain console is the light one). black stays
/// black: bold black text is a role badge's label, and the grey it would become reads worse on the badge.
fn brighter(f: usize) -> usize {
    match f {
        0 => 0,
        8 => 7,
        f => f | 8,
    }
}

/// a reversed cell shows its bg as the text and its fg as the backdrop (a
/// highlighted line, the cursor): both are named, and they read. bold is
/// dropped: its bright bit would leak into the text colour. a backdrop left to the
/// default is white (the app's hover and selection are black on white); a bright backdrop is the
/// console's blink, which the kernel applies after the swap.
fn settle_reversed(cell: &mut ratatui::buffer::Cell, t: Tier) {
    cell.modifier.remove(DROPPED);
    let text = bg_slot(cell.bg, t).map(|b| b & 7);
    let back = fg_slot(cell.fg, t).unwrap_or(15);
    let mut at = text.unwrap_or(0);
    if !t.reads(at, back) {
        at = [0, 7]
            .into_iter()
            .filter(|s| *s != back)
            .max_by(|x, y| t.contrast(*x, back).total_cmp(&t.contrast(*y, back)))
            .unwrap_or(0);
    }
    if text.is_some() || at != 0 {
        cell.bg = NAMED[at];
    }
    cell.fg = NAMED[back & 7];
    if back >= 8 {
        cell.modifier.insert(Modifier::SLOW_BLINK);
    }
}

#[cfg(test)]
pub(crate) mod frames;
#[cfg(test)]
mod tests;
