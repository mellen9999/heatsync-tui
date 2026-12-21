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
    matches!(mode, EmoteMode::Fb(_)) || started_on_the_console()
}

/// the screen is the kernel console: `TERM` says `linux`, or this is tmux and the terminal tmux is
/// attached to says so (inside tmux `TERM` is `tmux-256color` whatever is outside).
fn is_console(term: &str, tmux_client: Option<&crate::tmuxenv::Facts>) -> bool {
    term == "linux" || tmux_client.is_some_and(|f| f.on_the_console())
}

/// did this run start on the linux console, bare or through tmux? read once, from `TERM` and, in tmux,
/// from the one question tmux is asked at the start (`tmuxenv`).
#[cfg(not(test))]
pub(crate) fn started_on_the_console() -> bool {
    static TTY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TTY.get_or_init(|| {
        is_console(
            &std::env::var("TERM").unwrap_or_default(),
            crate::tmuxenv::started(),
        )
    })
}

/// a test's rows are a terminal emulator's, whatever terminal the tests are run from: read from the real
/// `TERM`, the suite went red on the console itself, and with it the arch package's check step (0.20.7).
/// a test that wants the console's rows draws with `EmoteMode::Fb`.
#[cfg(test)]
pub(crate) fn started_on_the_console() -> bool {
    false
}

/// the console is reached through tmux (whose client has 8 colours).
pub(crate) fn console_via_tmux() -> bool {
    crate::tmuxenv::started().is_some_and(|f| f.on_the_console())
}

/// the style a striped row wears.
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

/// put a message's rows on the stripe. the dim reply-context row above a reply
/// lifts to the lighter gray so it still reads.
pub(crate) fn apply(rows: &mut [RowPlan], style: Style, reply: bool) {
    for (i, r) in rows.iter_mut().enumerate() {
        r.line.style = style;
        if reply && i == 0 {
            for sp in &mut r.line.spans {
                if sp.style.fg == Some(palette::READ) {
                    sp.style = sp.style.fg(palette::READ_ON_STRIPE);
                }
            }
        }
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
