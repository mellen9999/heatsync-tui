//! the app has two ways to draw pictures, and tmux can show it to either: the sixel/kitty store for a
//! terminal emulator (foot, kitty), the framebuffer for the linux console (a tty). a tmux session outlives
//! its clients, so the one that is attached when the app starts is not the one that is attached later: the
//! backend that fits is opened the first time a client that needs it is there, and drawn for from then on.
//!
//! which client is "the client": whichever one tmux says is current (`tmuxenv`, the one watched answer:
//! tmux's most recently active client, the one that last had a key or a focus). with a foot window and a
//! tty both attached the pane shows the same cells to both, but its pictures are drawn for one, the current
//! one; the other shows plain blanks where they would be, until it is the one used.
//!
//! nothing here asks tmux: the client is read from `tmuxenv`, and a backend is only tried when the client
//! has moved since the last try (`tmuxenv::epoch`), never on a frame.

use crate::app::App;
use crate::emote::fb::FbEmotes;
use crate::emote::render::EmoteStore;
use std::sync::atomic::{AtomicBool, Ordering};

/// which of the two backends draws now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// sixel/kitty, into the terminal emulator the client is
    Term,
    /// the framebuffer, under the console the client is
    Fb,
    /// names: nothing here can draw for this client
    Text,
}

/// the backend for the client tmux shows now (or the terminal itself, outside tmux).
pub(crate) fn pick(store: &Option<EmoteStore>, fb: &Option<FbEmotes>) -> Pick {
    let console = crate::tmuxenv::console_now();
    match (store, fb) {
        // the client is the console: its pixels are the framebuffer's, and a sixel could not be drawn there
        (_, Some(_)) if console == Some(true) => Pick::Fb,
        // a terminal emulator (or no tmux): the store, while the terminal it was made for is the one attached
        (Some(s), _) if console != Some(true) && s.usable() => Pick::Term,
        // the bare console: no tmux to ask, and the framebuffer is all there is. a client that is a terminal
        // emulator has none to draw into (its pictures would land under another program's screen)
        (None, Some(_)) if console != Some(false) => Pick::Fb,
        _ => Pick::Text,
    }
}

/// ask the backend that draws now for this picture (idempotent: one already built or on its way is a no-op).
pub(crate) fn request(store: &mut Option<EmoteStore>, fb: &Option<FbEmotes>, key: &str) {
    match (pick(store, fb), store, fb) {
        (Pick::Term, Some(s), _) => s.request(key),
        (Pick::Fb, _, Some(f)) => f.request(key),
        _ => {}
    }
}

/// the framebuffer was opened after the app started: the screen needs its clear on the way out too.
static FB_OPENED_LATE: AtomicBool = AtomicBool::new(false);

pub(crate) fn fb_opened_late() -> bool {
    FB_OPENED_LATE.load(Ordering::Relaxed)
}

/// the client moved: build the backend it needs if the app has none, once for this move. true when one was built
/// (the caller asks for the pictures again and draws everything). a failed try is not repeated until the client moves
/// again: opening the framebuffer and probing a terminal fork tmux and open devices, not a thing for every frame.
pub(crate) fn follow(app: &mut App, tried: &mut Option<u32>) -> bool {
    follow_with(app, tried, EmoteStore::new, || {
        let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
        FbEmotes::open(cols, rows)
    })
}

/// [`follow`] with the two builders given (a test has no terminal to probe and no framebuffer to open).
pub(crate) fn follow_with(
    app: &mut App,
    tried: &mut Option<u32>,
    new_store: impl FnOnce() -> Option<EmoteStore>,
    open_fb: impl FnOnce() -> Option<FbEmotes>,
) -> bool {
    // outside tmux the screen is what it was at the start, and tmux not asked yet says nothing
    let Some(console) = crate::tmuxenv::console_now() else {
        return false;
    };
    let missing = if console {
        app.fb.is_none()
    } else {
        app.store.is_none()
    };
    let epoch = crate::tmuxenv::epoch();
    if !missing || *tried == Some(epoch) {
        return false;
    }
    *tried = Some(epoch);
    if console {
        app.fb = open_fb();
        let built = app.fb.is_some();
        FB_OPENED_LATE.fetch_or(built, Ordering::Relaxed);
        built
    } else {
        app.store = new_store();
        app.store.is_some()
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "backends_tests.rs"]
mod tests;
