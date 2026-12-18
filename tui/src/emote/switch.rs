//! the one switch for a terminal that draws pictures badly: `emotes=names` in the config file turns
//! every picture tier off (terminal graphics and the linux console's framebuffer), so each emote
//! stays a word on the line. read once at start; `diag` says when it is the reason.

use std::sync::atomic::{AtomicBool, Ordering};

static NAMES: AtomicBool = AtomicBool::new(false);

/// pictures are switched off by the person (`emotes=names`).
pub fn names_only() -> bool {
    NAMES.load(Ordering::Relaxed)
}

pub fn set_names(on: bool) {
    NAMES.store(on, Ordering::Relaxed);
}

// animated emotes stand still on their first frame (`animate_emotes=off`, the site's `animateEmotes`
// never). one switch for every picture tier: the frame clock (`pixels::frame_in`) reads it. a test
// holds its own, so one test's still never stops another's animation.
#[cfg(not(test))]
static STILL: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    static STILL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// animated emotes are held on their first frame.
pub fn still() -> bool {
    #[cfg(not(test))]
    return STILL.load(Ordering::Relaxed);
    #[cfg(test)]
    return STILL.with(|s| s.get());
}

pub fn set_still(on: bool) {
    #[cfg(not(test))]
    STILL.store(on, Ordering::Relaxed);
    #[cfg(test)]
    STILL.with(|s| s.set(on));
}
