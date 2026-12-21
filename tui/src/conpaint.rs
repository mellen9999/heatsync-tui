//! the linux console's colours, settled by us. fbcon has 8 backgrounds and 16
//! foregrounds, and a truecolor value is folded by the kernel itself — which also
//! RESETS the bold we asked for (`max(r,g,b) > 0xaa` is bright, else normal) and
//! drops a dim background to black (`r & 0x80`). so a dim purple name on the purple
//! fill landed on the fill's own colour (invisible) and the dim red fill was black.
//! one law, on the finished frame, console tier only: every colour becomes a named
//! console colour chosen here (bright is a colour, not an attribute the kernel may
//! drop), a fill keeps its hue, and text is never the colour of what it sits on.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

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

/// the console colour (0-15) a colour means; None = the terminal's own default.
fn index(c: Color) -> Option<usize> {
    match c {
        Color::Reset => None,
        // twitch's purple: its blue channel is the strong one, so the fold would say blue. magenta is the
        // console colour nearest to purple (it is also a mention, a vip and a gift: the `[T]` beside it
        // tells them apart)
        c if c == crate::palette::TWITCH => Some(5),
        // plain yellow (3) is brown on the console: only the bright twin is yellow. a background is read
        // `& 7`, so the dim yellow of a fill stays as it is
        Color::Yellow | Color::Indexed(3) => Some(11),
        Color::Rgb(r, g, b) => Some(fold(r, g, b)),
        Color::Indexed(n) if n < 16 => Some(n as usize),
        Color::Indexed(n) => {
            let (r, g, b) = xterm(n);
            Some(fold(r, g, b))
        }
        named => Some(NAMED.iter().position(|n| *n == named).unwrap_or(7)),
    }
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
/// the words after the name. bright when its strongest channel is past 0xaa (the
/// kernel's own line). a colour with next to no hue goes on the grey ladder.
fn fold(r: u8, g: u8, b: u8) -> usize {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let spread = max - min;
    if u16::from(spread) * 8 < u16::from(max) || max == 0 {
        return match max {
            0 => 0,
            1..=0x55 => 8,
            0x56..=0xaa => 7,
            _ => 15,
        };
    }
    let on = |c: u8| usize::from(c - min > spread / 2);
    (on(r) | on(g) << 1 | on(b) << 2) + if max > 0xaa { 8 } else { 0 }
}

/// a background: the console has the dark eight only (bright comes from blink).
fn bg_index(c: Color) -> Option<usize> {
    index(c).map(|i| i & 7)
}

/// the console cannot draw these, so the kernel swaps the text colour for them
/// (vt.c build_attr: underline → cyan, italic → green, italic wins, the bright bit
/// kept). we do the swap ourselves, so the colour is ours and the check below sees it.
const UNDERLINE_HUE: usize = 6;

/// attributes the console has no glyphs for: settled into colours, then dropped.
const DROPPED: Modifier = Modifier::BOLD
    .union(Modifier::UNDERLINED)
    .union(Modifier::ITALIC);

/// settle every cell of a finished frame, for the console itself (what the tests read).
#[cfg(test)]
pub(crate) fn settle(buf: &mut Buffer) {
    settle_in(buf, false);
}

/// settle every cell of a finished frame. `via_tmux`: the console is reached through tmux, whose client has
/// 8 colours and drops a bright colour to its dark twin (bright cyan on cyan became cyan on cyan). the
/// console's own way to say bright is bold, which tmux passes on, so a bright text colour is written as
/// its dark twin made bold. the picture on screen is the same.
pub(crate) fn settle_in(buf: &mut Buffer, via_tmux: bool) {
    for cell in &mut buf.content {
        if cell.modifier.contains(Modifier::REVERSED) {
            settle_reversed(cell);
            continue;
        }
        // the console's one dark grey background is black + blink (bright black): what the zebra stripe
        // already is. a grey that folds to it is written that way instead of dropping to plain black
        let dark_grey = index(cell.bg) == Some(8);
        let bg = bg_index(cell.bg);
        let bright_bg = dark_grey || cell.modifier.contains(Modifier::SLOW_BLINK);
        if dark_grey {
            cell.modifier.insert(Modifier::SLOW_BLINK);
        }
        let mut fg = index(cell.fg);
        // default-coloured text keeps whatever intensity was drawn before it (a
        // colour reset does not reset it), so it is said out loud: light grey
        if fg.is_none() && !cell.symbol().trim().is_empty() {
            fg = Some(7);
        }
        // bold is the bright twin on the console; say it as a colour instead
        if cell.modifier.contains(Modifier::BOLD) {
            fg = Some(fg.unwrap_or(7) | 8);
        }
        // underline reads cyan (the bright twin if the text is bright); italic
        // keeps our colour
        if cell.modifier.contains(Modifier::UNDERLINED) && !cell.modifier.contains(Modifier::ITALIC)
        {
            fg = Some(UNDERLINE_HUE | (fg.unwrap_or(7) & 8));
        }
        cell.modifier.remove(DROPPED);
        if let (Some(f), Some(b)) = (fg, bg) {
            let under = b + if bright_bg { 8 } else { 0 };
            if f == under {
                fg = Some(if under == 15 { 0 } else { 15 });
            }
        }
        if let Some(b) = bg {
            cell.bg = NAMED[b];
        }
        if let Some(f) = fg {
            if via_tmux && f >= 8 {
                cell.fg = NAMED[f & 7];
                cell.modifier.insert(Modifier::BOLD);
            } else {
                cell.fg = NAMED[f];
            }
        }
    }
}

/// a reversed cell shows its bg as the text and its fg as the backdrop (a
/// highlighted line, the cursor): both are named, and they never match. bold is
/// dropped: its bright bit would leak into the text colour. a backdrop left to the
/// default is said out loud (light grey).
fn settle_reversed(cell: &mut ratatui::buffer::Cell) {
    cell.modifier.remove(DROPPED);
    let text = bg_index(cell.bg);
    let back = Some(index(cell.fg).map_or(7, |i| i & 7));
    if let (Some(t), Some(b)) = (text, back) {
        if t == b {
            cell.bg = NAMED[if b == 7 { 0 } else { 15 }];
            cell.fg = NAMED[b];
            return;
        }
    }
    if let Some(t) = text {
        cell.bg = NAMED[t];
    }
    if let Some(b) = back {
        cell.fg = NAMED[b];
    }
}

#[cfg(test)]
pub(crate) mod frames;
#[cfg(test)]
mod tests;
