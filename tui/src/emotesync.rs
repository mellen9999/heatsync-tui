//! the app side of [`crate::refresh`]: which rooms are open, starting their
//! fetches, and swapping a finished set into every tab that holds it.

use std::time::{Duration, Instant};

use crate::app::{App, Feed};
use crate::feed::request_stacks;
use crate::http;
use crate::refresh::{self, Key};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::tabsets::TabSets;
use heatsync_core::{Channel, Platform};

/// the rooms a tab draws from. a youtube tab is named by video id: its room is
/// the stream's channel id, once the site has said it. until then it has no
/// room (globals and the sender's shipped picks only) and nothing is fetched.
pub(crate) fn keys_of(ch: &Channel, st: &refresh::State) -> Vec<Key> {
    ch.subs().filter_map(|(p, n)| room_key(p, n, st)).collect()
}

/// the video a youtube tab shows now: a video-id tab is its own, a handle's is what the
/// server last resolved it to (none while it is not live).
fn video_of<'a>(n: &'a str, st: &'a refresh::State) -> Option<&'a str> {
    if heatsync_core::ytname::kind(n) == heatsync_core::ytname::Kind::Video {
        return Some(n);
    }
    st.yt_video.get(&n.to_ascii_lowercase()).map(String::as_str)
}

fn room_key(p: Platform, n: &str, st: &refresh::State) -> Option<Key> {
    if p == Platform::Youtube {
        return st.yt.id(video_of(n, st)?).map(|id| refresh::key(p, id));
    }
    Some(refresh::key(p, n))
}

/// every youtube video open in any tab, once (a handle's is the one it shows now).
fn open_videos(app: &App) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ch in &app.channels {
        for (p, n) in ch.subs() {
            let Some(v) = video_of(n, &app.refresh).filter(|_| p == Platform::Youtube) else {
                continue;
            };
            if crate::http::plain_video(v) && !out.iter().any(|o| o == v) {
                out.push(v.to_string());
            }
        }
    }
    out
}

/// one tab's emote set: its sources' latest sets in the tab's order, then the
/// globals. built whole from what is stored, so it never depends on which
/// fetch landed first.
pub(crate) fn tab_set(
    ch: &Channel,
    st: &refresh::State,
    globals: &heatsync_core::emote::EmoteSet,
) -> TabSets {
    let pooled = refresh::rebuild(&keys_of(ch, st), st, globals);
    // a merged tab also keeps each source room apart (a youtube source with no
    // channel id yet reads the globals alone), so a row reads its own room's emotes.
    // the mentions tab is the same with every room a ping came from
    let legs: Vec<(Platform, String)> = if ch.merged() {
        ch.subs().map(|(p, n)| (p, n.to_string())).collect()
    } else {
        origins(ch)
    };
    let rooms = legs
        .into_iter()
        .map(|(p, n)| {
            let keys: Vec<Key> = room_key(p, &n, st).into_iter().collect();
            (
                p,
                n.to_ascii_lowercase(),
                refresh::rebuild(&keys, st, globals),
            )
        })
        .collect();
    TabSets::new(pooled, rooms)
}

/// the rooms the lines of the mentions tab were said in, once each (none for any other tab).
fn origins(ch: &Channel) -> Vec<(Platform, String)> {
    let mut out: Vec<(Platform, String)> = Vec::new();
    if ch.kind != heatsync_core::TabKind::Mentions {
        return out;
    }
    for m in &ch.messages {
        let room = &m.extra.channel;
        if !room.is_empty()
            && !out
                .iter()
                .any(|(p, n)| *p == m.platform && n.eq_ignore_ascii_case(room))
        {
            out.push((m.platform, room.clone()));
        }
    }
    out
}

