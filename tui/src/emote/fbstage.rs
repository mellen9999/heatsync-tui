//! when the console tier may paint, and when it should tidy up. pure state, no
//! io and no clock of its own, so every rule here is testable.
//!
//! while no placement has moved for a while, one frame is drawn with the
//! reserved cells as plain NBSP, so the terminal's own model (tmux's copy mode,
//! the console's unblank) holds blanks and not old text fragments from under
//! the skipped cells. the emotes are repainted right after it.

use std::time::{Duration, Instant};

/// placements allowed to skip their cells per frame — paints are pwrites of a
/// few KB, so this only bounds a pathological frame.
pub const DRAW_BUDGET: usize = 256;
/// how long the layout must hold still before the tidy-up frame.
pub const SETTLE_AFTER: Duration = Duration::from_millis(1500);

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Edge {
    Same,
    Shown,
    Hidden,
}

pub struct Stage {
    pub visible: bool,
    /// repaint every placement next paint, whatever we remember of the screen.
    force: bool,
    /// this frame writes plain NBSP and the pixels go on AFTER the text.
    settling: bool,
    settled: bool,
    /// a clear just wiped the model: the next layout starts clean, not stale.
    fresh: bool,
    placed: bool,
    sig: u64,
    moved_at: Instant,
    burst: bool,
    budget: usize,
}

impl Stage {
    pub fn new(now: Instant) -> Stage {
        Stage {
            visible: false,
            force: false,
            settling: false,
            settled: true,
            fresh: false,
            placed: false,
            sig: 0,
            moved_at: now,
            burst: false,
            budget: DRAW_BUDGET,
        }
    }

    /// feed it the latest answer to "is the console showing us?".
    pub fn read(&mut self, visible: bool) -> Edge {
        let edge = match (self.visible, visible) {
            (false, true) => {
                self.force = true;
                self.burst = true;
                self.fresh = true;
                Edge::Shown
            }
            (true, false) => {
                self.settling = false;
                Edge::Hidden
            }
            _ => Edge::Same,
        };
        self.visible = visible;
        edge
    }

    /// repaint everything next paint (the pane moved, the screen was cleared).
    pub fn force_repaint(&mut self) {
        self.force = true;
        self.fresh = true;
    }

    pub fn frame_start(&mut self) {
        self.budget = DRAW_BUDGET;
    }

    /// may this placement skip its cells (and so be painted) this frame?
    pub fn admit(&mut self, ready: bool) -> bool {
        super::fbcells::admit(self.visible, ready, &mut self.budget)
    }

    /// the finished frame's placements, as a hash of where each one sits. an
    /// animation tick leaves it alone; a scroll, a new line, a resize change it.
    pub fn note_layout(&mut self, sig: u64, placed: usize, now: Instant) {
        self.placed = placed > 0;
        if self.fresh {
            self.fresh = false;
            self.sig = sig;
            self.moved_at = now;
            self.settled = true;
        } else if sig != self.sig {
            self.sig = sig;
            self.moved_at = now;
            self.settled = false;
        }
    }

    /// true once, when the layout has held still long enough to tidy up.
    pub fn settle_due(&mut self, now: Instant) -> bool {
        let due = self.visible
            && self.placed
            && !self.settled
            && !self.settling
            && now.saturating_duration_since(self.moved_at) >= SETTLE_AFTER;
        if due {
            self.settling = true;
        }
        due
    }

    pub fn settling(&self) -> bool {
        self.settling
    }

    /// whether this paint repaints everything; consumes the request.
    pub fn take_force(&mut self) -> bool {
        std::mem::take(&mut self.force) || self.settling
    }

    /// a paint finished: a tidy-up frame is over and earns a close watch.
    pub fn painted(&mut self) {
        if self.settling {
            self.settling = false;
            self.settled = true;
            self.burst = true;
        }
    }

    /// true once after a shown or settle frame: watch the pixels closely now.
    pub fn take_burst(&mut self) -> bool {
        std::mem::take(&mut self.burst)
    }

