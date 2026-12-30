//! the clock a name paint moves by, and when the screen needs another frame for it.
//!
//! a frame asks one instant ([`begin_frame`]): every painted name in it is drawn at that instant, so they
//! all show the same frame, whatever order they are drawn in. the instant is held to a step
//! ([`STEP_MS`], 8 a second) so a cut of a name (`paintruns`) is the same for a whole step and is made
//! once. a name that moves says so as it is drawn ([`touch`]); when a finished frame holds none, no frame
//! is asked for, and the loop sleeps as it did before paints moved. nothing here reads the network, and
//! nothing runs on a keystroke: the loop asks for a frame only after every waiting key was handled.
//!
//! off (`animate_paints=off`, or the emotes held still: the desktop app freezes both together; the
//! extension's `animatePaints=never` is the same switch) the
//! instant is 0, the scene at its rest, and no frame is ever asked for.

use std::cell::Cell;
use std::time::Duration;

/// a paint's frame, in milliseconds: 8 a second. the cut of a name is made once per step.
pub(crate) const STEP_MS: u64 = 125;

/// while the composer is in use (the scheduler's typing hold) a redraw that is not the paints' own keeps the
/// step it had: it reads the cuts already made and does no paint work, so typing costs the same with moving
/// names on screen as with still ones. nothing asks for the paints' own frame meanwhile (`sched::moving_ok`),
/// and the first redraw once the keys have stopped moves the step on.
pub(crate) const KEY_HOLD_MS: u64 = crate::sched::TYPING_HOLD.as_millis() as u64;

// the person's own switch (`animate_paints=off`). a test holds its own, so one test's switch never stops
// another's paint.
#[cfg(not(test))]
static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    static OFF: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, Default)]
struct Frame {
    /// the frame's instant, a whole step (unix milliseconds), or 0 when paints are held still.
    at: u64,
    /// a moving paint was drawn in the frame being drawn.
    seen: bool,
    /// the last finished frame held a moving paint.
    moving: bool,
    /// when the last key was pressed (unix milliseconds), 0 = never.
    key: u64,
    /// the terminal draws pictures that a written cell wipes (see [`follow_tier`]).
    pics: bool,
}

thread_local! {
    static FRAME: Cell<Frame> = const { Cell::new(Frame { at: 0, seen: false, moving: false, key: 0, pics: false }) };
}

/// the person turned paint motion off (`animate_paints=off`).
pub(crate) fn off() -> bool {
    #[cfg(not(test))]
    return OFF.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    return OFF.with(Cell::get);
}

pub(crate) fn set_off(on: bool) {
    #[cfg(not(test))]
    OFF.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    OFF.with(|s| s.set(on));
}

/// paints stand still: their own switch is off, the emotes are held still too, or the terminal cannot move a
/// name without redrawing the pictures beside it (see [`follow_tier`]).
pub(crate) fn still() -> bool {
    off() || crate::emote::switch::still() || FRAME.with(|f| f.get().pics)
}

/// what the terminal drawing now does with a written cell, said before every frame (the client tmux shows can
/// change between two). where tmux keeps the sixel itself, it ends a frame by drawing every row the frame wrote
/// again from its own grid, and the outer terminal loses the pixels of every picture on those rows: a name that
/// changes colour 8 times a second makes each emote and badge on its row flash 8 times a second. there the
/// names stay at their rest colours. everywhere else a paint frame writes the name's own cells and nothing
/// else (the pictures are written once, until their own cells change).
pub(crate) fn follow_tier(pictures_wiped_by_a_written_row: bool) {
    FRAME.with(|f| {
        f.set(Frame {
            pics: pictures_wiped_by_a_written_row,
            ..f.get()
        })
    });
}

/// a key was pressed.
pub(crate) fn note_key() {
    note_key_at(crate::clock::now_ms().max(0) as u64);
}

pub(crate) fn note_key_at(ms: u64) {
    FRAME.with(|f| f.set(Frame { key: ms, ..f.get() }));
}