/// the rooms whose set a tab's rows are drawn by: its own sources, and for the mentions tab every room a
/// ping came from that a set is already held for (it never starts a fetch of its own, so a room you do
/// not have open is not read just because it pinged you once).
pub(crate) fn drawn_keys(ch: &Channel, st: &refresh::State) -> Vec<Key> {
    let mut keys = keys_of(ch, st);
    for (p, n) in origins(ch) {
        if let Some(k) = room_key(p, &n, st).filter(|k| st.set(k).is_some()) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    keys
}

/// every room open in any tab, once.
fn open_keys(app: &App) -> Vec<Key> {
    let mut out: Vec<Key> = Vec::new();
    for ch in &app.channels {
        for k in keys_of(ch, &app.refresh) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

/// once per tick: land finished fetches, start the due ones. a mock feed never
/// calls out.
pub(crate) fn pump(app: &mut App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let now = Instant::now();
    let applied = app.refresh.drain(now);
    let mut rebuilt = false;
    for a in applied {
        if a.changed {
            rebuilt |= swap_in(app, &a.key);
        }
        if a.say_stale {
            app.status = Some(match a.stale.first() {
                Some((p, since)) => trf(
                    "emotes.stale_provider",
                    &[("provider", p), ("since", &since.replace('T', " "))],
                ),
                None => tr("emotes.stale").into(),
            });
        } else if a.manual {
            app.status = Some(
                tr(if a.failed {
                    "emotes.refresh_failed"
                } else if a.changed {
                    "emotes.refreshed"
                } else {
                    "emotes.current"
                })
                .into(),
            );
        }
    }
    if rebuilt {
        prefetch_focused(app);
    }
    pump_inventory(app, now);
    if !app.refresh.look(now) {
        return;
    }
    pump_youtube_ids(app, now);
    let open = open_keys(app);
    for (k, etag) in app.refresh.wanted(&open, now) {
        let held = app.refresh.set(&k).cloned();
        app.refresh.spawn(k, etag, move |k, etag| {
            http::emote_refresh(&k.1, k.0, etag, held.as_ref())
        });
    }
}

/// learn each open youtube tab's channel id (once, quietly), and when one
/// arrives rebuild the tabs that hold that video so the room draws.
fn pump_youtube_ids(app: &mut App, now: Instant) {
    let open = open_videos(app);
    for v in app.refresh.yt.drain(&open, now) {
        for i in 0..app.channels.len() {
            if app.channels[i]
                .subs()
                .any(|(p, n)| p == Platform::Youtube && video_of(n, &app.refresh) == Some(&v))
            {
                app.emotes[i] = tab_set(&app.channels[i], &app.refresh, &app.globals);
            }
        }
    }
    for v in app.refresh.yt.wanted(&open, now) {
        app.refresh.yt.spawn(v, http::youtube_channel_id);
    }
}

/// a room's 7tv set changed live: every tab on that room draws by the edited set at once, and the room says
/// who added, took out or renamed which emote (an olive stream row, the site's seventv-events.js rows).
/// an edit heard twice, or one for a room not open, does nothing.
pub(crate) fn stv_edit(app: &mut App, set: &str, d: &heatsync_core::stvlive::Delta) {
    let now = Instant::now();
    let hit = app.refresh.stv_edit(set, d, now);
    if hit.is_empty() {
        return;
    }
    let at = crate::clock::now_secs();
    for (key, said) in hit {
        swap_in(app, &key);
        for c in &said {
            let m = stv_row(key.0, &d.actor, c, at);
            for i in 0..app.channels.len() {
                if keys_of(&app.channels[i], &app.refresh).contains(&key) {
                    app.channels[i].insert_by_ts(m.clone());
                }
            }
        }
    }
    prefetch_focused(app);
}

/// one live 7tv change as its row: the editor's name, then what they did.
fn stv_row(
    platform: Platform,
    who: &str,
    c: &heatsync_core::stvlive::Change,
    at: u64,
) -> heatsync_core::Message {
    use heatsync_core::stvlive::Change;
    let what = match c {
        Change::Added(n) => trf("stvlive.added", &[("name", n)]),
        Change::Removed(n) => trf("stvlive.removed", &[("name", n)]),
        Change::Renamed(from, to) => trf("stvlive.renamed", &[("from", from), ("to", to)]),
    };
    heatsync_core::Message {
        platform,
        user: who.to_string(),
        text: String::new(),
        color: None,
        badges: Vec::new(),
        reply_to: None,
        id: None,
        gone: None,
        note: Some(heatsync_core::Note {
            kind: heatsync_core::NoteKind::Emotes,
            what,
        }),
        emotes: None,
        tags: Vec::new(),
        extra: heatsync_core::Extra {
            ts: at,
            ..Default::default()
        },
        uid: None,
        heat: 0.0,
    }
}

/// replace the set of every tab that draws from `key` with one rebuilt from its
/// sources' latest sets + the globals.
fn swap_in(app: &mut App, key: &Key) -> bool {
    let mut any = false;
    for i in 0..app.channels.len() {
        let subs = drawn_keys(&app.channels[i], &app.refresh);
        if subs.contains(key) {
            app.emotes[i] = tab_set(&app.channels[i], &app.refresh, &app.globals);
            any = true;
        }
    }
    any
}

/// your own emotes, read at start and on the emote cadence. a server that
/// does not have the route yet (or a login without the permission) just leaves
/// the tier empty and asks again next time: nothing is said about it.
fn pump_inventory(app: &mut App, now: Instant) {
    // a reconnect that heard no `emotes:ver` in time (an older server) reads once
    if app.special.ver_wait.is_some_and(|t| now >= t) {
        app.special.ver_wait = None;
        inventory_changed(app);
    }
    while let Ok(got) = app.inv_rx.try_recv() {
        app.inv_busy = false;
        if let Some((list, ver)) = got {
            crate::liststore::account_is(app, list);
            // the version of the answer applied, never of a push
            app.special.inv_ver = ver;
        }
        // a change that landed while this read was out may be newer than it: read once more
        app.inv_due = if std::mem::take(&mut app.special.inv_again) {
            now
        } else {
            app.refresh.period_from(now)
        };
    }
    if app.inv_busy || now < app.inv_due {
        return;
    }
    let Some(c) = app.hs.clone() else { return };
    app.inv_busy = true;
    let tx = app.inv_tx.clone();
    std::thread::spawn(move || {
        // a read that blows up reads nothing: the next one must still be asked for
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| c.my_emotes_ver().ok()));
        let _ = tx.send(got.unwrap_or(None));
    });
}

/// how long a reconnect waits for `emotes:ver` before it reads once anyway.
const VER_WAIT: Duration = Duration::from_secs(4);

/// the socket is back: `emotes:ver` says whether the set moved while it was away. a server that does not say it
/// gets one read after [`VER_WAIT`].
pub(crate) fn wait_for_ver(app: &mut App) {
    if app.hs.is_some() {
        app.special.ver_wait = Some(Instant::now() + VER_WAIT);
    }
}

/// `emotes:ver` (right after every connect): the same version as the last answer applied = nothing, no request;
/// any other (or a frame with none) = one read. a held version that is unknown (this run has not read one yet, or the
/// read route carries none) is nothing at start, and one read on a reconnect, which is what a reconnect always did.
pub(crate) fn ver_seen(app: &mut App, ver: Option<u64>) {
    let reconnect = app.special.ver_wait.take().is_some();
    match (app.special.inv_ver, ver) {
        (None, _) if !reconnect => {}
        (Some(held), Some(v)) if held == v => {}
        _ => inventory_changed(app),
    }
}

/// one of your emotes left the list elsewhere: gone from it at once (by its hash, else its name; the account's
/// rows only), then read again shortly as the check.
pub(crate) fn inventory_removed(app: &mut App, hash: Option<&str>, name: Option<&str>) {
    let hit = |e: &heatsync_core::emote::Emote| match (hash, name) {
        (Some(h), _) if !e.id.is_empty() => e.id == h,
        (_, Some(n)) => e.name == n,
        _ => false,
    };
    if app.inv_account.iter().any(hit) {
        let left: Vec<_> = app
            .inv_account
            .iter()
            .filter(|e| !hit(e))
            .cloned()
            .collect();
        crate::liststore::account_is(app, left);
    }
    if app.hs.is_some() {
        app.inv_due = Instant::now() + CHECK_WAIT;
        app.special.inv_again = app.inv_busy;
    }
}

/// the check read after a removal waits this long, so a burst is one read.
const CHECK_WAIT: Duration = Duration::from_millis(300);

/// your own emotes changed on another device or the site: read the inventory now, and once more when a read
/// was already out (it may have started before this change).
pub(crate) fn inventory_changed(app: &mut App) {
    if app.hs.is_none() {
        return;
    }
    app.inv_due = Instant::now();
    app.special.inv_again = app.inv_busy;
}

/// the lines already on screen were scanned against the old set: look again.
fn prefetch_focused(app: &mut App) {
    let App {
        channels,
        emotes,
        store,
        fb,
        focus,
        big_lines,
        me,
        me_twitch,
        me_kick,
        me_yt,
        zebra,
        marks,
        globals,
        ..
    } = app;
    let names = crate::layout::Names::of(me, me_twitch, me_kick, me_yt);
    if let Some(ch) = channels.get(*focus) {
        for m in crate::feed::backlog(ch) {
            request_stacks(
                store,
                fb,
                crate::inline::row_set(&emotes[*focus], globals, m),
                m.refs(),
                &m.text,
                *big_lines,
                crate::zebra::under(m, names, *zebra, marks.first),
            );
        }
    }
}

/// a burst of emote changes (a streamer filling slots) is gathered this long, then read once.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

/// is this room the channel of the account the server named? twitch and kick by the account's name
/// (twitch ids are not learned here), kick also by its `kick:` token (an old `some_name` account lives
/// at `some-name`), youtube by its channel id token.
pub(crate) fn is_owner(k: &Key, keys: &[String], username: &str) -> bool {
    let has = |t: String| keys.contains(&t);
    match k.0 {
        Platform::Twitch => k.1 == username,
        Platform::Kick => {
            k.1 == username
                || has(format!("kick:{}", k.1))
                || (k.1.contains('-') && has(format!("kick:{}", k.1.replace('-', "_"))))
        }
        Platform::Youtube => has(format!("ytc:{}", k.1)),
    }
}

/// a streamer changed their emotes: every open room that is their channel is read again after a short
/// settle, and the tabs on it redraw when the answer lands. nothing said.
pub(crate) fn owner_changed(app: &mut App, keys: &[String], username: &str) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let open = open_keys(app);
    let now = Instant::now();
    app.refresh.register(&open, now);
    let mine: Vec<Key> = open
        .into_iter()
        .filter(|k| is_owner(k, keys, username))
        .collect();
    app.refresh.soon(&mine, now, SETTLE);
}

