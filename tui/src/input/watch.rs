//! `/watch` and `p`: play the open tab's live stream. the page is the one the desktop app plays (twitch,
//! kick, or the youtube stream the tab holds). on the linux console it is drawn in full colour at the top
//! of the chat, straight to the framebuffer like an emote; `p` or esc stops it. on a desktop it is an mpv
//! window. anywhere else nothing plays and the status line says why.

use crate::app::App;
use crate::player::{Place, Went};
use heatsync_core::i18n::{tr, trf};

/// stop the console video, if one plays. true when one did.
pub(super) fn stop(app: &mut App) -> bool {
    let on = app.fb.as_ref().is_some_and(|f| f.video_on());
    if on {
        if let Some(fb) = &app.fb {
            fb.video_stop();
        }
    }
    on
}

pub(super) fn run(app: &mut App) {
    // the same key that started it stops it
    if stop(app) {
        app.status = None;
        return;
    }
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
    // the console's own video only where the client shown is the console
    let on_console = matches!(
        crate::draw::emote_mode(app),
        crate::layout::EmoteMode::Fb(_)
    );
    let place = crate::player::place(on_console, crate::openurl::session_ok());
    app.status = Some(match place {
        Place::Console => console(app, &url),
        Place::Window => match crate::player::watch(&url, &app.open_tx) {
            Went::Window => trf("input.status_playing", &[("host", &host)]),
            Went::NoDesktop => tr("input.status_watch_nodesktop").into(),
            Went::NoPlayer => tr("slash.watch_needs_player").into(),
        },
        Place::Nowhere => tr("input.status_watch_nodesktop").into(),
    });
}

/// start the console video: it needs https, yt-dlp (a live page is a page) and libmpv.
fn console(app: &App, url: &str) -> String {
    let https = url::Url::parse(url).is_ok_and(|u| u.scheme() == "https");
    if !https || !crate::player::ytdl_here() {
        return tr("slash.watch_needs_player").into();
    }
    let Some(fb) = &app.fb else {
        return tr("input.status_watch_nodesktop").into();
    };
    match fb.video_open(url) {
        Ok(()) => tr("input.status_video_on").into(),
        Err(crate::emote::fb::VideoErr::NoLib) => tr("slash.watch_needs_player").into(),
        Err(crate::emote::fb::VideoErr::Failed) => tr("input.watch_failed").into(),
    }
}