/// a frame starts: every name in it is drawn at this instant. `paint_only` = nothing but the paints' own
/// step asked for it; any other frame right after a key keeps the step it had (see [`KEY_HOLD_MS`]).
pub(crate) fn begin_frame(paint_only: bool) {
    begin_at(crate::clock::now_ms().max(0) as u64, paint_only);
}

/// a frame that moves the step on.
#[cfg(test)]
pub(crate) fn begin_frame_at(ms: u64) {
    begin_at(ms, true);
}

pub(crate) fn begin_at(ms: u64, paint_only: bool) {
    let f = FRAME.with(Cell::get);
    let held = !paint_only && f.at != 0 && ms.saturating_sub(f.key) < KEY_HOLD_MS && f.key != 0;
    let at = if still() {
        0
    } else if held {
        f.at
    } else {
        ms - ms % STEP_MS
    };
    FRAME.with(|f| {
        f.set(Frame {
            at,
            seen: false,
            ..f.get()
        })
    });
}

/// the frame is drawn: whether another is wanted is whether it held a moving paint.
pub(crate) fn end_frame() {
    FRAME.with(|f| {
        let f0 = f.get();
        f.set(Frame {
            moving: f0.seen,
            ..f0
        });
    });
}

/// the instant the frame in hand is drawn at.
pub(crate) fn at() -> u64 {
    FRAME.with(|f| f.get().at)
}

/// a name that moves was drawn in this frame.
pub(crate) fn touch() {
    FRAME.with(|f| {
        f.set(Frame {
            seen: true,
            ..f.get()
        })
    });
}

/// has the paints' step moved on since the last frame, with a moving paint on screen to show it.
pub(crate) fn due() -> bool {
    let f = FRAME.with(Cell::get);
    if !f.moving || still() {
        return false;
    }
    let now = crate::clock::now_ms().max(0) as u64;
    now - now % STEP_MS != f.at
}

/// how long until the next frame the paints want, or `None` when none is wanted: nothing on screen moves,
/// or the paints are held still.
pub(crate) fn next_in() -> Option<Duration> {
    let f = FRAME.with(Cell::get);
    if !f.moving || still() {
        return None;
    }
    let now = crate::clock::now_ms().max(0) as u64;
    Some(Duration::from_millis(STEP_MS - now % STEP_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_holds_one_step_and_asks_for_the_next_only_if_something_moved() {
        begin_frame_at(1_000_123);
        assert_eq!(at(), 1_000_000);
        end_frame();
        assert_eq!(
            next_in(),
            None,
            "a frame with nothing moving asks for nothing"
        );
        begin_frame_at(2_000_000);
        touch();
        end_frame();
        assert!(next_in().is_some_and(|d| d <= Duration::from_millis(STEP_MS)));
        // a frame with the paint gone from the screen stops it
        begin_frame_at(2_000_125);
        end_frame();
        assert_eq!(next_in(), None);
    }

    #[test]
    fn a_redraw_a_key_asked_for_keeps_the_step_and_the_paints_own_frame_moves_it_on() {
        begin_frame_at(7_000_000);
        end_frame();
        note_key_at(7_000_050);
        begin_at(7_001_000, false);
        assert_eq!(at(), 7_000_000, "the key's redraw reads what the step made");
        begin_at(7_001_000, true);
        assert_eq!(at(), 7_001_000, "the paints' own frame goes on");
        note_key_at(7_001_100);
        begin_at(7_003_000, false);
        assert_eq!(at(), 7_003_000, "the keys stopped: any redraw goes on");
        note_key_at(0);
    }

    #[test]
    fn held_still_paints_ask_for_nothing_and_draw_the_rest_frame() {
        begin_frame_at(5_000_000);
        touch();
        end_frame();
        assert!(next_in().is_some());
        set_off(true);
        assert_eq!(next_in(), None);
        begin_frame_at(5_000_000);
        assert_eq!(at(), 0, "held still: the scene at its rest");
        set_off(false);
        // the emotes held still hold the paints too, as the desktop app does
        crate::emote::switch::set_still(true);
        assert!(still());
        crate::emote::switch::set_still(false);
    }
}
