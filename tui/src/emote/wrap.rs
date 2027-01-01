//! getting a picture's escape through tmux to the right cell: wrap, peel, re-escape, place, erase.

use ratatui_image::protocol::Protocol;

/// how a frame's sixel reaches the outer terminal.
#[derive(Clone, Copy)]
pub(super) enum SixelWrap {
    /// no tmux: the crate's output as is.
    Bare,
    /// tmux without sixel support: DCS passthrough, re-escaped (see below).
    Passthrough,
    /// tmux that draws sixel itself: plain sixel, tmux owns the pixels.
    Native,
}

/// the plain sixel (`ESC P ... ESC \\`) inside the crate's tmux wrapper. the crate
/// writes `ESC Ptmux;` + its own escape-doubled cell clear + the sixel + `ESC \\`;
/// the clear is dropped here (its cursor-down/up clamps at the bottom row and drops
/// the image a row high), callers put `erase_block` in its place. None for any
/// other shape, so a future encoder change leaves the sixel untouched.
fn peel_tmux(data: &str) -> Option<String> {
    let body = data.strip_prefix("\x1bPtmux;")?.strip_suffix("\x1b\\")?;
    let at = body.find("\x1b\x1bP")?;
    let sixel = format!("\x1b{}", &body[at + 2..]);
    (sixel.starts_with("\x1bP") && sixel.ends_with("\x1b\\")).then_some(sixel)
}

/// a sixel that ends its last band without a graphics newline. the encoder writes `-` after EVERY band,
/// the last too: a terminal then takes the cursor down past the picture (xterm and contour do, and scroll
/// for it when the picture ends on the last row), instead of leaving it on the picture's last row like the
/// spec's own sixel would. found by the last `-` straight before the closing `ESC \` (doubled inside the
/// crate's tmux wrapper); any other shape is left as it is.
pub(super) fn end_without_newline(proto: &mut Protocol) {
    let Protocol::Sixel(s) = proto else {
        return;
    };
    let tail = s.data.trim_end_matches(['\x1b', '\\']);
    if tail.len() == s.data.len() || !tail.ends_with('-') {
        return;
    }
    let at = tail.len() - 1;
    s.data.remove(at);
}

/// peel the crate's passthrough wrapper off a sixel so tmux sees the plain
/// sixel and keeps it in its own grid (redrawn with the pane, never torn by a
/// repaint). cleared cells first, same as the passthrough path, so a loading
/// placeholder name can't show through. non-matching shapes are left alone.
pub(super) fn unwrap_tmux_passthrough(proto: &mut Protocol) {
    let Protocol::Sixel(s) = proto else {
        return;
    };
    let Some(sixel) = peel_tmux(&s.data) else {
        return;
    };
    s.data = format!("{}{sixel}", blank_block(s.area.width, s.area.height));
    s.is_tmux = false;
}

/// an iterm2 picture without the cell clear ratatui-image puts in front of it. that clear walks the
/// cursor down and up again (which clamps at the bottom row and lands the picture a row high), and the
/// cells under the picture are already blank: `draw` fills them with NBSP, which the diff writes over
/// whatever was there. inside tmux the wrapper comes off too. any other shape is left alone.
pub(super) fn peel_iterm2_clear(proto: &mut Protocol) {
    let Protocol::ITerm2(i) = proto else {
        return;
    };
    if i.is_tmux {
        // `ESC P tmux ; <clear> ESC ESC ] 1337 ; File=... BEL ESC \`: the bare escape is what sits
        // between the doubled ESC and the BEL. it is wrapped again, at an absolute cell, on its way out
        let found = i.data.find("\x1b\x1b]1337;File=").zip(i.data.rfind('\x07'));
        // a BEL before the marker is not the end of this picture: that shape is left alone
        if let Some(bare) = found.and_then(|(at, end)| i.data.get(at + 1..=end)) {
            i.data = bare.to_owned();
        }
        return;
    }
    if let Some(at) = i.data.find("\x1b]1337;File=") {
        i.data.drain(..at);
    }
}

