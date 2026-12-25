//! the pictures a tab press will show, asked of the loaders before the press, so the press finds them built:
//!  - the draft's own pictures, and the finds the open walk reaches next (`draft_loads`)
//!  - on every key that changes the word under the caret, the first five of the room's emotes tab would
//!    offer for it (`room`: the same walk, in the same order, through the same loader the box draws from)
//!  - when the emote search's answer lands, the first five of its finds for that word (`finds`)
//!
//! and the loop's side of it: `wake` is what every pass does with loads and answers, `draws` and `poll_wait`
//! say when the screen is drawn and how long the loop waits.

use std::time::Duration;

use heatsync_core::complete::word_at;
use heatsync_core::edit;
use heatsync_core::emote::{Emote, EmoteSet};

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
    found::warm_tick(app, std::time::Instant::now());
    let loaded = crate::feed::pump_loads(app);
    draft_loads(app);
    (loaded, changed)
}

/// is a picture that finished drawn at once? while the box is being typed in, yes: it is the picture a tab
/// is waiting on. elsewhere it waits for the tick as ever (a joined channel loads dozens, and each need not
/// be a frame).
pub(crate) fn draws(app: &App, loaded: bool) -> bool {
    loaded && app.mode == InputMode::Insert
}

/// does this pass draw: something the box or its walk shows changed, or a picture finished that is drawn at once.
pub(crate) fn redraw(app: &App, changed: bool, loaded: bool) -> bool {
    changed || draws(app, loaded)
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

/// a key went into the box: when the word under the caret changed, the pictures of the first five emotes tab
/// would offer for it are asked of the loader, and of the finds the search already holds for it.
pub(crate) fn on_key(app: &mut App) {
    let typing = app.mode == InputMode::Insert
        && app.line.mode() == edit::Mode::Insert
        && app.completion.is_none()
        && app.tab_pick.is_none();
    let word = typing
        .then(|| word_at(&app.line.text(), app.line.cursor()))
        .flatten()
        .map(|(_, w)| (app.focus, w));
    if app.found.room_word == word {
        return;
    }
    app.found.room_word = word;
    if app.found.room_word.is_some() {
        room(app);
        finds(app);
    }
}

/// the first five names tab would step onto among what is here, loading. a name the room holds back (a taken-down
/// pick, a blocked emote) or that is no emote (a chatter, an emoji) is no picture and is passed.
fn room(app: &mut App) {
    let Some(walk) = crate::input::local_walk(app) else {
        return;
    };
    let names: Vec<(String, Option<Emote>)> = walk
        .items()
        .iter()
        .take(found::AHEAD)
        .enumerate()
        .map(|(i, n)| (n.clone(), walk.alt_at(i).cloned()))
        .collect();
    let App {
        store,
        fb,
        emotes,
        focus,
        ..
    } = app;
    let Some(set) = emotes.get(*focus) else {
        return;
    };
    let none = EmoteSet::new();
    for (name, alt) in names {
        match alt {
            // the season's picture of the name: it is the pick, so it is the one the box draws
            Some(e) => {
                let one = EmoteSet::from_list([e]);
                request_stacks(store, fb, &one, &one, &name, false, Default::default());
            }
            None if set.get(&name).is_some() => {
                request_stacks(store, fb, set, &none, &name, false, Default::default());
            }
            None => {}
        }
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
