//! one wheel notch is one tab. a terminal in the alternate screen turns each notch into Up/Down arrow
//! keys (alternate scroll), several per notch, all in one write. in the tab-switching mode every arrow
//! of such a burst would step a tab. an arrow that lands within `BURST` of the previous arrow is the same
//! notch's, so it is dropped: the first of the burst steps, the rest do nothing. a held arrow key repeats
//! slower than that (and a kitty-protocol repeat is never dropped), so the keyboard is untouched. with the
//! mouse on the terminal sends wheel events instead, and a high-resolution wheel sends several a notch:
//! the same filter takes them.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// the widest gap inside one notch's burst: its keys come from one write, a held key is 25ms or more apart.
pub(crate) const BURST: Duration = Duration::from_millis(20);

#[derive(Default)]
pub(crate) struct Notch {
    last: Option<(Instant, KeyCode)>,
}

impl Notch {
    /// is this key the rest of a notch already counted? only a bare Up/Down press while `tabs` (the keys
    /// step tabs) can be; the time of every such arrow is kept, so a burst of any length is one step.
    pub(crate) fn rest_of_burst(&mut self, k: &KeyEvent, tabs: bool, now: Instant) -> bool {
        let arrow = matches!(k.code, KeyCode::Up | KeyCode::Down)
            && k.modifiers == KeyModifiers::NONE
            && k.kind == KeyEventKind::Press;
        if !(tabs && arrow) {
            self.last = None;
            return false;
        }
        self.step(k.code, now)
    }

    /// a wheel event of the mouse on (`Up` for a turn away from you): the same burst filter.
    pub(crate) fn rest_of_wheel(&mut self, up: bool, tabs: bool, now: Instant) -> bool {
        if !tabs {
            self.last = None;
            return false;
        }
        self.step(if up { KeyCode::Up } else { KeyCode::Down }, now)
    }

    fn step(&mut self, code: KeyCode, now: Instant) -> bool {
        let same = self
            .last
            .is_some_and(|(at, c)| c == code && now.saturating_duration_since(at) <= BURST);
        self.last = Some((now, code));
        same
    }
}