/// a room's emote set moved on its provider: that room is read again after a short settle, and its tabs redraw
/// when the answer lands. nothing said, no other room read, the box and the scroll untouched. the five-minute
/// read stays as the fallback for a push that never comes.
pub(crate) fn room_changed(app: &mut App, platform: Platform, channel: &str) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let open = open_keys(app);
    let now = Instant::now();
    app.refresh.register(&open, now);
    let k = crate::refresh::key(platform, channel);
    if open.contains(&k) {
        app.refresh.soon(&[k], now, SETTLE);
    }
}

/// `/emotes refresh`: re-read the focused tab's rooms now.
pub(crate) fn manual(app: &mut App) {
    let keys = app
        .channels
        .get(app.focus)
        .map(|c| keys_of(c, &app.refresh))
        .unwrap_or_default();
    if !matches!(app.feed, Feed::Live { .. }) || keys.is_empty() {
        app.status = Some(tr("emotes.nothing_to_refresh").into());
        return;
    }
    // a room is registered by the first look at the open tabs
    let open = open_keys(app);
    let now = Instant::now();
    app.refresh.register(&open, now);
    let armed = app.refresh.force(&keys, now);
    app.status = Some(
        tr(if armed == 0 {
            "emotes.refresh_failed"
        } else {
            "emotes.refreshing"
        })
        .into(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::{Emote, EmoteSet};
    use heatsync_core::Message;

    fn room(url: &str) -> EmoteSet {
        EmoteSet::from_list([Emote {
            name: "Pog".into(),
            url: url.into(),
            provider: "7tv".into(),
            id: url.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }])
    }

    fn row(platform: Platform, channel: &str) -> Message {
        Message {
            platform,
            user: "u".into(),
            text: "Pog".into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: heatsync_core::Extra {
                channel: channel.into(),
                ..Default::default()
            },
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    fn live_app_with(f: &std::sync::Arc<crate::hsauth::testkit::Fake>) -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(crate::hsauth::testkit::client(f));
        let (tx, rx) = std::sync::mpsc::channel();
        a.inv_tx = tx;
        a.inv_rx = rx;
        a
    }

    /// a frame off the wire through the real parse, forward and drain.
    fn wire(a: &mut App, frame: &str) {
        let (tx, rx) = std::sync::mpsc::channel();
        a.feed = Feed::Live {
            rx,
            start: Instant::now(),
            connected: true,
        };
        assert!(crate::net::forward(heatsync_core::proto::parse(frame), &tx));
        crate::feed::drain_feed(a);
    }

    fn due_soon(a: &mut App) -> Vec<Key> {
        let open = open_keys(a);
        let mut due: Vec<Key> = a
            .refresh
            .wanted(
                &open,
                Instant::now() + SETTLE + std::time::Duration::from_secs(1),
            )
            .into_iter()
            .map(|d| d.0)
            .collect();
        due.sort_by_key(|k| k.1.clone());
        due
    }

    #[test]
    fn a_streamers_emote_change_reads_only_their_rooms_again_within_seconds() {
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let mut a = live_app_with(&f);
        // x_7 (twitch) and ex_p5 (kick) are open; the account is x_7's
        wire(
            &mut a,
            r#"{"type":"emote:added","username":"X_7","senderKeys":["twitch:10000001"]}"#,
        );
        assert_eq!(
            due_soon(&mut a),
            [crate::refresh::key(Platform::Twitch, "x_7")]
        );
        // ex_p5's kick token names the other room
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let mut a = live_app_with(&f);
        wire(
            &mut a,
            r#"{"type":"emote:removed","username":"someone","senderKeys":["kick:ex_p5"]}"#,
        );
        assert_eq!(
            due_soon(&mut a),
            [crate::refresh::key(Platform::Kick, "ex_p5")]
        );
        // an account that is neither, and a viewer's own change (no name), read nothing
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let mut a = live_app_with(&f);
        wire(
            &mut a,
            r#"{"type":"emote:added","username":"other","senderKeys":["twitch:1","kick:other"]}"#,
        );
        wire(
            &mut a,
            r#"{"type":"emote:added","senderKeys":["kick:ex_p5"]}"#,
        );
        assert!(due_soon(&mut a).is_empty());
    }

    #[test]
    fn a_pushed_room_change_reads_that_room_alone_and_leaves_the_box_and_the_scroll_be() {
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let mut a = live_app_with(&f);
        a.line.replace_range(0, 0, "half a lin");
        a.paused = true;
        a.cursor = 7;
        let before = (
            a.line.text(),
            a.line.cursor(),
            a.input.clone(),
            a.paused,
            a.cursor,
            a.focus,
        );
        // the provider is not what is read: the room is, and only that one (x_7 is open on twitch, ex_p5 on kick)
        wire(
            &mut a,
            r#"{"type":"channel-emotes:changed","platform":"twitch","channel":"X_7","provider":"bttv"}"#,
        );
        assert_eq!(
            due_soon(&mut a),
            [crate::refresh::key(Platform::Twitch, "x_7")]
        );
        assert_eq!(
            before,
            (
                a.line.text(),
                a.line.cursor(),
                a.input.clone(),
                a.paused,
                a.cursor,
                a.focus
            ),
            "the box, the pause and the cursor are as they were"
        );
        // the kick room alone
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let mut a = live_app_with(&f);
        wire(
            &mut a,
            r#"{"type":"channel-emotes:changed","platform":"kick","channel":"ex_p5","provider":"7tv"}"#,
        );
        assert_eq!(
            due_soon(&mut a),
            [crate::refresh::key(Platform::Kick, "ex_p5")]
        );
        // a room that is not open, a platform nobody knows and a name that is not a room read nothing
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let mut a = live_app_with(&f);
        for frame in [
            r#"{"type":"channel-emotes:changed","platform":"twitch","channel":"nobody_here","provider":"ffz"}"#,
            r#"{"type":"channel-emotes:changed","platform":"mixer","channel":"x_7","provider":"ffz"}"#,
            r#"{"type":"channel-emotes:changed","platform":"twitch","channel":"../x","provider":"ffz"}"#,
            r#"{"type":"channel-emotes:changed","platform":"twitch","provider":"ffz"}"#,
        ] {
            wire(&mut a, frame);
        }
        assert!(due_soon(&mut a).is_empty());
    }

    #[test]
    fn owners_are_matched_by_name_or_by_their_platform_token() {
        let k = |p, n: &str| crate::refresh::key(p, n);
        let keys = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(is_owner(&k(Platform::Twitch, "X_7"), &[], "x_7"));
        assert!(!is_owner(
            &k(Platform::Twitch, "x_7"),
            &keys(&["twitch:1"]),
            "other"
        ));
        assert!(is_owner(
            &k(Platform::Kick, "some-name"),
            &keys(&["kick:some_name"]),
            "x"
        ));
        assert!(!is_owner(
            &k(Platform::Kick, "some-name"),
            &keys(&["kick:other"]),
            "x"
        ));
        assert!(is_owner(
            &k(Platform::Youtube, "UCabc"),
            &keys(&["ytc:UCabc"]),
            "x"
        ));
        assert!(
            !is_owner(&k(Platform::Youtube, "UCabc"), &keys(&["ytc:ucabc"]), "x"),
            "ids keep their case"
        );
    }

    fn settle(a: &mut App) {
        let t = Instant::now();
        for _ in 0..200 {
            pump_inventory(a, t);
            if !a.inv_busy {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the inventory read never landed");
    }

    #[test]
    fn a_read_that_panics_is_a_read_that_found_nothing_and_it_is_asked_again() {
        use crate::hsauth::testkit::Fake;
        // no scripted answer: the transport panics when asked
        let f = Fake::new(vec![]);
        let mut a = live_app_with(&f);
        pump_inventory(&mut a, Instant::now());
        assert!(a.inv_busy);
        settle(&mut a);
        assert!(!a.inv_busy, "not stuck in flight");
        assert!(a.inv_due > Instant::now(), "and the next read is scheduled");
    }

    #[test]
    fn a_server_without_the_route_leaves_the_yours_tier_empty_and_silent() {
        use crate::hsauth::testkit::Fake;
        // the router's own 404, byte for byte
        let f = Fake::new(vec![Ok((
            404,
            serde_json::json!({"error": "not found", "path": "/api/cli/emotes"}),
        ))]);
        let mut a = live_app_with(&f);
        a.status = None;
        let before = Instant::now();
        pump_inventory(&mut a, before); // starts the read
        settle(&mut a);
        assert!(a.inventory.is_empty());
        assert!(a.status.is_none(), "no error line: {:?}", a.status);
        // and it asks again on the normal cadence, not now and not never
        assert!(a.inv_due > before + refresh::PERIOD / 2);
        assert!(!a.inv_busy);
    }

    #[test]
    fn your_emotes_load_and_replace_on_the_cadence() {
        use crate::hsauth::testkit::Fake;
        let row = |n: &str| {
            serde_json::json!({"emotes":[{"slot_number":1,"custom_name":n,
                "url":"https://cdn.7tv.app/emote/x/1x.webp","source":"7tv","hash":"h"}]})
        };
        let f = Fake::new(vec![
            Ok((200, row("catJAM"))),
            Ok((200, row("catJAM2"))),
            Ok((500, serde_json::json!({"error": "boom"}))),
        ]);
        let mut a = live_app_with(&f);
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        assert_eq!(a.inventory[0].name, "catJAM");
        // not asked again before it is due
        pump_inventory(&mut a, Instant::now());
        assert!(!a.inv_busy);
        a.inv_due = Instant::now();
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        assert_eq!(a.inventory[0].name, "catJAM2");
        // a failed read keeps what is held
        a.inv_due = Instant::now();
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        assert_eq!(a.inventory[0].name, "catJAM2");
    }

    // your emotes changed on another device or the site: read now, not at the next cadence; a change that lands
    // while a read is out reads once more (that read may have started before it)
    #[test]
    fn your_emotes_changed_elsewhere_are_read_now_and_again_when_a_read_was_out() {
        use crate::hsauth::testkit::Fake;
        let row = |n: &str| {
            serde_json::json!({"emotes":[{"slot_number":1,"custom_name":n,
                "url":"https://cdn.7tv.app/emote/x/1x.webp","source":"7tv","hash":"h"}]})
        };
        let f = Fake::new(vec![
            Ok((200, row("old"))),
            Ok((200, row("mid"))),
            Ok((200, row("new"))),
        ]);
        let mut a = live_app_with(&f);
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        assert_eq!(a.inventory[0].name, "old");
        assert!(
            a.inv_due > Instant::now() + refresh::PERIOD / 2,
            "the next read is minutes away"
        );
        inventory_changed(&mut a);
        assert!(a.inv_due <= Instant::now(), "now");
        pump_inventory(&mut a, Instant::now());
        assert!(a.inv_busy);
        // a second change while that read is out: it may have started before the change, so one more follows
        inventory_changed(&mut a);
        settle(&mut a);
        assert_eq!(f.seen.lock().unwrap().len(), 3, "the read, and one more");
        assert_eq!(a.inventory[0].name, "new");
        assert!(
            a.inv_due > Instant::now() + refresh::PERIOD / 2,
            "then back to the cadence"
        );
        // a login-less run has nothing to read
        a.hs = None;
        a.inv_due = Instant::now() + refresh::PERIOD;
        inventory_changed(&mut a);
        assert!(a.inv_due > Instant::now() + refresh::PERIOD / 2);
    }

    // the site's contract: `emote:removed {slot, name, hash?, ver?}`, `emotes:ver {ver}` after every connect,
    // `ver` on the inventory answer. every new field is optional; each frame below is exactly what the server sends
    fn two_rows(ver: Option<u64>) -> serde_json::Value {
        let mut v = serde_json::json!({"emotes":[
            {"slot_number":1,"custom_name":"cards","url":"https://cdn.7tv.app/emote/c/1x.webp","source":"7tv","hash":"hc"},
            {"slot_number":2,"custom_name":"pog","url":"https://cdn.7tv.app/emote/p/1x.webp","source":"7tv","hash":"hp"}]});
        if let Some(n) = ver {
            v["ver"] = n.into();
        }
        v
    }

    fn with_inventory(
        ver: Option<u64>,
        more: Vec<serde_json::Value>,
    ) -> (App, std::sync::Arc<crate::hsauth::testkit::Fake>) {
        let mut answers = vec![Ok((200, two_rows(ver)))];
        answers.extend(more.into_iter().map(|v| Ok((200, v))));
        let f = crate::hsauth::testkit::Fake::new(answers);
        let mut a = live_app_with(&f);
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        (a, f)
    }

    fn names(a: &App) -> Vec<String> {
        a.inv_account.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn a_removal_frame_drops_the_row_at_once_by_hash_else_name_and_a_read_checks() {
        let (mut a, f) = with_inventory(Some(4), vec![two_rows(Some(5))]);
        assert_eq!(names(&a), ["cards", "pog"]);
        assert_eq!(a.special.inv_ver, Some(4));
        // the new frame: a hash
        wire(
            &mut a,
            r#"{"type":"emote:removed","slot":1,"name":"cards","hash":"hc","ver":5}"#,
        );
        assert_eq!(names(&a), ["pog"], "gone before any read");
        assert_eq!(
            a.special.inv_ver,
            Some(4),
            "an event never sets the held version"
        );
        assert!(a.inv_due > Instant::now(), "the check waits a moment");
        assert!(a.inv_due <= Instant::now() + std::time::Duration::from_secs(1));
        // today's frame: no hash, the name
        let (mut b, _) = with_inventory(None, vec![]);
        wire(&mut b, r#"{"type":"emote:removed","slot":2,"name":"pog"}"#);
        assert_eq!(names(&b), ["cards"]);
        // the check read lands and is the truth
        a.inv_due = Instant::now();
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        assert_eq!(f.seen.lock().unwrap().len(), 2);
        assert_eq!(a.special.inv_ver, Some(5));
    }

    #[test]
    fn a_removal_that_names_nothing_we_hold_changes_nothing_but_still_checks() {
        let (mut a, _) = with_inventory(Some(4), vec![]);
        wire(
            &mut a,
            r#"{"type":"emote:removed","emoteId":"01ABC","hardDeleted":true,"ver":5}"#,
        );
        wire(
            &mut a,
            r#"{"type":"emote:removed","slot":9,"name":"nope","hash":"zz"}"#,
        );
        assert_eq!(names(&a), ["cards", "pog"]);
    }

    #[test]
    fn emotes_ver_reads_once_only_when_the_set_moved() {
        let (mut a, f) = with_inventory(Some(4), vec![two_rows(Some(6))]);
        a.inv_due = Instant::now() + refresh::PERIOD;
        // the same version: no request
        wire(&mut a, r#"{"type":"emotes:ver","ver":4}"#);
        assert!(a.inv_due > Instant::now() + refresh::PERIOD / 2);
        // unknown held version at start (no reconnect waiting): nothing
        a.special.inv_ver = None;
        wire(&mut a, r#"{"type":"emotes:ver","ver":9}"#);
        assert!(a.inv_due > Instant::now() + refresh::PERIOD / 2);
        // the same on a reconnect: one read (a read route with no `ver` must not lose the catch-up)
        wait_for_ver(&mut a);
        wire(&mut a, r#"{"type":"emotes:ver","ver":9}"#);
        assert!(a.inv_due <= Instant::now());
        a.inv_due = Instant::now() + refresh::PERIOD;
        // another version: read now, once
        a.special.inv_ver = Some(4);
        wire(&mut a, r#"{"type":"emotes:ver","ver":6}"#);
        assert!(a.inv_due <= Instant::now());
        pump_inventory(&mut a, Instant::now());
        settle(&mut a);
        assert_eq!(f.seen.lock().unwrap().len(), 2);
        assert_eq!(a.special.inv_ver, Some(6));
        // a frame that left the version out (unreadable) is a read too
        a.inv_due = Instant::now() + refresh::PERIOD;
        wire(&mut a, r#"{"type":"emotes:ver"}"#);
        assert!(a.inv_due <= Instant::now());
    }

    #[test]
    fn a_reconnect_waits_for_emotes_ver_and_an_older_server_gets_one_read() {
        let (mut a, _) = with_inventory(Some(4), vec![]);
        a.inv_due = Instant::now() + refresh::PERIOD;
        wait_for_ver(&mut a);
        assert!(a.special.ver_wait.is_some());
        // emotes:ver came and the set did not move: no wait left, no read
        wire(&mut a, r#"{"type":"emotes:ver","ver":4}"#);
        assert!(a.special.ver_wait.is_none());
        assert!(a.inv_due > Instant::now() + refresh::PERIOD / 2);
        // none came: after the wait, one read
        wait_for_ver(&mut a);
        let t = a.special.ver_wait.unwrap();
        assert!(t > Instant::now() + std::time::Duration::from_secs(2));
        pump_inventory(&mut a, t - std::time::Duration::from_millis(1));
        assert!(a.special.ver_wait.is_some(), "not yet");
        pump_inventory(&mut a, t);
        assert!(a.special.ver_wait.is_none());
        assert!(a.inv_busy, "the one read is out");
    }

    // a whisper told in a chat tab once drew a plain word as that channel's emote
    #[test]
    fn a_whisper_or_dm_copy_in_a_chat_tab_reads_the_globals_never_the_room() {
        let mut st = refresh::State::new();
        st.seed(
            refresh::key(Platform::Twitch, "x_7"),
            &room("room-pog"),
            Instant::now(),
        );
        let tab = tab_set(
            &Channel::new("x_7", Platform::Twitch, 10),
            &st,
            &EmoteSet::new(),
        );
        let globals = EmoteSet::new();
        let chat = row(Platform::Twitch, "x_7");
        assert!(
            crate::inline::row_set(&tab, &globals, &chat)
                .get("Pog")
                .is_some(),
            "a chat row there draws the room's"
        );
        for kind in [heatsync_core::TagKind::Whisper, heatsync_core::TagKind::Dm] {
            let mut m = chat.clone();
            m.tags.push(heatsync_core::Tag::new("", kind));
            assert!(
                crate::inline::row_set(&tab, &globals, &m)
                    .get("Pog")
                    .is_none(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_merged_tabs_rows_read_their_own_rooms_emotes() {
        let mut st = refresh::State::new();
        let t = Instant::now();
        st.seed(
            refresh::key(Platform::Twitch, "x_7"),
            &room("twitch-pog"),
            t,
        );
        st.seed(refresh::key(Platform::Kick, "x_7"), &room("kick-pog"), t);
        let mut ch = Channel::new("x_7", Platform::Twitch, 10);
        ch.extra = vec![
            (Platform::Kick, "x_7".into()),
            (Platform::Youtube, "vid".into()),
        ];
        let tab = tab_set(&ch, &st, &EmoteSet::new());
        let url = |m: &Message| tab.for_row(m).get("Pog").map(|e| e.url.clone());
        assert_eq!(
            url(&row(Platform::Twitch, "x_7")).as_deref(),
            Some("twitch-pog")
        );
        assert_eq!(
            url(&row(Platform::Kick, "x_7")).as_deref(),
            Some("kick-pog")
        );
        // no channel id yet: globals only (the set here has none)
        assert_eq!(url(&row(Platform::Youtube, "vid")), None);
        // a plain one-source tab has just its set
        let one = Channel::new("x_7", Platform::Kick, 10);
        let tab = tab_set(&one, &st, &EmoteSet::new());
        assert_eq!(
            tab.for_row(&row(Platform::Kick, "x_7"))
                .get("Pog")
                .map(|e| e.url.as_str()),
            Some("kick-pog")
        );
    }

    #[test]
    fn a_live_7tv_edit_redraws_the_rooms_tabs_and_says_who_did_what() {
        use heatsync_core::stvlive::Delta;
        let stv = |name: &str, id: &str| Emote {
            name: name.into(),
            url: format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            provider: "7tv".into(),
            id: id.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        let mut a = crate::special::tests::app();
        a.channels = vec![
            Channel::new("x_7", Platform::Twitch, 50),
            Channel::new("other", Platform::Twitch, 50),
        ];
        a.emotes = vec![EmoteSet::new().into(), EmoteSet::new().into()];
        let (k, other) = (
            refresh::key(Platform::Twitch, "x_7"),
            refresh::key(Platform::Twitch, "other"),
        );
        let mut set = EmoteSet::from_parts(Vec::new(), vec![stv("Old", "01OLD")]);
        set.set_stv(Some("01SET"));
        let now = Instant::now();
        a.refresh.register(&[k.clone(), other.clone()], now);
        a.refresh.seed(k.clone(), &set, now);
        a.refresh.seed(other, &room("x"), now);
        assert_eq!(
            a.refresh.stv_sets(),
            ["01SET"],
            "the socket hears the room's set"
        );
        let d = Delta {
            add: vec![stv("Pog", "01POG")],
            remove: vec!["01OLD".into()],
            rename: Vec::new(),
            actor: "ModOne".into(),
        };
        stv_edit(&mut a, "01SET", &d);
        assert!(a.emotes[0].get("Pog").is_some() && a.emotes[0].get("Old").is_none());
        let said: Vec<(String, String)> = a.channels[0]
            .messages
            .iter()
            .map(|m| (m.user.clone(), m.note.as_ref().unwrap().what.clone()))
            .collect();
        assert_eq!(
            said,
            [
                ("ModOne".to_string(), "removed 7tv emote Old".to_string()),
                ("ModOne".to_string(), "added 7tv emote Pog".to_string()),
            ]
        );
        assert!(a.channels[0]
            .messages
            .iter()
            .all(|m| m.note.as_ref().unwrap().kind == heatsync_core::NoteKind::Emotes));
        assert!(
            a.channels[1].messages.is_empty(),
            "another room says nothing"
        );
        // heard twice: nothing more said
        stv_edit(&mut a, "01SET", &d);
        assert_eq!(a.channels[0].messages.len(), 2);
        // heatsync's copy is up to an hour old: a read without the edit keeps it laid over
        a.refresh
            .apply(k.clone(), refresh::Outcome::Changed(set.clone(), None), now);
        assert!(a.refresh.room_set(&k).get("Pog").is_some());
        assert_eq!(a.refresh.room_set(&k).stv(), Some("01SET"));
    }

    const UC: &str = "UCaB3_-xyzABC01234567890";

    #[test]
    fn a_youtube_room_has_no_key_until_its_channel_id_is_known() {
        let mut st = refresh::State::new();
        let ch = Channel::new("vid", Platform::Youtube, 10);
        assert!(keys_of(&ch, &st).is_empty(), "no id, no fetch");
        // the tab draws globals meanwhile
        let globals = room("global-pog");
        let tab = tab_set(&ch, &st, &globals);
        assert_eq!(
            tab.for_row(&row(Platform::Youtube, "vid"))
                .get("Pog")
                .map(|e| e.url.as_str()),
            Some("global-pog")
        );
        // the id arrives: the key keeps its case, and the room draws once fetched
        assert!(st.yt.learn("vid", UC));
        let k = keys_of(&ch, &st);
        assert_eq!(k, vec![(Platform::Youtube, UC.to_string())]);
        st.seed(k[0].clone(), &room("yt-pog"), Instant::now());
        let tab = tab_set(&ch, &st, &globals);
        assert_eq!(
            tab.for_row(&row(Platform::Youtube, "vid"))
                .get("Pog")
                .map(|e| e.url.as_str()),
            Some("yt-pog")
        );
    }

    #[test]
    fn a_handle_tab_loads_its_room_once_its_stream_is_known_and_again_for_the_next_one() {
        let mut st = refresh::State::new();
        let ch = Channel::new("@Me_own", Platform::Youtube, 10);
        let globals = room("global-pog");
        let yt = row(Platform::Youtube, "@Me_own");
        let pog = |st: &refresh::State| {
            tab_set(&ch, st, &globals)
                .for_row(&yt)
                .get("Pog")
                .map(|e| e.url.clone())
        };
        // offline: no stream, no room, nothing to look up
        assert!(keys_of(&ch, &st).is_empty());
        assert_eq!(pog(&st).as_deref(), Some("global-pog"));
        // the stream is known (the net thread's youtube:status), then its channel id
        st.yt_video.insert("@me_own".into(), "vidAAAAAAAA".into());
        assert!(keys_of(&ch, &st).is_empty(), "the id is not learned yet");
        assert!(st.yt.learn("vidAAAAAAAA", UC));
        let k = keys_of(&ch, &st);
        assert_eq!(k, vec![(Platform::Youtube, UC.to_string())]);
        st.seed(k[0].clone(), &room("yt-pog"), Instant::now());
        assert_eq!(pog(&st).as_deref(), Some("yt-pog"));
        // the next stream is a new video: looked up again, and the room follows it
        st.yt_video.insert("@me_own".into(), "vidBBBBBBBB".into());
        assert!(keys_of(&ch, &st).is_empty());
        assert!(st.yt.learn("vidBBBBBBBB", UC));
        assert_eq!(keys_of(&ch, &st).len(), 1);
    }

    #[test]
    fn the_open_videos_include_a_handles_stream_and_a_video_tab_and_nothing_else() {
        let mut a = crate::special::tests::app();
        a.channels.clear();
        a.channels
            .push(Channel::new("@Me_own", Platform::Youtube, 10));
        a.channels.push(Channel::new("@off", Platform::Youtube, 10));
        a.channels
            .push(Channel::new("vidCCCCCCCC", Platform::Youtube, 10));
        a.refresh
            .yt_video
            .insert("@me_own".into(), "vidAAAAAAAA".into());
        assert_eq!(open_videos(&a), ["vidAAAAAAAA", "vidCCCCCCCC"]);
    }

    #[test]
    fn a_merged_tabs_youtube_row_reads_its_own_room_once_the_id_lands() {
        let mut st = refresh::State::new();
        let t = Instant::now();
        st.seed(
            refresh::key(Platform::Twitch, "x_7"),
            &room("twitch-pog"),
            t,
        );
        let mut ch = Channel::new("x_7", Platform::Twitch, 10);
        ch.extra = vec![(Platform::Youtube, "vid".into())];
        let globals = room("global-pog");
        let url = |st: &refresh::State, m: &Message| {
            tab_set(&ch, st, &globals)
                .for_row(m)
                .get("Pog")
                .map(|e| e.url.clone())
        };
        let yt = row(Platform::Youtube, "vid");
        assert_eq!(url(&st, &yt).as_deref(), Some("global-pog"));
        st.yt.learn("vid", UC);
        st.seed((Platform::Youtube, UC.to_string()), &room("yt-pog"), t);
        assert_eq!(url(&st, &yt).as_deref(), Some("yt-pog"));
        assert_eq!(
            url(&st, &row(Platform::Twitch, "x_7")).as_deref(),
            Some("twitch-pog")
        );
    }
}
