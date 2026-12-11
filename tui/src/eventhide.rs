//! `h` in the message cursor, on a followed channel's event line (went live, switched game, went
//! offline) in the mentions tab: stop that channel's event lines, the site's "hide events from
//! <channel>". with a login the account holds the list and the server applies it before a line is sent, so
//! this only asks (`/api/cli/follow-events/hide`) and takes the rows already drawn out of the tab; an older
//! server without the route says so once, in the status line, and nothing else happens. with no login the
//! channel is hidden on this machine (`localhide.rs`), the way a follow is kept there: the same rows leave
//! the tab and the channel's new event lines never reach it.

use crate::app::{App, Feed};
use crate::social::Msg;
use crate::{special, talk};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Platform, TabKind};

pub(crate) fn run(app: &mut App) {
    let row = crate::input::cursor_line(app)
        .filter(|m| m.note.is_some() && !m.extra.channel.is_empty())
        .map(|m| (m.platform, m.extra.channel.clone()));
    let on_events = app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Mentions);
    let Some((platform, channel)) = row.filter(|_| on_events) else {
        app.status = Some(tr("input.hide_events_no_row").into());
        return;
    };
    let Some(c) = talk::client(app) else {
        return signed_out(app, platform, &channel);
    };
    talk::spawn(app, c, move |c| answer(c, platform, channel));
}

/// no login: the channel goes on this machine's list, and only a live run keeps it on disk (the demo and the
/// tests never write the real file).
fn signed_out(app: &mut App, platform: Platform, channel: &str) {
    if app.special.local_hidden.add(platform, channel) && matches!(app.feed, Feed::Live { .. }) {
        crate::localhide::save(&app.special.local_hidden);
    }
    hidden(app, platform, channel);
}

/// is this channel's event line hidden on this machine?
pub(crate) fn is_hidden_here(app: &App, platform: Platform, channel: &str) -> bool {
    app.special.local_hidden.has(platform, channel)
}

fn answer(c: &crate::hsauth::Client, platform: Platform, channel: String) -> Msg {
    match c.hide_follow_events(platform, &channel) {
        Ok(()) => Msg::EventsHidden { platform, channel },
        Err((404, _)) => Msg::Say(tr("input.hide_events_not_yet").into()),
        Err((_, words)) => Msg::Say(words),
    }
}

/// the server took it: the channel's rows leave the tab, and the status line says so.
pub(crate) fn hidden(app: &mut App, platform: Platform, channel: &str) {
    special::drop_follow_events(app, platform, channel);
    app.status = Some(trf("input.hide_events_done", &[("channel", channel)]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;

    #[test]
    fn the_hide_goes_to_the_cli_route_with_the_platform_and_channel() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"ok": true, "mode": "all", "count": 1}),
        ))]);
        let m = answer(&client(&f), Platform::Kick, "somebody".into());
        assert!(
            matches!(m, Msg::EventsHidden { platform: Platform::Kick, ref channel } if channel == "somebody")
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/cli/follow-events/hide");
        assert_eq!(
            seen[0].3,
            Some(json!({"platform": "kick", "channel": "somebody"}))
        );
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn a_server_without_the_route_says_so_in_one_line_and_changes_nothing() {
        let f = Fake::new(vec![
            Ok((
                404,
                json!({"error": "not found", "path": "/api/cli/follow-events/hide"}),
            )),
            Ok((409, json!({"error": "the list is full"}))),
            Err("offline".into()),
        ]);
        let c = client(&f);
        let Msg::Say(t) = answer(&c, Platform::Twitch, "a".into()) else {
            panic!("a 404 is a line, not a hide")
        };
        assert_eq!(t, tr("input.hide_events_not_yet"));
        let Msg::Say(t) = answer(&c, Platform::Twitch, "a".into()) else {
            panic!("a refusal is a line")
        };
        assert!(t.contains("list is full"), "{t}");
        assert!(matches!(
            answer(&c, Platform::Twitch, "a".into()),
            Msg::Say(_)
        ));
    }

    use crate::special::tests::{app, follow_ev};

    fn live_signed_out() -> App {
        let mut a = app();
        a.hs = None;
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a
    }

    #[test]
    fn signed_out_the_channel_is_hidden_here_its_rows_leave_and_its_new_lines_never_arrive() {
        let mut a = live_signed_out();
        crate::special::add(&mut a, TabKind::Mentions);
        let tab = crate::special::find(&a, TabKind::Mentions).unwrap();
        a.focus = 0;
        let (cyr, _) = follow_ev("cyr", "Doom", 1);
        let (other, _) = follow_ev("other", "Quake", 2);
        crate::special::follow_event(&mut a, &cyr);
        crate::special::follow_event(&mut a, &other);
        assert_eq!(a.channels[tab].messages.len(), 2);

        signed_out(&mut a, Platform::Twitch, "Cyr");

        assert!(a.special.local_hidden.has(Platform::Twitch, "cyr"));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.hide_events_done", &[("channel", "Cyr")]).as_str()),
            "said, not the no-login line"
        );
        assert_eq!(
            a.channels[tab].messages.len(),
            1,
            "only the other channel's row is left"
        );
        // a new event of the hidden channel (live, and in the replay) says nothing; another channel's still does
        let (again, _) = follow_ev("cyr", "Halo", 99_000_000);
        crate::special::follow_event(&mut a, &again);
        crate::special::follow_history(&mut a, vec![follow_ev("cyr", "Halo", 98_000_000)]);
        assert_eq!(a.channels[tab].messages.len(), 1);
        let (third, _) = follow_ev("third", "Halo", 99_000_000);
        crate::special::follow_event(&mut a, &third);
        assert_eq!(a.channels[tab].messages.len(), 2);
    }

    #[test]
    fn a_hidden_channels_live_event_is_dropped_before_it_flashes_the_status() {
        let mut a = live_signed_out();
        a.special.local_hidden.add(Platform::Twitch, "cyr");
        let (mut l, _) = follow_ev("cyr", "Doom", 1);
        l.stream.as_mut().unwrap().follow = true;
        assert!(crate::feed::route(&mut a, l, 1).is_empty());
        assert_eq!(a.status, None, "no flash for a channel hidden here");
        assert!(a.special.follow.timeline(std::iter::empty()).is_empty());
    }

    #[test]
    fn the_key_with_no_login_and_a_followed_channel_row_hides_instead_of_asking_for_a_login() {
        let mut a = live_signed_out();
        a.hs = None;
        crate::special::add(&mut a, TabKind::Mentions);
        let tab = crate::special::find(&a, TabKind::Mentions).unwrap();
        a.focus = tab;
        let (cyr, _) = follow_ev("cyr", "Doom", 1);
        crate::special::follow_event(&mut a, &cyr);
        a.cursor = a.channels[tab].seq;
        run(&mut a);
        assert!(a.special.local_hidden.has(Platform::Twitch, "cyr"));
        assert_ne!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    }
}
