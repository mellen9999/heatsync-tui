//! `h` in the message cursor, on a followed channel's event line (went live, switched game, went
//! offline) in a chat tab: stop that channel's event lines, the site's "hide events from
//! `<channel>`". with a login the account holds the list and the server applies it before a line is sent, so
//! this only asks (`/api/cli/follow-events/hide`); an older
//! server without the route says so once, in the status line, and nothing else happens. with no login the
//! channel is hidden on this machine (`localhide.rs`), the way a follow is kept there: the channel's
//! new event lines never reach any tab. `h` on any line of that channel's chat tab
//! takes it back (new ones arrive again), and the next login moves the
//! list to the account, one channel at a time, the way local follows move.

use crate::app::{App, Feed};
use crate::social::Msg;
use crate::talk;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Platform, TabKind};

pub(crate) fn run(app: &mut App) {
    if unhide_here(app) {
        return;
    }
    let row = crate::input::cursor_line(app)
        .filter(|m| crate::streamrow::is_row(m) && !m.extra.channel.is_empty())
        .map(|m| (m.platform, m.extra.channel.clone()));
    let Some((platform, channel)) = row else {
        app.status = Some(tr("input.hide_events_no_row").into());
        return;
    };
    let Some(c) = talk::client(app) else {
        return signed_out(app, platform, &channel);
    };
    talk::spawn(app, c, move |c| answer(c, platform, channel));
}

/// the hide taken by this screen: the channel's went-live / switched / offline rows already drawn leave every tab,
/// as the site's hide does. the lines after them keep their numbers and the reader's place (`remove_line`), so
/// nothing moves under the reader. a hide made on another device only stops new lines.
fn drop_rows(app: &mut App, platform: Platform, channel: &str) {
    let name = channel.trim_start_matches('@');
    for ch in &mut app.channels {
        let at: Vec<usize> = ch
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                crate::streamrow::is_row(m)
                    && m.platform == platform
                    && m.user.eq_ignore_ascii_case(name)
            })
            .map(|(i, _)| i)
            .collect();
        for i in at.into_iter().rev() {
            ch.remove_line(i);
        }
    }
}

