//! a socket that comes back hands a merged tab three things at once: twitch's `irc:backlog`, kick's
//! backfill and youtube's replay. every line goes in by the time it was said, whichever platform it is
//! from and whichever answer lands first; only what is past the cap goes, oldest first.

use crate::app::{App, Feed};
use crate::net::{forward, ChatEvent};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{proto, Channel, Platform};
use std::sync::mpsc::{channel, Sender};
use std::time::Instant;

/// the three rooms of the merged tab: twitch, kick, youtube.
const ROOM: (&str, &str, &str) = ("x_7", "ex_p5", "vid1");

fn merged(cap: usize) -> (App, Sender<ChatEvent>) {
    let mut a = crate::special::tests::app();
    let (tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
    let mut tab = Channel::new(ROOM.0, Platform::Twitch, cap);
    tab.extra = vec![
        (Platform::Kick, ROOM.1.into()),
        (Platform::Youtube, ROOM.2.into()),
    ];
    a.channels = vec![tab];
    a.emotes = vec![EmoteSet::new().into()];
    a.focus = 0;
    (a, tx)
}

fn frame(a: &mut App, tx: &Sender<ChatEvent>, raw: &str) {
    assert!(forward(proto::parse(raw), tx));
    crate::feed::drain_feed(a);
    crate::feed::settle_paced(a);
}

/// one line said at `ms` (unix ms) by one platform: its id doubles as its text.
#[derive(Clone)]
struct Said {
    id: String,
    platform: Platform,
    ms: u64,
}

fn twitch_row(s: &Said) -> String {
    format!(
        r#"{{"type":"privmsg","id":"{0}","username":"a","content":"{0}","timestamp":{1}}}"#,
        s.id, s.ms
    )
}

fn kick_row(s: &Said) -> String {
    format!(
        r#"{{"channel":"{}","id":"{1}","username":"b","content":"{1}","timestamp":{2}}}"#,
        ROOM.1, s.id, s.ms
    )
}

fn youtube_row(s: &Said) -> String {
    format!(
        r#"{{"type":"text","id":"{0}","user":"c","text":"{0}","timestamp":{1}}}"#,
        s.id, s.ms
    )
}

fn join(rows: Vec<String>) -> String {
    rows.join(",")
}

/// the live frame of one line.
fn live(s: &Said) -> String {
    match s.platform {
        Platform::Twitch => format!(
            r#"{{"type":"irc:message","channel":"{}","message":{}}}"#,
            ROOM.0,
            twitch_row(s)
        ),
        Platform::Kick => format!(r#"{{"type":"kick-chat-message","data":{}}}"#, kick_row(s)),
        _ => format!(
            r#"{{"type":"youtube:chat","videoId":"{}","messages":[{}]}}"#,
            ROOM.2,
            youtube_row(s)
        ),
    }
}

/// what a socket coming back is told: one frame per platform, each a replay.
fn backlog(p: Platform, lines: &[Said]) -> String {
    let of =
        |f: fn(&Said) -> String| join(lines.iter().filter(|s| s.platform == p).map(f).collect());
    match p {
        Platform::Twitch => format!(
            r#"{{"type":"irc:backlog","channel":"{}","messages":[{}]}}"#,
            ROOM.0,
            of(twitch_row)
        ),
        Platform::Kick => format!(
            r#"{{"type":"kick-chat-backfill","channel":"{}","replay":true,"messages":[{}]}}"#,
            ROOM.1,
            of(kick_row)
        ),
        _ => format!(
            r#"{{"type":"youtube:chat","videoId":"{}","replay":true,"messages":[{}]}}"#,
            ROOM.2,
            of(youtube_row)
        ),
    }
}

/// a room's talk: twitch every 410ms, kick every 1.2s, youtube every 1.7s, from `from` seconds to
/// `to` seconds around the drop (each platform on its own few ms, so no two lines tie).
fn room(down_ms: u64) -> Vec<Said> {
    let mut all = Vec::new();
    let mut stream = |p: Platform, tag: &str, every: u64, nudge: u64, from: i64, to: i64| {
        let mut t = from * 1000;
        let mut n = 0;
        while t < to * 1000 {
            all.push(Said {
                id: format!("{tag}{n}"),
                platform: p,
                ms: (down_ms as i64 + t) as u64 + nudge,
            });
            t += every as i64;
            n += 1;
        }
    };
    // twitch's 500-line backlog spans 205s; kick and youtube reach back about as far
    stream(Platform::Twitch, "t", 410, 0, -160, 45);
    stream(Platform::Kick, "k", 1200, 3, -160, 45);
    stream(Platform::Youtube, "y", 1700, 7, -105, 43);
    all.sort_by_key(|s| s.ms);
    let times: std::collections::HashSet<u64> = all.iter().map(|s| s.ms).collect();
    assert_eq!(times.len(), all.len(), "no two lines tie");
    all
}

/// the first place two rows differ, in words (a whole ring printed is no help)
fn same(got: &[String], want: &[String], what: &str) {
    let i = got.iter().zip(want).position(|(g, w)| g != w);
    assert!(
        got == want,
        "{what}: {} drawn, {} wanted, first difference at {i:?}: {:?} vs {:?}",
        got.len(),
        want.len(),
        i.and_then(|i| got.get(i)),
        i.and_then(|i| want.get(i))
    );
}

fn drawn(a: &App) -> Vec<String> {
    a.channels[0]
        .messages
        .iter()
        .map(|m| m.text.clone())
        .collect()
}

/// the whole story: `heard` lines before the drop arrive live, then the three answers in `order`.
fn outage(cap: usize, order: [Platform; 3]) -> (App, Vec<Said>, u64) {
    let down = crate::clock::now_ms().unsigned_abs() - 300_000;
    let (mut a, tx) = merged(cap);
    let all = room(down);
    for s in all.iter().filter(|s| s.ms >= down - 68_000 && s.ms < down) {
        frame(&mut a, &tx, &live(s));
    }
    // the answers hold what was said in the gap and, as the servers do, a good way before it
    let answers: Vec<Said> = all.clone();
    for p in order {
        frame(&mut a, &tx, &backlog(p, &answers));
    }
    (a, all, down)
}

const ORDERS: [[Platform; 3]; 6] = {
    use Platform::{Kick as K, Twitch as T, Youtube as Y};
    [
        [T, K, Y],
        [T, Y, K],
        [K, T, Y],
        [K, Y, T],
        [Y, T, K],
        [Y, K, T],
    ]
};

/// every line asked for is here, in the order it was said, whoever answered first.
#[test]
fn a_reconnect_keeps_every_line_in_time_order_whichever_answer_lands_first() {
    for order in ORDERS {
        let (a, all, _) = outage(2000, order);
        let want: Vec<String> = all.iter().map(|s| s.id.clone()).collect();
        same(
            &drawn(&a),
            &want,
            &format!("answers in the order {order:?}"),
        );
    }
}

/// past the cap the oldest lines go by their time: the newest `cap` lines of what was said stay,
/// every platform's, and no platform is dropped whole.
#[test]
fn a_reconnect_over_the_cap_drops_the_oldest_by_time_never_a_whole_platform() {
    for order in ORDERS {
        let cap = 200;
        let (a, all, down) = outage(cap, order);
        let want: Vec<String> = all[all.len() - cap..]
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let got = drawn(&a);
        same(&got, &want, &format!("answers in the order {order:?}"));
        for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
            let mine = a.channels[0]
                .messages
                .iter()
                .filter(|m| m.platform == p)
                .count();
            assert!(mine > 0, "{p:?} is still drawn");
        }
        // everything said in the gap is kept
        for s in all.iter().filter(|s| s.ms >= down) {
            assert!(got.contains(&s.id), "gap line {} is kept", s.id);
        }
    }
}
