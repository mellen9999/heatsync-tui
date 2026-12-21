//! zebra stripes: every other message sits on a `#444444` background, text
//! colours unchanged. which stripe a message wears is stamped on the message
//! (`Extra::stripe`) when it lands, so it keeps its stripe as chat scrolls.
//!
//! the stripe is a row style, and where a terminal cannot show 24-bit colour it
//! is the nearest thing it can: xterm index 238 (exactly `#444444`) on 256
//! colours, and on the linux console black + the blink attribute, which fbcon
//! draws as a bright background (index 8, `#555555` by default). that last one
//! is [`style`]'s `console` arm — the one place to change if a console shows it
//! differently.

use crate::emote::render::under_key;
use crate::layout::{pings_me, truecolor, EmoteMode, RowPlan};
use crate::palette::{self, Fill};
use heatsync_core::Message;
use ratatui::style::{Color, Modifier, Style};

/// the stripe as pixels, for the pictures flattened onto it (sixel).
pub(crate) const STRIPE_PX: [u8; 3] = {
    let s = heatsync_core::namecolor::STRIPE;
    [(s >> 16) as u8, (s >> 8) as u8, s as u8]
};

/// what a picture sits on. the console cannot blend a picture into its row, so each is flattened onto
/// the colour the row's cells show; that colour is a slot of the console's palette, which is heatsync's
/// own or the kernel's, so it is read from the palette as it is now ([`Under::px`]), never kept as a number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Under {
    /// the plain black of the console
    #[default]
    Black,
    /// the zebra stripe
    Stripe,
    /// a notification row's fill
    Fill(Fill),
}

impl Under {
    /// what a picture asked for through these loaders sits on: only the console's own loader flattens
    /// onto a backdrop (a sixel keeps its clear pixels and lets the cell show through).
    pub(crate) fn for_loader(
        self,
        store: &Option<crate::emote::render::EmoteStore>,
        fb: &Option<crate::emote::fb::FbEmotes>,
    ) -> Under {
        if store.is_none() && fb.is_some() {
            self
        } else {
            Under::Black
        }
    }

    /// the pixel the console shows there, with the palette in the console now.
    pub(crate) fn px(self) -> [u8; 3] {
        let t = crate::conpal::tier();
        match self {
            Under::Black => [0, 0, 0],
            Under::Stripe => crate::conpaint::bg_px(palette::STRIPE, t),
            Under::Fill(f) => crate::conpaint::bg_px(f.bg(), t),
        }
    }
}

/// what this line's pictures sit on: its fill if it wears one (a notification, a ping, a first message),
/// else the stripe when its turn has come, else black.
pub(crate) fn under(m: &Message, me: &[String], on: bool) -> Under {
    under_with(m, crate::fill::of(m, pings_me(m, me)), on)
}

/// [`under`] for a line whose fill is already known.
pub(crate) fn under_with(m: &Message, fill: Option<Fill>, on: bool) -> Under {
    match fill {
        Some(f) => Under::Fill(f),
        None if on && m.extra.stripe && !red_row(m) => Under::Stripe,
        None => Under::Black,
    }
}

/// does this line sit on a stripe? it does when the setting is on, its stripe
/// turn has come, and it wears no solid fill (a notification, a ping, a first
/// message): a filled row keeps its turn but is not striped.
#[cfg(test)]
pub(crate) fn striped(m: &Message, me: &[String], on: bool) -> bool {
    under(m, me, on) == Under::Stripe
}

/// a row drawn in red (a timeout or ban line, a run with a ban in it) is not striped: red on
/// `#444444` does not read. it keeps its turn in the pattern, like a filled row.
fn red_row(m: &Message) -> bool {
    match m.extra.run.as_deref().filter(|r| r.many()) {
        Some(run) => run.red(),
        None => m
            .note
            .as_ref()
            .is_some_and(|n| n.kind == heatsync_core::NoteKind::Mod),
    }
}

