//! `h` in the message cursor, on a followed channel's event line (went live, switched game, went
//! offline) in the mentions tab: stop that channel's event lines, the site's "hide events from
//! `<channel>`". with a login the account holds the list and the server applies it before a line is sent, so
//! this only asks (`/api/cli/follow-events/hide`) and takes the rows already drawn out of the tab; an older
//! server without the route says so once, in the status line, and nothing else happens. with no login the
//! channel is hidden on this machine (`localhide.rs`), the way a follow is kept there: the same rows leave
//! the tab and the channel's new event lines never reach it. `h` on any line of that channel's chat tab
//! takes it back (its old event rows are gone; new ones arrive again), and the next login moves the
//! list to the account, one channel at a time, the way local follows move.

use crate::app::{App, Feed};
use crate::social::Msg;
use crate::{special, talk};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Platform, TabKind};

pub(crate) fn run(app: &mut App) {
    if unhide_here(app) {
        return;
    }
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
    special::drop_follow_events(app, platform, channel);
    app.status = Some(trf("input.hide_events_done_here", &[("channel", channel)]));
}

/// `h` in a chat tab with a channel hidden on this machine: its event lines come back. true = it did that.
fn unhide_here(app: &mut App) -> bool {
    let Some(c) = app
        .channels
        .get(app.focus)
        .filter(|c| c.kind == TabKind::Channel)
    else {
        return false;
    };
    let name = c.name.clone();
    let sources: Vec<(Platform, String)> = std::iter::once((c.platform, c.name.clone()))
        .chain(c.extra.iter().cloned())
        .filter(|(p, n)| app.special.local_hidden.has(*p, n))
        .collect();
    if sources.is_empty() {
        return false;
    }
    for (p, n) in &sources {
        app.special.local_hidden.remove(*p, n);
    }
    if matches!(app.feed, Feed::Live { .. }) {
        crate::localhide::save(&app.special.local_hidden);
    }
    app.status = Some(trf("input.hide_events_undone", &[("channel", &name)]));
    true
}

/// the move to the account, when the terminal starts logged in: each hidden channel is asked for, one at
/// a time, on its own thread. what the account took (or never could) comes back as `Msg::HiddenMoved`.
pub(crate) fn merge(app: &App) {
    let list = app.special.local_hidden.list();
    if list.is_empty() {
        return;
    }
    if let Some(c) = talk::client(app) {
        talk::spawn(app, c, move |c| move_all(c, &list));
    }
}

fn move_all(c: &crate::hsauth::Client, list: &[(Platform, String)]) -> Msg {
    let mut gone = Vec::new();
    for (p, ch) in list {
        match c.hide_follow_events(*p, ch).map_err(|(st, _)| st) {
            // taken; or the account says it never can be (not a channel, list full): nothing to keep here
            Ok(()) | Err(400 | 409) => gone.push((*p, ch.clone())),
            // no route yet, not really logged in, too fast: end the run, keep the rest for next time
            Err(404 | 401 | 429) => break,
            // a hiccup: this one stays, the next may go
            Err(_) => {}
        }
    }
    Msg::HiddenMoved(gone)
}

