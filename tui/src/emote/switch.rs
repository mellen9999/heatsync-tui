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
