//! a picture written at the cursor (sixel, iterm2) that ends on the screen's last row: which terminals
//! scroll the whole screen for it, and which leave the cursor on the picture's last row and stay put.
//! every verdict is from the terminal's own source; anything not named here is `Scrolls`, so an unknown
//! terminal keeps the box's lifted layout (`draw::lifts`).
//!
//! - foot: the cursor goes ON the last sixel row ("allows printing sixels on the last row without
//!   scrolling up", CHANGELOG 1.15.0; `sixel.c` `sixel_unhook`/`linefeed_count`, rows - 1 linefeeds)
//! - xterm: `finished_parsing` in graphics_sixel.c puts it on the last row of the image, at its column
//! - contour: `Screen::sixelImage` (screen/Screen.cpp), `ImageCursorPolicy::OnLastImageRow`
//! - wezterm (draws iterm2 pictures here): `set_image` (terminalstate/image.rs) starts a new line only
//!   BETWEEN a picture's rows
//! - iterm2: `writeBaseCharacter` (InlineImages/VT100InlineImageHelper.m) appends a linefeed only before
//!   each row after the first
//! - mlterm: `show_picture` (vtemu/vt_parser.c) line-feeds once more after the picture unless DECSET 8452
//!   is set, so 8452 is set for it, once, and given back on every way out
//! - tmux drawing sixel itself: `image_write` (image-grid.c) scrolls whenever the picture's rows reach
//!   the last row of the pane, for a picture of any height, with or without 8452 (measured on tmux
//!   3.8a, and tmux reads no 8452 at all). it cannot draw there; the box lifts its picture a row.
//!
//! the sixel data itself ends no band with a graphics newline (`wrap::end_without_newline`): xterm and
//! contour take the cursor down past the image for one, and scroll for it on the last row.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

/// what a terminal does for a picture that ends on the last row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastRow {
    /// nothing: the cursor stays on the picture's last row.
    Fine,
    /// nothing once DECSET 8452 is on (`on`).
    NeedsMode,
    /// the screen scrolls, or nobody has checked.
    Scrolls,
}

/// the terminal the environment names, with no tmux around it. `has` is "this variable is set".
pub fn bare(term: &str, prog: &str, has: impl Fn(&str) -> bool) -> LastRow {
    if term.starts_with("foot")
        || term.contains("contour")
        || prog == "WezTerm"
        || has("WEZTERM_EXECUTABLE")
        || prog == "iTerm.app"
        || has("ITERM_SESSION_ID")
        || has("XTERM_VERSION")
    {
        LastRow::Fine
    } else if term.contains("mlterm") || has("MLTERM") {
        LastRow::NeedsMode
    } else {
        LastRow::Scrolls
    }
}

/// the terminal around tmux, as tmux names it (lowercase). tmux that draws sixel itself scrolls; one that
/// passes the picture on is as good as the terminal that gets it, but a mode cannot be set through it.
pub fn in_tmux(termname: &str, termtype: &str, native: bool) -> LastRow {
    let is = |n: &str| termname.starts_with(n) || termtype.starts_with(n);
    if native {
        LastRow::Scrolls
    } else if is("foot") || is("wezterm") {
        LastRow::Fine
    } else {
        LastRow::Scrolls
    }
}

/// DECSET 8452: the cursor stays beside the picture.
pub(crate) const ON: &str = "\x1b[?8452h";
pub(crate) const OFF: &str = "\x1b[?8452l";

/// the terminal needs it on (set by the app's start).
static WANTED: AtomicBool = AtomicBool::new(false);
/// it was asked for and not given back yet.
static ASKED: AtomicBool = AtomicBool::new(false);

/// remember that this terminal needs the mode.
pub(crate) fn want(yes: bool) {
    WANTED.store(yes, Ordering::SeqCst);
}

/// turn the mode on if the terminal needs it. runs at the start and after a resume.
pub(crate) fn on() {
    if !WANTED.load(Ordering::SeqCst) {
        return;
    }
    let mut o = std::io::stdout();
    let _ = o.write_all(ON.as_bytes());
    let _ = o.flush();
    ASKED.store(true, Ordering::SeqCst);
}

/// the mode back off, if it was turned on. safe to run twice.
pub(crate) fn release(o: &mut impl Write) {
    release_flag(&ASKED, o);
}

fn release_flag(asked: &AtomicBool, o: &mut impl Write) {
    if asked.swap(false, Ordering::SeqCst) {
        let _ = o.write_all(OFF.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminals_checked_in_their_source_are_named_and_the_rest_scroll() {
        let none = |_: &str| false;
        assert_eq!(bare("foot", "", none), LastRow::Fine);
        assert_eq!(bare("foot-direct", "", none), LastRow::Fine);
        assert_eq!(bare("contour", "", none), LastRow::Fine);
        assert_eq!(bare("xterm-256color", "WezTerm", none), LastRow::Fine);
        assert_eq!(bare("xterm-256color", "iTerm.app", none), LastRow::Fine);
        assert_eq!(
            bare("xterm-256color", "", |k| k == "XTERM_VERSION"),
            LastRow::Fine
        );
        assert_eq!(bare("mlterm", "", none), LastRow::NeedsMode);
        assert_eq!(
            bare("xterm-256color", "", |k| k == "MLTERM"),
            LastRow::NeedsMode
        );
        // an unnamed sixel terminal (a plain `xterm-256color`), vte, st, mintty: nobody looked
        for t in ["xterm-256color", "xterm", "st-256color", "xterm-mintty", ""] {
            assert_eq!(bare(t, "", none), LastRow::Scrolls, "{t}");
        }
    }

    #[test]
    fn around_tmux_only_a_terminal_that_gets_the_picture_itself_is_fine() {
        assert_eq!(in_tmux("foot", "foot", false), LastRow::Fine);
        assert_eq!(
            in_tmux("xterm-256color", "wezterm 2026", false),
            LastRow::Fine
        );
        // tmux drawing the sixel itself scrolls its own pane, whatever is behind it
        assert_eq!(in_tmux("foot", "foot", true), LastRow::Scrolls);
        // a mode cannot be set through tmux, so mlterm around it keeps the lifted box
        assert_eq!(in_tmux("mlterm", "", false), LastRow::Scrolls);
    }

    #[test]
    fn the_mode_is_given_back_once_and_only_if_it_was_asked() {
        let asked = AtomicBool::new(false);
        let mut o = Vec::new();
        release_flag(&asked, &mut o);
        assert!(o.is_empty(), "never turned on: nothing to give back");
        asked.store(true, Ordering::SeqCst);
        release_flag(&asked, &mut o);
        assert_eq!(o, OFF.as_bytes());
        release_flag(&asked, &mut o);
        assert_eq!(o, OFF.as_bytes(), "a second release writes nothing");
    }
}