/// re-escape ratatui-image's tmux passthrough wrapper. THIS is the flicker.
///
/// passthrough is `ESC Ptmux;` + payload + `ESC \`, and every ESC inside the
/// payload must be DOUBLED — tmux halves them again and forwards the result to
/// the outer terminal, ending the sequence at the first undoubled `ESC \`.
/// ratatui-image only doubles the sixel's LEADING escape; the `ESC \`
/// that terminates the sixel itself is left single. so tmux ends the
/// passthrough on the sixel's own terminator and forwards a sixel with NO
/// string terminator. foot then sits in sixel-parsing state consuming whatever
/// tmux writes next — our chat text — as image data, until the next emote's
/// stray terminator finally closes it. text disappears into images, images land
/// a frame late: that's the flicker.
///
/// so unwrap what the crate built and re-wrap it correctly. anything that
/// doesn't match the crate's exact shape is left untouched, so a future encoder
/// change degrades to today's behaviour instead of emitting a mangled escape.
///
/// the sixel is also prefixed with an ERASE of its own cell block, because a
/// second thing goes wrong under tmux. while an emote loads, the layout parks
/// the truncated name in the cells it reserved; the frame it turns ready, the
/// layout writes spaces there instead — but ratatui-image marks every cell of
/// an image `skip`, so ratatui never EMITS those spaces and the name is never
/// erased. in a bare terminal the pixels simply cover the stale glyphs. tmux is
/// not a bare terminal: passthrough pixels are invisible to it, its own screen
/// still holds the name, and it repaints that name over the emote. erasing the
/// block from inside the same string fixes the ordering for good — one cursor
/// save, `ECH` per row, restore, then the pixels land on cleared cells.
pub(super) fn fix_tmux_passthrough(proto: &mut Protocol) {
    let Protocol::Sixel(s) = proto else {
        return;
    };
    if !s.is_tmux {
        return;
    }
    let Some(sixel) = peel_tmux(&s.data) else {
        return;
    };
    s.data = format!(
        "{}\x1bPtmux;{}\x1b\\",
        erase_block(s.area.width, s.area.height),
        sixel.replace('\x1b', "\x1b\x1b")
    );
}

/// the pane offset for one `blit`: what the watcher last stored, else asked of tmux at most ONCE for
/// the whole batch (after a resize every picture is re-emitted at once; a fork per picture was a
/// frame hitch). a pane that is not on screen answers None, and that answer is kept too.
pub(super) struct Offset {
    at: Option<(u16, u16)>,
    asked: bool,
}

impl Offset {
    pub(super) fn new(at: Option<(u16, u16)>) -> Offset {
        Offset { at, asked: false }
    }

    /// what is known without asking.
    pub(super) fn known(&self) -> Option<(u16, u16)> {
        self.at
    }

    pub(super) fn get(&mut self, ask: impl FnOnce() -> Option<(u16, u16)>) -> Option<(u16, u16)> {
        if self.at.is_none() && !self.asked {
            self.asked = true;
            self.at = ask();
        }
        self.at
    }
}

/// packed pane offset meaning "unknown".
pub(super) const NO_OFFSET: u32 = u32::MAX;

/// tmux format: visible flag, pane left/top, and rows a top status line takes.
const PANE_FMT: &str = "#{&&:#{window_active},#{pane_active}} #{pane_left} #{pane_top} \
#{?#{==:#{status-position},top},#{?#{==:#{status},off},0,#{?#{==:#{status},on},1,#{status}}},0}";

/// where this pane's top-left cell is on the outer terminal, None when the pane
/// isn't the visible one (tmux with `allow-passthrough on` drops hidden panes'
/// passthrough, `all` forwards it — to the wrong place).
pub(super) fn pane_offset() -> Option<(u16, u16)> {
    let pane = std::env::var("TMUX_PANE").ok()?;
    let out = crate::emote::tmuxpass::tmux_bounded(
        &[],
        &["display-message", "-p", "-t", &pane, PANE_FMT],
    )?;
    parse_pane_offset(&out)
}

pub(super) fn parse_pane_offset(s: &str) -> Option<(u16, u16)> {
    let mut f = s.split_whitespace();
    let visible = f.next()? == "1";
    let left: u16 = f.next()?.parse().ok()?;
    let top: u16 = f.next()?.parse().ok()?;
    let status: u16 = f.next()?.parse().ok()?;
    visible.then_some((left, top + status))
}

/// a native-mode sixel as tmux passthrough, for a frame that replaces the one before it in place.
/// tmux forwards the payload to the outer terminal at the OUTER cursor, so it saves that cursor,
/// jumps to the absolute cell (pane offset + rect, 1-based), sets the cells' colour, blanks the block,
/// paints, and restores — all inside the passthrough, every ESC doubled so tmux forwards it intact.
/// the block is blanked each frame: a sixel with see-through pixels leaves what is under them, so
/// without it the last frame's pixels would stay wherever this frame is clear (a trail). the blank is
/// by absolute position, not the native erase: that one saves the cursor too, and the save does not nest.
#[cfg(test)]
pub(super) fn passthrough_in_place(
    native: &str,
    off: (u16, u16),
    at: (u16, u16),
    size: (u16, u16),
    set: &str,
) -> String {
    let mut a = Around::default();
    a.push(in_place_payload(native, off, at, size, set));
    a.take().unwrap_or_default()
}

/// what [`passthrough_in_place`] carries, not yet wrapped for tmux.
pub(super) fn in_place_payload(
    native: &str,
    off: (u16, u16),
    at: (u16, u16),
    size: (u16, u16),
    set: &str,
) -> String {
    let sixel = native.find("\x1bP").map_or(native, |i| &native[i..]);
    let cell = |row: u16| format!("\x1b[{};{}H", off.1 + at.1 + row + 1, off.0 + at.0 + 1);
    let mut body = String::from(set);
    for row in 0..size.1 {
        body.push_str(&format!("{}\x1b[{}X", cell(row), size.0));
    }
    body.push_str(&cell(0));
    body.push_str(sixel);
    body.push_str("\x1b[0m");
    payload_at(&body, off, at)
}

