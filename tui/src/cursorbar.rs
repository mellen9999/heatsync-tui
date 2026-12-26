//! the box's cursor while you type: a thin bar between the letters, as in the desktop app, where vi's
//! normal mode keeps the block on a letter. the terminal's own cursor does it (`CSI 6 SP q`, a steady bar):
//! a terminal that does not know the code keeps whatever cursor it has, still where the next letter goes.
//! the linux console has no such shape, so it keeps the drawn block. given back (`CSI 0 SP q`) with the rest
//! of the terminal's state, on a normal exit, a suspend and a panic.

use crate::layout::EmoteMode;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) const BAR: &str = "\x1b[6 q";
pub(crate) const RESET: &str = "\x1b[0 q";

/// the bar was asked for (and not given back yet).
static ASKED: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// ask the terminal for the bar cursor, unless the screen is the console.
pub(crate) fn on() {
    use std::io::Write;
    if crate::zebra::console_now() {
        return;
    }
    let mut o = std::io::stdout();
    let _ = o.write_all(BAR.as_bytes());
    let _ = o.flush();
    ASKED.store(true, Ordering::SeqCst);
}

/// the cursor shape back to the terminal's own, if it was changed. safe to run twice.
pub(crate) fn release(o: &mut impl std::io::Write) {
    release_flag(&ASKED, o);
}

fn release_flag(asked: &AtomicBool, o: &mut impl std::io::Write) {
    if asked.swap(false, Ordering::SeqCst) {
        let _ = o.write_all(RESET.as_bytes());
    }
}

/// is the insert cursor the terminal's bar this frame? (the console draws its block in the cells.)
pub(crate) fn active(mode: EmoteMode) -> bool {
    #[cfg(test)]
    if let Some(v) = TEST.with(std::cell::Cell::get) {
        return v;
    }
    ASKED.load(Ordering::SeqCst) && !crate::zebra::console(mode)
}

/// tests: the bar cursor on or off on this thread, till the guard drops.
#[cfg(test)]
pub(crate) struct Pretend;

#[cfg(test)]
impl Pretend {
    pub(crate) fn bar(on: bool) -> Self {
        TEST.with(|t| t.set(Some(on)));
        Pretend
    }
}

#[cfg(test)]
impl Drop for Pretend {
    fn drop(&mut self) {
        TEST.with(|t| t.set(None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_is_given_back_only_when_it_was_asked_for_and_only_once() {
        let asked = AtomicBool::new(false);
        let mut o = Vec::new();
        release_flag(&asked, &mut o);
        assert!(o.is_empty());
        asked.store(true, Ordering::SeqCst);
        release_flag(&asked, &mut o);
        assert_eq!(o, RESET.as_bytes());
        o.clear();
        release_flag(&asked, &mut o);
        assert!(o.is_empty());
    }
}