/// is this the linux console (text, or the framebuffer tier)?
pub(crate) fn console(mode: EmoteMode) -> bool {
    matches!(mode, EmoteMode::Fb(_)) || console_now()
}

/// is the screen the kernel console RIGHT NOW? bare, `TERM` says `linux`. inside tmux `TERM` is
/// `tmux-256color` whatever is outside, and the screen is whatever terminal tmux is attached to at this
/// moment (`tmuxenv`): a session started on the console and attached again from a terminal emulator is
/// no console, and one started in a terminal emulator and attached from a tty is one. every choice
/// that only the console needs reads this, per frame (an atomic load), never a value kept from the start.
pub(crate) fn console_now() -> bool {
    crate::tmuxenv::console_now().unwrap_or_else(term_is_linux)
}

/// `TERM` says `linux`, outside tmux (read once: a bare console never turns into something else).
/// inside tmux `TERM` is tmux's `default-terminal`, which says nothing of the screen: a server started
/// on the console keeps `linux` there for every client that attaches after, a terminal emulator too.
#[cfg(not(test))]
fn term_is_linux() -> bool {
    static TTY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TTY.get_or_init(|| {
        term_names_console(
            std::env::var_os("TMUX").is_some(),
            &std::env::var("TERM").unwrap_or_default(),
        )
    })
}

/// `TERM` names the console only where it is the terminal's own: outside tmux.
fn term_names_console(in_tmux: bool, term: &str) -> bool {
    !in_tmux && term == "linux"
}

/// a test's rows are a terminal emulator's, whatever terminal the tests are run from: read from the real
/// `TERM`, the suite went red on the console itself, and with it the arch package's check step (0.20.7).
/// a test that wants the console's rows draws with `EmoteMode::Fb`, or pretends a client on a tty
/// (`tmuxenv::pretend_client`).
#[cfg(test)]
fn term_is_linux() -> bool {
    false
}

/// the framebuffer tier needs the console to be what is on screen. tmux says it is not (the session was
/// attached again from a terminal emulator): its pictures would land in /dev/fb0 under another
/// program's screen, so the tier draws names, and the pictures return with the console.
pub(crate) fn left_the_console() -> bool {
    crate::tmuxenv::console_now() == Some(false)
}

/// the style a striped row wears, for the terminal that is attached now.
pub(crate) fn style(mode: EmoteMode) -> Style {
    if console(mode) {
        // no 24-bit background here: blink = bright background on fbcon
        Style::new()
            .bg(Color::Black)
            .add_modifier(Modifier::SLOW_BLINK)
    } else if truecolor() {
        Style::new().bg(palette::STRIPE)
    } else {
        Style::new().bg(Color::Indexed(238))
    }
}

/// is this row style a stripe? (what the tests read: the draw gives any row background its width)
#[cfg(test)]
pub(crate) fn is_stripe(s: &Style) -> bool {
    s.bg == Some(palette::STRIPE)
        || s.bg == Some(Color::Indexed(238))
        || (s.bg == Some(Color::Black) && s.add_modifier.contains(Modifier::SLOW_BLINK))
}

/// put a message's rows on the stripe. the dim reply-context row above a reply stays off it, on the
/// plain background with its normal dim gray: only the message's own rows wear the stripe.
pub(crate) fn apply(rows: &mut [RowPlan], style: Style, reply: bool) {
    for r in rows.iter_mut().skip(usize::from(reply)) {
        r.line.style = style;
    }
}

/// the cache key of a picture on a stripe or a fill, where this tier needs its own. the key says the
/// pixel the picture is flattened onto, so a palette that changes while the app runs (the setting
/// turned on or off, a resume, a passthrough that was blocked) asks for a new copy and never shows an old one.
pub(crate) fn picture_key(key: String, under: Under) -> String {
    match under {
        Under::Black => key,
        u => under_key(&key, u.px()),
    }
}

#[cfg(test)]
mod tests;
