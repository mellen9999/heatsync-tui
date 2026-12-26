//! the pictures a tab press will show, asked of the loaders before the press, so the press finds them built:
//!  - the draft's own pictures, and the finds the open walk reaches next (`draft_loads`)
//!  - when the emote search's answer lands, the first five of its finds for that word (`finds`)
//!
//! a key asks for nothing here: tab reads the list when pressed, and a picture not yet loaded holds its place.
//!
//! and the loop's side of it: `wake` is what every pass does with loads and answers, `draws` and `poll_wait`
//! say when the screen is drawn and how long the loop waits.

use std::time::Duration;

use heatsync_core::emote::EmoteSet;

use crate::app::{App, InputMode};
use crate::feed::request_stacks;
use crate::{boxpics, found};

/// ask the loaders for what the box draws: the draft's own pictures (idempotent per key: a picture
/// already cached or on its way costs a hash lookup), and the finds the next tabs will show.
pub(crate) fn draft_loads(app: &mut App) {
    // composer preview: load images for emotes in the draft as it's typed
    if app.mode == InputMode::Insert && !app.channels.is_empty() {
        let text = app.line.text();
        let focus = app.focus;
        let refs = boxpics::refs(app, &text);
        let App {
            store, fb, emotes, ..
        } = app;
        request_stacks(
            store,
            fb,
            &emotes[focus],
            &refs,
            &text,
            false,
            Default::default(),
        );
    }
    // the finds the next tabs will show load before the press (found::ahead)
    if let Some((set, words)) = found::ahead(app) {
        let App { store, fb, .. } = app;
        request_stacks(store, fb, &set, &set, &words, false, Default::default());
    }
}

/// one pass of the loop's loads: the search's answers, the pictures that finished, then what the box
/// needs next. `(a picture finished, an answer changed the box)`
pub(crate) fn wake(app: &mut App) -> (bool, bool) {
    let changed = found::pump(app);
    let now = std::time::Instant::now();
    found::warm_tick(app, now);
    crate::emotewarm::pass(app, now);
    let loaded = crate::feed::pump_loads(app);
    draft_loads(app);
    (loaded, changed)
}

/// does this pass draw: something the box or its walk shows changed, or a picture finished. a finished picture
/// is drawn on the pass that took it (the loop looks every 50ms, 10ms while the box waits), not on the next 200ms
/// tick: a static picture has no animation to wake a draw, so before this it showed as its name until the tick.
pub(crate) fn redraw(changed: bool, loaded: bool) -> bool {
    changed || loaded
}

/// how long the loop may wait for a key: closely while the box is open and a picture, an answer or the rest
/// in typing is on its way (`sched::HOT`), else as ever.
pub(crate) fn poll_wait(app: &App) -> Duration {
    let out = app.store.as_ref().is_some_and(|s| s.loading()) || app.found.asking();
    if app.mode == InputMode::Insert && out {
        crate::sched::HOT
    } else {
        crate::sched::POLL
    }
}

/// the first five finds the search holds for the word under the caret, loading: as soon as its answer lands
/// and as the word changes, so the first tab onto one finds it drawn.
pub(crate) fn finds(app: &mut App) {
    if app.mode != InputMode::Insert {
        return;
    }
    for e in found::first_finds(app) {
        let one = EmoteSet::from_list([e.clone()]);
        let App { store, fb, .. } = app;
        request_stacks(store, fb, &one, &one, &e.name, false, Default::default());
    }
}
