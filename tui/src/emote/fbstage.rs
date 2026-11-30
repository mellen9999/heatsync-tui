//! when the console tier may paint. pure state, no io and no clock, so every rule
//! here is testable. nothing is ever rewritten at rest: pixels are painted when a
//! placement appears, moves or flips, and again only when a fresh answer to "is
//! the console showing us?" finds them gone.

use std::time::Duration;

/// placements allowed to skip their cells per frame — paints are pwrites of a
/// few KB, so this only bounds a pathological frame.
pub const DRAW_BUDGET: usize = 256;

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
    burst: bool,
    /// we went hidden because the pane entered a tmux mode (copy mode): its
    /// snapshot was taken from a model that holds stale text under our cells.
    resync: bool,
    budget: usize,
}

impl Default for Stage {
    fn default() -> Stage {
        Stage {
            visible: false,
            force: false,
            burst: false,
            resync: false,
            budget: DRAW_BUDGET,
        }
    }
}

impl Stage {
    /// feed it the latest answer to "is the console showing us?". `in_mode` says
    /// the answer was no because the pane is in a tmux mode.
    pub fn read(&mut self, visible: bool, in_mode: bool) -> Edge {
        let edge = match (self.visible, visible) {
            (false, true) => {
                self.force = true;
                self.burst = true;
                Edge::Shown
            }
            (true, false) => {
                self.resync = in_mode;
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
    }

    pub fn frame_start(&mut self) {
        self.budget = DRAW_BUDGET;
    }

    /// may this placement skip its cells (and so be painted) this frame?
    pub fn admit(&mut self, ready: bool) -> bool {
        super::fbcells::admit(self.visible, ready, &mut self.budget)
    }

    /// whether this paint repaints everything; consumes the request.
    pub fn take_force(&mut self) -> bool {
        std::mem::take(&mut self.force)
    }

    /// true once after a shown frame: watch the pixels closely now.
    pub fn take_burst(&mut self) -> bool {
        std::mem::take(&mut self.burst)
    }

    /// true once, on the edge into a tmux mode: ask tmux to rebuild the mode's
    /// snapshot from the pane, now that our plain redraw has reached it.
    pub fn take_resync(&mut self) -> bool {
        std::mem::take(&mut self.resync)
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

    #[test]
    fn hidden_admits_nothing_and_schedules_no_wake() {
        let mut s = Stage::default();
        assert!(!s.admit(true));
        assert_eq!(s.flip_in(40), None);
        s.read(true, false);
        assert!(s.admit(true));
        assert_eq!(s.flip_in(40), Some(Duration::from_millis(40)));
        assert_eq!(s.flip_in(u64::MAX), None);
        s.read(false, false);
        assert!(!s.admit(true));
        assert_eq!(s.flip_in(40), None);
    }

    #[test]
    fn showing_and_hiding_are_reported_once() {
        let mut s = Stage::default();
        assert_eq!(s.read(false, false), Edge::Same);
        assert_eq!(s.read(true, false), Edge::Shown);
        assert_eq!(s.read(true, false), Edge::Same);
        assert_eq!(s.read(false, false), Edge::Hidden);
    }

    #[test]
    fn coming_back_repaints_everything_and_watches_closely() {
        let mut s = Stage::default();
        s.read(true, false);
        assert!(s.take_force());
        assert!(!s.take_force());
        assert!(s.take_burst());
        assert!(!s.take_burst());
    }

    #[test]
    fn the_budget_is_spent_at_admit_and_refilled_each_frame() {
        let mut s = Stage::default();
        s.read(true, false);
        for _ in 0..DRAW_BUDGET {
            assert!(s.admit(true));
        }
        assert!(!s.admit(true));
        s.frame_start();
        assert!(s.admit(true));
    }

    #[test]
    fn the_copy_mode_resync_fires_once_on_the_mode_edge() {
        let mut s = Stage::default();
        s.read(true, false);
        assert_eq!(s.read(false, true), Edge::Hidden);
        assert!(s.take_resync());
        assert!(!s.take_resync());
        // already hidden: more answers, even still in the mode, never re-fire
        assert_eq!(s.read(false, true), Edge::Same);
        assert!(!s.take_resync());
    }

    #[test]
    fn a_tab_switch_never_resyncs() {
        let mut s = Stage::default();
        s.read(true, false);
        assert_eq!(s.read(false, false), Edge::Hidden);
        assert!(!s.take_resync());
        // coming back and leaving again by tab still doesn't
        s.read(true, false);
        s.read(false, false);
        assert!(!s.take_resync());
    }

    #[test]
    fn leaving_the_mode_and_entering_it_again_fires_again() {
        let mut s = Stage::default();
        s.read(true, false);
        s.read(false, true);
        assert!(s.take_resync());
        s.read(true, false);
        s.read(false, true);
        assert!(s.take_resync());
    }
}
