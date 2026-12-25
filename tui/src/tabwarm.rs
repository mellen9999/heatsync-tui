//! the pictures a tab press will show, asked of the loaders before the press.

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
