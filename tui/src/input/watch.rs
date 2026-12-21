//! `/watch` and `p`: play the open tab's live stream. the page is the one the desktop app plays (twitch,
//! kick, or the youtube stream the tab holds); where it plays and with what is the player's to say
//! (`player::watch`): a window on a desktop, a tmux pane or the whole screen on a text screen.

use crate::app::App;
use crate::player::Went;
use heatsync_core::i18n::{tr, trf};

pub(super) fn run(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let Some(url) = app
        .live_tabs
        .watch_leg(ch)
        .and_then(|(p, n)| heatsync_core::chanurl::stream(p, n))
    else {
        app.status = Some(tr("slash.watch_needs_tab").into());
        return;
    };
    let host = url::Url::parse(&url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        })
        .unwrap_or_default();
    app.status = Some(match crate::player::watch(&url, &app.open_tx) {
        Went::Window => trf("input.status_playing", &[("host", &host)]),
        Went::Pane => tr("input.status_watch_pane").into(),
        // the screen is the video's while it plays; what is left to say is said when it ends
        Went::Screen => return,
        Went::No => tr("slash.watch_needs_player").into(),
    });
}