/// the move answered: those are off the list, and the person is told how many.
pub(crate) fn moved(app: &mut App, gone: Vec<(Platform, String)>) {
    let n = gone
        .iter()
        .filter(|(p, c)| app.special.local_hidden.remove(*p, c))
        .count();
    if n > 0 {
        crate::localhide::save(&app.special.local_hidden);
        let key = if n == 1 {
            "input.hide_events_moved_one"
        } else {
            "input.hide_events_moved"
        };
        app.status = Some(trf(key, &[("n", &n.to_string())]));
    }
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

    fn chat_tab(a: &mut App, platform: Platform, name: &str) {
        a.channels
            .push(heatsync_core::Channel::new(name, platform, 100));
        a.focus = a.channels.len() - 1;
    }

    #[test]
    fn h_in_a_hidden_channels_chat_tab_brings_its_event_lines_back() {
        let mut a = live_signed_out();
        a.special.local_hidden.add(Platform::Twitch, "cyr");
        a.special.local_hidden.add(Platform::Twitch, "other");
        chat_tab(&mut a, Platform::Twitch, "Cyr");
        run(&mut a);
        assert!(!a.special.local_hidden.has(Platform::Twitch, "cyr"));
        assert!(
            a.special.local_hidden.has(Platform::Twitch, "other"),
            "only this tab's channel"
        );
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.hide_events_undone", &[("channel", "Cyr")]).as_str())
        );
        // its new event lines are drawn again
        crate::special::add(&mut a, TabKind::Mentions);
        let tab = crate::special::find(&a, TabKind::Mentions).unwrap();
        let (ev, _) = follow_ev("cyr", "Halo", 99_000_000);
        crate::special::follow_event(&mut a, &ev);
        assert_eq!(a.channels[tab].messages.len(), 1);
    }

    #[test]
    fn h_in_a_chat_tab_that_is_not_hidden_keeps_saying_it_is_not_an_event_line() {
        let mut a = live_signed_out();
        chat_tab(&mut a, Platform::Twitch, "cyr");
        run(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("input.hide_events_no_row")));
    }

    #[test]
    fn hiding_signed_out_says_how_to_take_it_back() {
        let mut a = live_signed_out();
        signed_out(&mut a, Platform::Twitch, "Cyr");
        let said = a.status.clone().unwrap();
        assert_eq!(
            said,
            trf("input.hide_events_done_here", &[("channel", "Cyr")])
        );
        assert!(said.contains("h"), "{said}");
    }

    fn logged_in(f: &std::sync::Arc<Fake>, list: &[(Platform, &str)]) -> App {
        let mut a = live_signed_out();
        a.hs = Some(client(f));
        for (p, c) in list {
            a.special.local_hidden.add(*p, c);
        }
        a
    }

    fn answered(a: &mut App) {
        let m = a
            .special
            .social_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("the move answered");
        a.special.social_tx.send(m).unwrap();
        talk::drain(a);
    }

    #[test]
    fn the_next_login_moves_each_hidden_channel_to_the_account_and_clears_what_it_took() {
        let f = Fake::new(vec![
            Ok((200, json!({"ok": true}))),
            Ok((409, json!({"error": "the list is full"}))),
            Ok((503, json!({}))),
        ]);
        let mut a = logged_in(
            &f,
            &[
                (Platform::Kick, "bob"),
                (Platform::Twitch, "amy"),
                (Platform::Twitch, "later"),
            ],
        );
        merge(&a);
        answered(&mut a);
        assert_eq!(
            a.special.local_hidden.list(),
            vec![(Platform::Twitch, "later".to_string())],
            "a hiccup stays for next time"
        );
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.hide_events_moved", &[("n", "2")]).as_str())
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/follow-events/hide");
        assert_eq!(
            seen[0].3,
            Some(json!({"platform": "kick", "channel": "bob"}))
        );
        assert!(seen
            .iter()
            .all(|s| s.0 == "POST" && s.2.as_deref() == Some("hscli_SECRET")));
    }

    #[test]
    fn one_moved_channel_is_said_in_the_singular() {
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = logged_in(&f, &[(Platform::Twitch, "amy")]);
        merge(&a);
        answered(&mut a);
        assert!(a.special.local_hidden.list().is_empty());
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.hide_events_moved_one", &[("n", "1")]).as_str())
        );
        assert_eq!(
            a.status.as_deref(),
            Some("1 hidden channel moved to your account")
        );
    }

    #[test]
    fn a_server_without_the_route_keeps_the_whole_list_and_asks_once() {
        let f = Fake::new(vec![Ok((404, json!({"error": "not found"})))]);
        let mut a = logged_in(&f, &[(Platform::Twitch, "a"), (Platform::Twitch, "b")]);
        merge(&a);
        answered(&mut a);
        assert_eq!(a.special.local_hidden.list().len(), 2);
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        assert_eq!(a.status, None);
    }

    #[test]
    fn signed_out_nothing_is_moved() {
        let mut a = live_signed_out();
        a.special.local_hidden.add(Platform::Twitch, "amy");
        merge(&a);
        assert_eq!(a.special.local_hidden.list().len(), 1);
    }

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
            Some(trf("input.hide_events_done_here", &[("channel", "Cyr")]).as_str()),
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
