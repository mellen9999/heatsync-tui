//! two switches that hold things back. `Q` / `/quiet`: this tab raises no bell, title flash or
//! notification for a ping (the row still lights and still lands in the mentions list), the site's and
//! the desktop app's tab mute. `S` / `/streamer`: streamer mode, for a terminal that is on stream —
//! whisper and dm words are held back where they are drawn, a ping makes no sound and a notification
//! never carries the words. this machine only, never synced. both are kept in the config.

use crate::app::App;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Channel, Message, Platform, TagKind};

/// the tab's name in the config: every source, `platform:channel` joined by `+`, lowercase, so two tabs
/// that share a channel are still two tabs. a virtual tab has none.
pub(crate) fn key_of(ch: &Channel) -> Option<String> {
    (!ch.kind.is_special()).then(|| {
        std::iter::once((ch.platform, ch.name.as_str()))
            .chain(ch.extra.iter().map(|(p, n)| (*p, n.as_str())))
            .map(|(p, n)| format!("{}:{}", p.id(), n.to_lowercase()))
            .collect::<Vec<_>>()
            .join("+")
    })
}

/// should a ping from `channel` stay quiet? only when a tab holds it and every tab that does is muted:
/// one loud tab keeps the channel loud, whichever tab the line happened to land in.
pub(crate) fn tab_quiet(app: &App, platform: Platform, channel: &str) -> bool {
    let mut any = false;
    for ch in app.channels.iter().filter(|c| c.matches(platform, channel)) {
        any = true;
        if !key_of(ch).is_some_and(|k| app.alerts.quiet.contains(&k)) {
            return false;
        }
    }
    any
}

/// a whisper or dm row: its words are the private part.
pub(crate) fn private(m: &Message) -> bool {
    m.tags
        .iter()
        .any(|t| matches!(t.kind, TagKind::Whisper | TagKind::Dm | TagKind::Group))
}

/// the row as streamer mode draws it: who and when stay, the words and pictures go.
pub(crate) fn held(m: &Message) -> Message {
    Message {
        text: tr("special.streamer_held").into(),
        emotes: None,
        reply_to: None,
        ..m.clone()
    }
}

fn said(app: &mut App, what: &str, on: bool) {
    let state = tr(if on {
        "input.state_on"
    } else {
        "input.state_off"
    });
    app.status = Some(trf(
        "input.status_switch",
        &[("what", what), ("state", state)],
    ));
}

/// `Q`: this tab's pings, muted or not.
pub(crate) fn toggle_tab(app: &mut App) {
    let Some(k) = app.channels.get(app.focus).and_then(key_of) else {
        // a virtual tab has no pings of its own: it stays as it was, and says so
        said(app, tr("slash.d_quiet"), false);
        return;
    };
    let on = if app.alerts.quiet.remove(&k) {
        false
    } else {
        app.alerts.quiet.insert(k)
    };
    said(app, tr("slash.d_quiet"), on);
    crate::save_state(app);
}

/// `S`: streamer mode, on or off.
pub(crate) fn toggle_streamer(app: &mut App) {
    app.alerts.streamer = !app.alerts.streamer;
    said(app, tr("input.streamer_label"), app.alerts.streamer);
    crate::save_state(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::Tag;

    fn line(user: &str, text: &str) -> Message {
        Message {
            platform: Platform::Twitch,
            user: user.into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            reply_to: None,
            id: None,
            gone: None,
            note: None,
            emotes: None,
            tags: Vec::new(),
            extra: Default::default(),
            uid: None,
            heat: 0.0,
        }
    }

    fn app_with(tabs: &[(Platform, &str)]) -> App {
        let mut a = crate::special::tests::app();
        a.channels = tabs.iter().map(|(p, n)| Channel::new(n, *p, 100)).collect();
        a
    }

    #[test]
    fn a_tab_is_quiet_only_when_every_tab_holding_the_channel_is() {
        let mut a = app_with(&[(Platform::Twitch, "amy"), (Platform::Twitch, "bob")]);
        assert!(!tab_quiet(&a, Platform::Twitch, "amy"));
        a.focus = 0;
        toggle_tab(&mut a);
        assert!(a.alerts.quiet.contains("twitch:amy"));
        assert_eq!(
            key_of(&{
                let mut c = Channel::new("Amy", Platform::Twitch, 1);
                c.extra.push((Platform::Kick, "AMY".into()));
                c
            })
            .as_deref(),
            Some("twitch:amy+kick:amy")
        );
        assert!(tab_quiet(&a, Platform::Twitch, "AMY"), "any case");
        assert!(!tab_quiet(&a, Platform::Twitch, "bob"), "another tab");
        assert!(!tab_quiet(&a, Platform::Kick, "amy"), "another platform");
        assert!(
            !tab_quiet(&a, Platform::Twitch, "nobody"),
            "no tab holds it"
        );
        // the same channel in a second tab that is loud keeps it loud
        let mut twin = Channel::new("amy", Platform::Twitch, 100);
        twin.extra.push((Platform::Kick, "amy".into()));
        a.channels.push(twin);
        assert!(!tab_quiet(&a, Platform::Twitch, "amy"));
        a.focus = 2;
        toggle_tab(&mut a);
        assert!(tab_quiet(&a, Platform::Twitch, "amy"), "both muted now");
        a.focus = 0;
        toggle_tab(&mut a);
        assert!(
            !tab_quiet(&a, Platform::Twitch, "amy"),
            "one tab is loud again"
        );
    }

    #[test]
    fn a_virtual_tab_has_no_pings_to_mute() {
        let mut a = crate::special::tests::app();
        crate::special::open(&mut a, heatsync_core::TabKind::Mentions);
        a.focus = a
            .channels
            .iter()
            .position(|c| c.kind.is_special())
            .expect("a virtual tab");
        toggle_tab(&mut a);
        assert!(a.alerts.quiet.is_empty());
        assert!(a
            .status
            .as_deref()
            .is_some_and(|s| s.ends_with(tr("input.state_off"))));
    }

    #[test]
    fn only_whispers_and_dms_are_held_and_who_stays() {
        let mut m = line("amy", "the secret words");
        assert!(!private(&m));
        m.tags.push(Tag::new("whisper", TagKind::Whisper));
        assert!(private(&m));
        let h = held(&m);
        assert_eq!(h.user, "amy");
        assert_eq!(h.text, tr("special.streamer_held"));
        assert!(h.emotes.is_none());
        let mut dm = line("bob", "x");
        dm.tags.push(Tag::new("dm", TagKind::Dm));
        assert!(private(&dm));
    }

    #[test]
    fn a_ping_in_streamer_mode_makes_no_sound_and_carries_no_words() {
        use crate::alert::{Alerts, Bell, Kind};
        let ping = |a: &mut Alerts| {
            a.ping(
                Kind::Ping {
                    user: "amy",
                    channel: "bob",
                    text: "the secret words",
                },
                std::time::Instant::now(),
            );
            String::from_utf8_lossy(&a.take()).into_owned()
        };
        let mut a = Alerts::from_config(Bell::Always, false, true).plain();
        a.focus(false);
        let loud = ping(&mut a);
        assert!(
            loud.contains('\u{7}') && loud.contains("the secret words"),
            "{loud:?}"
        );
        let mut s = Alerts::from_config(Bell::Always, false, true).plain();
        s.streamer = true;
        s.focus(false);
        let quiet = ping(&mut s);
        assert!(!quiet.contains('\u{7}'), "no bell");
        assert!(!quiet.contains("secret"), "no words");
        assert!(quiet.contains("amy"), "still says who");
    }
}