/// no login: the channel goes on this machine's list, and only a live run keeps it on disk (the demo and the
/// tests never write the real file).
fn signed_out(app: &mut App, platform: Platform, channel: &str) {
    if app.special.local_hidden.add(platform, channel) && matches!(app.feed, Feed::Live { .. }) {
        crate::localhide::save(&app.special.local_hidden);
    }
    drop_rows(app, platform, channel);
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

/// does the person's list hide this channel's yellow lines (went live, switched, offline, raids, a hot-chat
/// call)? signed in the account's list answers, as the server answers it for a followed channel's frame; signed
/// out this machine's does. the room's own frame never passed the server's filter, so this is the one gate for
/// every door. a name that is no channel key is never hidden here.
pub(crate) fn hides(app: &App, platform: Platform, channel: &str) -> bool {
    hides_in(app.hs.is_some(), &app.special, platform, channel)
}

/// `hides` for one line: a youtube line names its channel by handle or by the UC id (`uid`), and the list may hold either.
pub(crate) fn hides_line(app: &App, l: &heatsync_core::proto::ChatLine) -> bool {
    hides(app, l.platform, &l.channel)
        || (l.platform == Platform::Youtube
            && l.uid
                .as_deref()
                .is_some_and(|id| hides(app, l.platform, id)))
}

/// `hides`, for a caller that holds the app's fields apart.
pub(crate) fn hides_in(
    signed_in: bool,
    special: &crate::special::State,
    platform: Platform,
    channel: &str,
) -> bool {
    if !signed_in {
        return special.local_hidden.has(platform, channel);
    }
    heatsync_core::followevents::key(platform, channel)
        .is_some_and(|k| !special.account_hidden.shown(&k))
}

/// the account's list, as it reads now (at start, when the socket is back, and when another device saved it):
/// lines from a channel it hides stop from here; a line already drawn stays, as one hidden on this machine does.
pub(crate) fn account_list(app: &mut App, list: heatsync_core::followevents::Channels) {
    app.special.account_hidden = list;
}

fn answer(c: &crate::hsauth::Client, platform: Platform, channel: String) -> Msg {
    match c.hide_follow_events(platform, &channel) {
        Ok(()) => Msg::EventsHidden { platform, channel },
        Err((404, _)) => Msg::Say(tr("input.hide_events_not_yet").into()),
        Err((_, words)) => Msg::Say(words),
    }
}

/// the server took it: the status line says so.
pub(crate) fn hidden(app: &mut App, platform: Platform, channel: &str) {
    drop_rows(app, platform, channel);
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
        assert!(matches!(m, Msg::EventsHidden { ref channel, .. } if channel == "somebody"));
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
        a.special.local_hidden.add(Platform::Twitch, "c_7");
        a.special.local_hidden.add(Platform::Twitch, "other");
        chat_tab(&mut a, Platform::Twitch, "C_7");
        run(&mut a);
        assert!(!a.special.local_hidden.has(Platform::Twitch, "c_7"));
        assert!(
            a.special.local_hidden.has(Platform::Twitch, "other"),
            "only this tab's channel"
        );
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.hide_events_undone", &[("channel", "C_7")]).as_str())
        );
        // its new event lines are drawn again
        assert!(!hides(&a, Platform::Twitch, "c_7"));
    }

    #[test]
    fn h_in_a_chat_tab_that_is_not_hidden_keeps_saying_it_is_not_an_event_line() {
        let mut a = live_signed_out();
        chat_tab(&mut a, Platform::Twitch, "c_7");
        run(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("input.hide_events_no_row")));
    }

    #[test]
    fn hiding_signed_out_says_how_to_take_it_back() {
        let mut a = live_signed_out();
        signed_out(&mut a, Platform::Twitch, "C_7");
        let said = a.status.clone().unwrap();
        assert_eq!(
            said,
            trf("input.hide_events_done_here", &[("channel", "C_7")])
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

    /// a followed channel's live go-live frame, as the server (or the device poller) tells it.
    fn follow_line(chan: &str, game: &str) -> heatsync_core::proto::ChatLine {
        let (mut l, _) = follow_ev(chan, game, 1_000);
        l.stream.as_mut().unwrap().follow = true;
        l
    }

    /// the went-live rows a chat tab holds.
    fn stream_rows(a: &App, tab: usize) -> usize {
        a.channels[tab]
            .messages
            .iter()
            .filter(|m| crate::streamrow::is_row(m))
            .count()
    }

    #[test]
    fn signed_out_the_channel_is_hidden_here_and_its_new_lines_never_arrive() {
        let mut a = live_signed_out();
        let tab = a.focus;
        assert_eq!(a.channels[tab].kind, TabKind::Channel);
        crate::feed::take_line(&mut a, follow_line("c_7", "Doom"), 1);
        crate::feed::take_line(&mut a, follow_line("other", "Quake"), 2);
        assert_eq!(stream_rows(&a, tab), 2);

        signed_out(&mut a, Platform::Twitch, "C_7");

        assert!(a.special.local_hidden.has(Platform::Twitch, "c_7"));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.hide_events_done_here", &[("channel", "C_7")]).as_str()),
            "said, not the no-login line"
        );
        // a new event of the hidden channel (live, and in the replay) says nothing; another channel's still does
        let mut again = follow_line("c_7", "Halo");
        again.id = Some("again".into());
        crate::feed::take_line(&mut a, again, 99_000);
        crate::special::follow_history(&mut a, vec![follow_ev("c_7", "Halo", 98_000_000)]);
        assert_eq!(
            stream_rows(&a, tab),
            1,
            "its drawn row left with the hide, as on the site; the other stays"
        );
        crate::feed::take_line(&mut a, follow_line("third", "Halo"), 99_000);
        assert_eq!(stream_rows(&a, tab), 2);
    }

    #[test]
    fn the_server_taking_a_hide_clears_the_channels_drawn_rows() {
        let mut a = signed_in();
        let tab = a.focus;
        crate::feed::take_line(&mut a, follow_line("c_7", "Doom"), 1);
        crate::feed::take_line(&mut a, follow_line("other", "Quake"), 2);
        assert_eq!(stream_rows(&a, tab), 2);
        hidden(&mut a, Platform::Twitch, "C_7");
        assert_eq!(stream_rows(&a, tab), 1);
    }

    #[test]
    fn a_hidden_channels_live_event_is_dropped_before_it_flashes_the_status() {
        let mut a = live_signed_out();
        a.special.local_hidden.add(Platform::Twitch, "c_7");
        assert!(crate::feed::route(&mut a, follow_line("c_7", "Doom"), 1).is_empty());
        assert_eq!(a.status, None, "no flash for a channel hidden here");
    }

    #[test]
    fn the_key_with_no_login_and_a_followed_channel_row_hides_instead_of_asking_for_a_login() {
        let mut a = live_signed_out();
        let tab = a.focus;
        crate::feed::take_line(&mut a, follow_line("c_7", "Doom"), 1);
        a.cursor = a.channels[tab].seq;
        run(&mut a);
        assert!(a.special.local_hidden.has(Platform::Twitch, "c_7"));
        assert_ne!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    }

    #[test]
    fn the_key_on_the_mentions_tab_hides_nothing_it_holds_no_event_lines() {
        let mut a = live_signed_out();
        crate::special::add(&mut a, TabKind::Mentions);
        let tab = crate::special::find(&a, TabKind::Mentions).unwrap();
        crate::feed::take_line(&mut a, follow_line("c_7", "Doom"), 1);
        a.focus = tab;
        a.cursor = a.channels[tab].seq;
        run(&mut a);
        assert!(!a.special.local_hidden.has(Platform::Twitch, "c_7"));
        assert_eq!(a.status.as_deref(), Some(tr("input.hide_events_no_row")));
    }

    // ---- a channel hidden on the account (the phone's "hide events from <channel>") stays quiet here ----

    use heatsync_core::followevents::Channels;
    use heatsync_core::proto::{parse, ChatLine, Event};

    fn signed_in() -> App {
        let mut a = live_signed_out();
        a.hs = Some(client(&Fake::new(vec![])));
        a
    }

    fn hides_only(keys: &[&str]) -> Channels {
        Channels {
            only: false,
            list: keys.iter().map(|k| k.to_string()).collect(),
        }
    }

    /// the room's own frame: what a joined room sends, which never passed the server's filter.
    fn room_line(kind: &str, chan: &str) -> ChatLine {
        let raw = match kind {
            "online" => format!(
                r#"{{"type":"stream:online","platform":"twitch","channel":"{chan}","game":"Doom","time":1000}}"#
            ),
            "raid" => format!(
                r#"{{"type":"stream:raid","platform":"twitch","channel":"{chan}","target":"b","viewers":5}}"#
            ),
            "spike" => format!(
                r#"{{"type":"moment:spike","platform":"twitch","channel":"{chan}","rate":90,"baseline":10}}"#
            ),
            k => panic!("{k}"),
        };
        match parse(&raw) {
            Event::Chat(l) => l,
            e => panic!("{e:?}"),
        }
    }

    fn lines(a: &App, tab: usize) -> usize {
        a.channels[tab].messages.len()
    }

    #[test]
    fn signed_in_a_channel_the_account_hides_draws_no_yellow_line_by_any_door() {
        let mut a = signed_in();
        let tab = a.focus;
        a.special.account_hidden = hides_only(&["c_7"]);
        let before = lines(&a, tab);
        // the server's follow frame, the room's own frame, a raid: one gate
        crate::feed::take_line(&mut a, follow_line("c_7", "Doom"), 1);
        crate::feed::take_line(&mut a, room_line("online", "c_7"), 2);
        crate::feed::take_line(&mut a, room_line("raid", "c_7"), 3);
        assert_eq!(
            lines(&a, tab),
            before,
            "nothing drawn, the channel's own tab included"
        );
        assert_eq!(a.status, None, "and no status flash");
        // every real switch still shows for the others
        crate::feed::take_line(&mut a, room_line("online", "other"), 5);
        assert!(lines(&a, tab) > before);
    }

    #[test]
    fn a_hot_chat_call_for_a_hidden_channel_is_not_made_and_is_again_once_shown() {
        let mut a = signed_in();
        chat_tab(&mut a, Platform::Twitch, "c_7");
        a.emotes.push(a.globals.clone().into());
        let tab = a.focus;
        a.events.set(heatsync_core::events::Switch::Spike, true);
        a.special.account_hidden = hides_only(&["c_7"]);
        let before = lines(&a, tab);
        crate::feed::take_line(&mut a, room_line("spike", "c_7"), 1);
        assert_eq!(lines(&a, tab), before, "hidden: no call");
        // the silence spent nothing: shown again, the very next call is told
        account_list(&mut a, Channels::default());
        crate::feed::take_line(&mut a, room_line("spike", "c_7"), 2);
        assert!(lines(&a, tab) > before, "shown again, the call is told");
    }

    #[test]
    fn the_account_list_is_taken_in_and_an_unhide_brings_back_future_lines() {
        let mut a = signed_in();
        let tab = a.focus;
        account_list(&mut a, hides_only(&["c_7"]));
        let before = lines(&a, tab);
        crate::feed::take_line(&mut a, room_line("online", "c_7"), 1);
        assert_eq!(lines(&a, tab), before);
        // shown again on another device: the silence spent nothing, so the channel's next go-live is drawn
        account_list(&mut a, Channels::default());
        crate::feed::take_line(&mut a, room_line("online", "c_7"), 2);
        assert!(lines(&a, tab) > before);
    }

    #[test]
    fn mode_only_hides_whatever_is_not_on_the_list_and_signed_out_reads_this_machines_list_not_the_account(
    ) {
        let mut a = signed_in();
        a.special.account_hidden = Channels {
            only: true,
            list: vec!["other".into()],
        };
        assert!(hides(&a, Platform::Twitch, "c_7"));
        assert!(!hides(&a, Platform::Twitch, "other"));
        a.hs = None;
        assert!(
            !hides(&a, Platform::Twitch, "c_7"),
            "signed out the account's list is not read"
        );
        a.special.local_hidden.add(Platform::Twitch, "c_7");
        assert!(hides(&a, Platform::Twitch, "c_7"));
    }

    #[test]
    fn signed_out_the_machines_list_quiets_the_room_door_too() {
        let mut a = live_signed_out();
        let tab = a.focus;
        a.special.local_hidden.add(Platform::Twitch, "c_7");
        let before = lines(&a, tab);
        crate::feed::take_line(&mut a, room_line("online", "c_7"), 1);
        assert_eq!(lines(&a, tab), before);
    }

    #[test]
    fn the_account_answer_carries_the_list_and_a_patch_naming_it_is_read_again() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"settings": {"followEventChannels": {"mode": "all", "list": ["gamesdonequick"]}}}),
        ))]);
        let (_, _, _, _, _, hidden) = client(&f).settings().expect("an answer");
        assert_eq!(hidden, Some(hides_only(&["gamesdonequick"])));
        assert!(crate::acctset::reads_site_key("followEventChannels"));
        let f = Fake::new(vec![Ok((200, json!({"settings": {}})))]);
        assert_eq!(
            client(&f).settings().unwrap().5,
            None,
            "an account that holds none"
        );
    }
}