    /// ms until the soonest flip → how long the loop may sleep. hidden panes
    /// schedule nothing: an animation nobody can see must not wake the loop.
    pub fn flip_in(&self, soonest_ms: u64) -> Option<Duration> {
        (self.visible && soonest_ms != u64::MAX).then(|| Duration::from_millis(soonest_ms.max(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, t0: Instant) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn hidden_admits_nothing_and_schedules_no_wake() {
        let t0 = Instant::now();
        let mut s = Stage::new(t0);
        assert!(!s.admit(true));
        assert_eq!(s.flip_in(40), None);
        s.read(true);
        assert!(s.admit(true));
        assert_eq!(s.flip_in(40), Some(Duration::from_millis(40)));
        assert_eq!(s.flip_in(u64::MAX), None);
        s.read(false);
        assert!(!s.admit(true));
        assert_eq!(s.flip_in(40), None);
    }

    #[test]
    fn showing_and_hiding_are_reported_once() {
        let mut s = Stage::new(Instant::now());
        assert_eq!(s.read(false), Edge::Same);
        assert_eq!(s.read(true), Edge::Shown);
        assert_eq!(s.read(true), Edge::Same);
        assert_eq!(s.read(false), Edge::Hidden);
    }

    #[test]
    fn coming_back_repaints_everything_and_watches_closely() {
        let mut s = Stage::new(Instant::now());
        s.read(true);
        assert!(s.take_force());
        assert!(!s.take_force());
        assert!(s.take_burst());
        assert!(!s.take_burst());
    }

    #[test]
    fn the_budget_is_spent_at_admit_and_refilled_each_frame() {
        let mut s = Stage::new(Instant::now());
        s.read(true);
        for _ in 0..DRAW_BUDGET {
            assert!(s.admit(true));
        }
        assert!(!s.admit(true));
        s.frame_start();
        assert!(s.admit(true));
    }

    #[test]
    fn settle_fires_once_after_the_layout_holds_still() {
        let t0 = Instant::now();
        let mut s = Stage::new(t0);
        s.read(true);
        s.note_layout(1, 3, t0); // the shown frame: clean, nothing to tidy
        assert!(!s.settle_due(at(5000, t0)));
        s.note_layout(2, 3, at(100, t0)); // a line arrived
        assert!(!s.settle_due(at(1000, t0)));
        assert!(s.settle_due(at(1700, t0)));
        assert!(s.settling());
        assert!(s.take_force());
        s.painted();
        assert!(!s.settling());
        assert!(s.take_burst());
        assert!(!s.settle_due(at(9000, t0)));
    }

    #[test]
    fn animation_ticks_neither_postpone_nor_repeat_the_settle() {
        let t0 = Instant::now();
        let mut s = Stage::new(t0);
        s.read(true);
        s.note_layout(1, 2, t0);
        s.note_layout(2, 2, at(100, t0));
        // an animation redraws the same layout every 50 ms
        for k in 1..=40 {
            s.note_layout(2, 2, at(100 + k * 50, t0));
        }
        assert!(s.settle_due(at(2100, t0)));
        s.painted();
        for k in 1..=200 {
            s.note_layout(2, 2, at(2100 + k * 50, t0));
            assert!(!s.settle_due(at(2100 + k * 50, t0)));
        }
    }

    #[test]
    fn a_scroll_restarts_the_wait() {
        let t0 = Instant::now();
        let mut s = Stage::new(t0);
        s.read(true);
        s.note_layout(1, 2, t0);
        s.note_layout(2, 2, at(100, t0));
        s.note_layout(3, 2, at(1400, t0));
        assert!(!s.settle_due(at(2000, t0)));
        assert!(s.settle_due(at(2950, t0)));
    }

    #[test]
    fn no_placements_means_nothing_to_settle_and_hidden_never_settles() {
        let t0 = Instant::now();
        let mut s = Stage::new(t0);
        s.read(true);
        s.note_layout(1, 2, t0);
        s.note_layout(2, 0, at(10, t0));
        assert!(!s.settle_due(at(5000, t0)));
        s.note_layout(3, 1, at(20, t0));
        s.read(false);
        assert!(!s.settle_due(at(9000, t0)));
    }
}
