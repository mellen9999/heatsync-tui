//! `/color` and `/clip` (and `C` on a user card): things the person's own twitch account does, not a mod room's. they
//! need the heatsync login with the chat tick (the server says so when it is missing) and a linked
//! twitch; neither needs a moderator tick.

use super::words::refusal;
use crate::app::{App, Feed};
use crate::hsauth::{self, Client, Outcome};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::modpanel::Cmd;
use serde_json::{json, Value};

impl Client {
    /// `PUT /api/cli/chat/color`.
    fn set_color(&self, color: &str) -> Result<(), String> {
        let body = json!({"color": color});
        match self.call("PUT", "/api/cli/chat/color", Some(body))? {
            (st, _) if (200..300).contains(&st) => Ok(()),
            (st, v) => Err(refusal(st, &v, self.base())),
        }
    }

    /// `POST /api/cli/twitch/clip`: the link of the clip that was made.
    fn make_clip(&self, chan: &str) -> Result<String, String> {
        let body = json!({"channel": chan});
        match self.call("POST", "/api/cli/twitch/clip", Some(body))? {
            (st, v) if (200..300).contains(&st) => v
                .get("clip_url")
                .and_then(Value::as_str)
                .map(heatsync_core::sanitize::clean)
                .filter(|u| u.starts_with("https://"))
                .ok_or_else(|| tr("hsauth.err_odd_answer").to_string()),
            (st, v) => Err(refusal(st, &v, self.base())),
        }
    }
}

pub(super) fn run(app: &mut App, cmd: Cmd) {
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("panel.demo_account").into());
        return;
    }
    let Some(client) = app.hs.clone() else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let (platform, name) = (ch.platform, ch.name.clone());
    match cmd {
        Cmd::Color(color) => {
            app.line.accept();
            app.status = Some(tr("input.status_working").into());
            hsauth::spawn_note(
                &client.clone(),
                app.hs_tx.clone(),
                platform,
                name,
                move || match client.set_color(&color) {
                    Ok(()) => Outcome {
                        ok: true,
                        text: trf("panel.color_set", &[("color", &color)]),
                    },
                    Err(text) => Outcome { ok: false, text },
                },
            );
        }
        Cmd::Clip => {
            // the tab's twitch channel, whichever leg is lead: a clip is twitch's alone
            let Some(login) = crate::prednet::login_of(ch) else {
                app.status = Some(tr("panel.clip_twitch_only").into());
                return;
            };
            app.line.accept();
            clip(app, client, (platform, name), login);
        }
        _ => {}
    }
}

/// `C` on a user card: a clip of the twitch room the card's line was said in (else the tab's twitch
/// channel), made and copied as `/clip` makes one; the card stays up.
pub(crate) fn card_clip(app: &mut App) {
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("panel.demo_account").into());
        return;
    }
    let Some(client) = app.hs.clone() else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let login = match app.card.as_ref().and_then(|c| c.room.clone()) {
        Some((heatsync_core::Platform::Twitch, room)) => Some(room.to_lowercase()),
        _ => crate::prednet::login_of(ch),
    };
    let Some(login) = login else {
        app.status = Some(tr("panel.clip_twitch_only").into());
        return;
    };
    let tab = (ch.platform, ch.name.clone());
    clip(app, client, tab, login);
}

/// make the clip on its own thread; [`drain`] says where its link went, in the tab it was asked from.
fn clip(app: &mut App, client: Client, tab: (heatsync_core::Platform, String), login: String) {
    app.status = Some(tr("panel.clipping").into());
    let tx = app.panel.clips.0.clone();
    std::thread::spawn(move || {
        let made = client.make_clip(&login);
        let _ = tx.send(super::state::Clipped {
            platform: tab.0,
            chan: tab.1,
            made,
        });
    });
}

/// a clip that was made lands: its link goes to the clipboard and into the tab, or why not.
/// copying happens here, on the screen's thread, as every other copy does.
pub(super) fn drain(app: &mut App) -> bool {
    let mut changed = false;
    while let Ok(c) = app.panel.clips.1.try_recv() {
        changed = true;
        let text = match c.made {
            Ok(url) => {
                // the tests never touch the real clipboard
                let copied = if cfg!(test) {
                    Ok("test")
                } else {
                    crate::copyto::clip(&url)
                };
                match copied {
                    Ok(via) => crate::copyto::said(via, trf("panel.clip_copied", &[("url", &url)])),
                    Err(_) => trf("panel.clip_made", &[("url", &url)]),
                }
            }
            Err(why) => why,
        };
        if let Some(ch) = app
            .channels
            .iter_mut()
            .find(|ch| ch.matches(c.platform, &c.chan))
        {
            ch.system(crate::feed::note_row(c.platform, &text));
        }
        app.status = Some(text);
    }
    changed
}