/// one picture escape placed at the absolute outer cell of pane cell `at`, not yet wrapped for tmux.
pub(super) fn payload_at(sixel: &str, off: (u16, u16), at: (u16, u16)) -> String {
    format!(
        "\x1b7\x1b[{};{}H{sixel}\x1b8",
        off.1 + at.1 + 1,
        off.0 + at.0 + 1
    )
}

/// the pictures of one frame that go around tmux, carried by ONE passthrough. tmux ends every
/// passthrough it forwards with tty_invalidate: it forgets the screen, shows the cursor, sends it home
/// and resets the scroll region (measured at foot: `?25h`, `1;1H`, `1;21r` after each one), and does
/// not hide the cursor again until it ends its event pass. one passthrough per picture was that once per
/// picture, to every client attached, the linux console's included. every picture saves and restores
/// the outer cursor itself and carries its own absolute cell, so in one passthrough they run in turn as
/// they did apart.
#[derive(Default)]
pub(super) struct Around(String);

/// the most one passthrough is let hold, before its ESCs are doubled: a quarter of tmux's default buffer.
const AROUND_MAX: usize = 256 * 1024;

impl Around {
    /// add one picture (its payload, ESCs single).
    pub(super) fn push(&mut self, payload: String) {
        self.0.push_str(&payload);
    }

    /// a batch this big leaves before the next picture joins it: tmux throws away a passthrough that runs
    /// past its input buffer (`input-buffer-size`, 1MB unless set), every picture in it, so one is never
    /// let get near that.
    pub(super) fn full(&self) -> bool {
        self.0.len() >= AROUND_MAX
    }

    /// the whole batch as one tmux passthrough, ESCs doubled; empties it. None when it held nothing.
    pub(super) fn take(&mut self) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let body = std::mem::take(&mut self.0);
        Some(format!(
            "\x1bPtmux;{}\x1b\\",
            body.replace('\x1b', "\x1b\x1b")
        ))
    }
}

/// the escape that sets a background colour (`Reset` = the terminal's own).
pub(super) fn bg_sgr(c: ratatui::style::Color) -> String {
    use ratatui::style::Color::*;
    let n = match c {
        Reset => return "\x1b[49m".into(),
        Rgb(r, g, b) => return format!("\x1b[48;2;{r};{g};{b}m"),
        Indexed(i) => return format!("\x1b[48;5;{i}m"),
        Black => 40,
        Red => 41,
        Green => 42,
        Yellow => 43,
        Blue => 44,
        Magenta => 45,
        Cyan => 46,
        Gray => 47,
        DarkGray => 100,
        LightRed => 101,
        LightGreen => 102,
        LightYellow => 103,
        LightBlue => 104,
        LightMagenta => 105,
        LightCyan => 106,
        White => 107,
    };
    format!("\x1b[{n}m")
}

/// `data` (an erase, then a sixel) with the cells' colour set around it. a tmux passthrough wrapper
/// carries its escapes doubled, so the colour goes inside it, or it would set tmux's colour, not the
/// terminal's.
pub(super) fn under_colour(data: &str, set: &str) -> String {
    const OFF: &str = "\x1b[0m";
    match data
        .strip_prefix("\x1bPtmux;")
        .and_then(|d| d.strip_suffix("\x1b\\"))
    {
        Some(body) => format!(
            "\x1bPtmux;{}{body}{}\x1b\\",
            set.replace('\x1b', "\x1b\x1b"),
            OFF.replace('\x1b', "\x1b\x1b")
        ),
        None => format!("{set}{data}{OFF}"),
    }
}

/// blank a `w`x`h` cell block at the cursor and leave the cursor exactly where
/// it started. DECSC/DECRC rather than cursor-up: at the bottom of the screen a
/// cursor-down is clamped and the matching cursor-up would land a row high,
/// dropping the image one row off its cells.
pub(super) fn erase_block(w: u16, h: u16) -> String {
    if w == 0 || h == 0 {
        return String::new();
    }
    let mut out = String::from("\x1b7"); // DECSC — save cursor
    for row in 0..h {
        out.push_str(&format!("\x1b[{w}X")); // ECH — erase w cells, cursor stays
        if row + 1 < h {
            out.push_str("\x1b[B"); // CUD — next row of the block
        }
    }
    out.push_str("\x1b8"); // DECRC — restore cursor
    out
}

/// `erase_block` for a picture tmux keeps in its own grid: spaces, not an erase. tmux drops every
/// picture on a row an erase touches (ECH frees the whole line's images), so a badge's erase took
/// the badge beside it and an emote's took the line's badges; a space frees only the picture under
/// it. each row starts from the saved cursor, so a block at the right edge never lands a cell off.
pub(super) fn blank_block(w: u16, h: u16) -> String {
    if w == 0 || h == 0 {
        return String::new();
    }
    let row = " ".repeat(usize::from(w));
    let mut out = String::from("\x1b7");
    for r in 0..h {
        if r > 0 {
            out.push_str(&format!("\x1b8\x1b[{r}B"));
        }
        out.push_str(&row);
    }
    out.push_str("\x1b8");
    out
}
