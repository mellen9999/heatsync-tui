//! `o` (the picker) and `/open <channel>`: look at a stream by adding it as a tab, the way the explicit
//! add does (it is focused and saved; `x` closes it). a tab that already covers the channel is just
//! selected. a token with a part that names nothing is refused whole, never half-opened.

use crate::app::App;
use crate::{bad_part, input, parse_tab};
use heatsync_core::i18n::trf;
use heatsync_core::Platform;

pub(crate) fn open(app: &mut App, tok: &str) {
    // every `+`-joined feed of the token (the config's `channels=` is read by config::parse_channels, which also checks it)
    let subs = parse_tab(tok);
    if subs.is_empty() || bad_part(tok).is_some() {
        app.status = Some(trf("open.bad", &[("name", tok.trim())]));
        return;
    }
    input::open_channel(app, tok);
}

/// a picker row: its spec opens it, unless a tab already holds the channel under one of `also` (its
/// other youtube names): that tab is selected.
pub(crate) fn open_row(app: &mut App, spec: &str, also: &[String]) {
    let held = app
        .channels
        .iter()
        .position(|c| also.iter().any(|n| c.matches(Platform::Youtube, n)));
    match held {
        Some(i) => {
            app.focus = i;
            crate::save_state(app);
        }
        None => open(app, spec),
    }
}

#[cfg(test)]
mod tests;
