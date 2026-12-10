//! 7tv personal emotes, the wire side. one websocket to 7tv's event api,
//! opened only while personal emotes are on and a twitch tab is open: it hears
//! `entitlement.create|delete` for each open twitch room (which chatters there
//! own a personal set). the sets themselves are read by id with plain http on
//! a second thread. what goes out is a twitch room id and a set id, never a
//! chatter's id and never yours. every frame is hostile input: sizes capped,
//! ids checked (`heatsync_core::entitle`), subscriptions bounded.
//! the app side (what draws, what is kept) is [`crate::personal`].

use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use heatsync_core::cw;
use heatsync_core::emote::Emote;
use heatsync_core::entitle;
use heatsync_core::personal::Ev;
use serde_json::{json, Value};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::Message as WsMsg;

use crate::http;

const URL: &str = "wss://events.7tv.io/v3";
const SETS: &str = "https://7tv.io/v3/emote-sets";
const READ_TIMEOUT: Duration = Duration::from_millis(400);
/// one frame from 7tv is a few hundred bytes; this is far past any real one.
const MAX_FRAME: usize = 256 << 10;
/// a personal set is a handful of emotes; this is far past any real one.
const MAX_BODY: u64 = 1 << 20;
/// twitch rooms listened to (two subscriptions each), whatever 7tv allows.
pub(crate) const MAX_ROOMS: usize = 40;
/// the hello names a heartbeat (45s); three missed and the socket is a zombie.
const DEFAULT_BEAT: Duration = Duration::from_secs(45);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// what the wire threads tell the app.
pub(crate) enum Note {
    Ev(Ev),
    /// a twitch login's room id, or None when it could not be found.
    Room(String, Option<u64>),
}

/// what the app asks the reading thread for.
pub(crate) enum Job {
    Set(Box<str>),
    Room(String),
}

/// both threads. dropping it ends them.
pub(crate) struct Link {
    rooms: Sender<Vec<u64>>,
    jobs: Sender<Job>,
    pub(crate) notes: Receiver<Note>,
}

impl Link {
    pub(crate) fn rooms(&self, ids: Vec<u64>) {
        let _ = self.rooms.send(ids);
    }

    pub(crate) fn job(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

pub(crate) fn spawn() -> Link {
    let (note_tx, notes) = mpsc::channel();
    let (rooms, room_rx) = mpsc::channel();
    let (jobs, job_rx) = mpsc::channel();
    let tx = note_tx.clone();
    thread::spawn(move || listen(room_rx, tx));
    thread::spawn(move || read(job_rx, note_tx));
    Link { rooms, jobs, notes }
}

// ---- the pure half ---------------------------------------------------------

fn frame(op: u8, kind: &str, room: u64) -> String {
    json!({"op": op, "d": {"type": kind,
        "condition": {"ctx": "channel", "platform": "TWITCH", "id": room.to_string()}}})
    .to_string()
}

/// the rooms we hold subscriptions for, and the frames that change them. nothing
/// is sent before the hello (it names how many this socket may hold).
#[derive(Default)]
struct Subs {
    live: HashSet<u64>,
    want: Vec<u64>,
    ready: bool,
    /// subscriptions the hello allows.
    limit: usize,
}

impl Subs {
    fn rooms(&self) -> Vec<u64> {
        let fit = (self.limit / 2).min(MAX_ROOMS);
        self.want.iter().copied().take(fit).collect()
    }

    fn sync(&mut self) -> Vec<String> {
        if !self.ready {
            return Vec::new();
        }
        let now: HashSet<u64> = self.rooms().into_iter().collect();
        let mut out = Vec::new();
        for &r in self.live.difference(&now) {
            out.push(frame(36, "entitlement.create", r));
            out.push(frame(36, "entitlement.delete", r));
        }
        for &r in now.difference(&self.live) {
            out.push(frame(35, "entitlement.create", r));
            out.push(frame(35, "entitlement.delete", r));
        }
        self.live = now;
        out
    }

    fn want(&mut self, mut rooms: Vec<u64>) -> Vec<String> {
        rooms.sort_unstable();
        rooms.dedup();
        self.want = rooms;
        self.sync()
    }

    /// the hello: how many subscriptions we may hold, and the heartbeat.
    fn hello(&mut self, d: Option<&Value>) -> (Vec<String>, Duration) {
        let n = d
            .and_then(|d| d.get("subscription_limit"))
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .map_or(MAX_ROOMS * 2, |n| (n as usize).min(MAX_ROOMS * 2));
        let beat = d
            .and_then(|d| d.get("heartbeat_interval"))
            .and_then(Value::as_u64)
            .map_or(DEFAULT_BEAT, |ms| {
                Duration::from_millis(ms.clamp(5_000, 120_000))
            });
        self.limit = n;
        self.ready = true;
        self.live.clear();
        (self.sync(), beat)
    }
}

/// one dispatch frame -> what it means for personal sets, if anything.
fn dispatch(v: &Value) -> Option<Ev> {
    let d = v.get("d")?;
    entitle::event(d.get("type")?.as_str()?, d.get("body")?)
}

// ---- the socket ------------------------------------------------------------

enum End {
    /// the app dropped the link.
    Closed,
    /// no room left to listen in: sleep until there is one.
    Idle,
    Dropped,
}

fn listen(rooms: Receiver<Vec<u64>>, out: Sender<Note>) {
    let mut want: Vec<u64> = Vec::new();
    let mut backoff = Duration::from_secs(1);
    loop {
        // asleep until there is a room to listen in
        while want.is_empty() {
            match rooms.recv() {
                Ok(r) => want = r,
                Err(_) => return,
            }
        }
        let began = Instant::now();
        match session(&mut want, &rooms, &out) {
            End::Closed => return,
            End::Idle => backoff = Duration::from_secs(1),
            End::Dropped => {
                // what we missed while deaf: every set may have moved on
                if out.send(Note::Ev(Ev::Stale)).is_err() {
                    return;
                }
                if began.elapsed() > Duration::from_secs(30) {
                    backoff = Duration::from_secs(1);
                }
                // wait out the backoff, still taking room changes
                let until = Instant::now() + backoff;
                while let Some(left) = until.checked_duration_since(Instant::now()) {
                    match rooms.recv_timeout(left) {
                        Ok(r) => want = r,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

fn tcp_of(ws: &mut tungstenite::WebSocket<MaybeTlsStream<TcpStream>>) -> Option<&TcpStream> {
    match ws.get_mut() {
        MaybeTlsStream::Plain(s) => Some(s),
        MaybeTlsStream::Rustls(s) => Some(s.get_ref()),
        _ => None,
    }
}

fn session(want: &mut Vec<u64>, rooms: &Receiver<Vec<u64>>, out: &Sender<Note>) -> End {
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let Ok((mut ws, _)) = tungstenite::client::connect_with_config(URL, Some(cfg), 3) else {
        return End::Dropped;
    };
    if let Some(sock) = tcp_of(&mut ws) {
        let _ = sock.set_read_timeout(Some(READ_TIMEOUT));
    }
    let mut subs = Subs::default();
    subs.want(std::mem::take(want));
    let mut beat = DEFAULT_BEAT;
    let mut last_rx = Instant::now();
    loop {
        match ws.read() {
            Ok(WsMsg::Text(t)) => {
                last_rx = Instant::now();
                let Ok(v) = serde_json::from_str::<Value>(t.as_str()) else {
                    continue;
                };
                match v.get("op").and_then(Value::as_u64) {
                    Some(1) if !subs.ready => {
                        let (frames, b) = subs.hello(v.get("d"));
                        beat = b;
                        for f in frames {
                            if ws.send(WsMsg::Text(f.into())).is_err() {
                                *want = subs.want;
                                return End::Dropped;
                            }
                        }
                    }
                    Some(0) => {
                        if let Some(ev) = dispatch(&v) {
                            if out.send(Note::Ev(ev)).is_err() {
                                return End::Closed;
                            }
                        }
                    }
                    // the server asks us to reconnect, or ends the stream
                    Some(4) | Some(7) => {
                        *want = subs.want;
                        return End::Dropped;
                    }
                    _ => {}
                }
            }
            Ok(WsMsg::Ping(p)) => {
                last_rx = Instant::now();
                let _ = ws.send(WsMsg::Pong(p));
            }
            Ok(WsMsg::Close(_)) => {
                *want = subs.want;
                return End::Dropped;
            }
            Ok(_) => last_rx = Instant::now(),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => {
                *want = subs.want;
                return End::Dropped;
            }
        }
        if last_rx.elapsed() > beat * 3 {
            *want = subs.want;
            return End::Dropped;
        }
        // room changes from the app
        loop {
            match rooms.try_recv() {
                Ok(r) => {
                    for f in subs.want(r) {
                        if ws.send(WsMsg::Text(f.into())).is_err() {
                            *want = subs.want;
                            return End::Dropped;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return End::Closed,
            }
        }
        if subs.want.is_empty() {
            let _ = ws.close(None);
            return End::Idle;
        }
    }
}

// ---- the reads -------------------------------------------------------------

fn read(jobs: Receiver<Job>, out: Sender<Note>) {
    while let Ok(job) = jobs.recv() {
        let note = match job {
            Job::Set(id) => set(&id).map(|s| Note::Ev(Ev::Set(id, s))),
            Job::Room(login) => {
                let id = http::twitch_user_id(&login);
                Some(Note::Room(login, id))
            }
        };
        if let Some(n) = note {
            if out.send(n).is_err() {
                return;
            }
        }
    }
}

/// one set, by id: its emotes, or an empty set when 7tv has none by that id (a
/// deleted or never-filled one). None = no answer worth keeping (network, a
/// server error, a body that is not that set): the store asks again later.
fn set(id: &str) -> Option<Vec<Emote>> {
    if !entitle::valid_id(id) {
        return None;
    }
    match http::agent().get(&format!("{SETS}/{id}")).call() {
        Ok(mut r) => {
            let v: Value = r
                .body_mut()
                .with_config()
                .limit(MAX_BODY)
                .read_json()
                .ok()?;
            entitle::set_emotes(&v, id).and_then(clear)
        }
        Err(ureq::Error::StatusCode(404)) => Some(Vec::new()),
        Err(_) => None,
    }
}

/// the set minus what heatsync flags (`/api/emote-flags`, the one batched read of its scan and its
/// moderation). no answer = no set: nothing of it is held or drawn until the read works.
fn clear(emotes: Vec<Emote>) -> Option<Vec<Emote>> {
    let ids = cw::ask_ids(&emotes);
    if ids.is_empty() {
        return Some(Vec::new());
    }
    let answer = http::emote_flags(&ids)?;
    cw::clear(emotes, &answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(frames: &[String]) -> Vec<(u64, String, String)> {
        let mut v: Vec<(u64, String, String)> = frames
            .iter()
            .map(|f| {
                let v: Value = serde_json::from_str(f).unwrap();
                (
                    v["op"].as_u64().unwrap(),
                    v["d"]["type"].as_str().unwrap().to_string(),
                    v["d"]["condition"]["id"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        v.sort();
        v
    }

    fn op(n: u64, kind: &str, room: &str) -> (u64, String, String) {
        (n, kind.to_string(), room.to_string())
    }

    #[test]
    fn nothing_is_sent_before_the_hello_and_then_each_room_gets_two_subscriptions() {
        let mut s = Subs::default();
        assert!(s.want(vec![10, 20]).is_empty());
        let (frames, beat) = s.hello(Some(
            &json!({"heartbeat_interval": 30000, "subscription_limit": 100}),
        ));
        assert_eq!(beat, Duration::from_secs(30));
        assert_eq!(
            sent(&frames),
            [
                op(35, "entitlement.create", "10"),
                op(35, "entitlement.create", "20"),
                op(35, "entitlement.delete", "10"),
                op(35, "entitlement.delete", "20"),
            ]
        );
        // the condition is the twitch room, the same one the desktop listens in
        let v: Value = serde_json::from_str(&frames[0]).unwrap();
        assert_eq!(v["d"]["condition"]["ctx"], "channel");
        assert_eq!(v["d"]["condition"]["platform"], "TWITCH");
    }

    #[test]
    fn a_room_change_sends_only_the_difference() {
        let mut s = Subs::default();
        s.want(vec![10, 20]);
        s.hello(None);
        let f = s.want(vec![20, 30]);
        assert_eq!(
            sent(&f),
            [
                op(35, "entitlement.create", "30"),
                op(35, "entitlement.delete", "30"),
                op(36, "entitlement.create", "10"),
                op(36, "entitlement.delete", "10"),
            ]
        );
        assert!(s.want(vec![20, 30]).is_empty(), "same rooms, nothing sent");
        let f = s.want(Vec::new());
        assert_eq!(f.len(), 4, "every room let go");
    }

    #[test]
    fn rooms_are_bounded_by_our_cap_and_by_what_the_hello_allows() {
        let mut s = Subs::default();
        s.want((1..=100).collect());
        let (f, _) = s.hello(None);
        assert_eq!(f.len(), MAX_ROOMS * 2);
        let mut s = Subs::default();
        s.want((1..=100).collect());
        let (f, _) = s.hello(Some(&json!({"subscription_limit": 6})));
        assert_eq!(f.len(), 6, "three rooms, two each");
        // a hostile limit or beat is clamped, never trusted
        let mut s = Subs::default();
        s.want(vec![1]);
        let (f, beat) = s.hello(Some(
            &json!({"subscription_limit": 1e9, "heartbeat_interval": 1}),
        ));
        assert_eq!(f.len(), 2);
        assert_eq!(beat, Duration::from_secs(5));
    }

    #[test]
    fn a_reconnect_subscribes_afresh() {
        let mut s = Subs::default();
        s.want(vec![10]);
        s.hello(None);
        // the socket died: a new hello on the same state starts from nothing
        let (f, _) = s.hello(None);
        assert_eq!(f.len(), 2);
    }

    #[test]
    fn a_dispatch_is_a_grant_or_nothing() {
        let body = json!({"op": 0, "d": {"type": "entitlement.create", "body": {"id": "0", "kind": 5,
            "object": {"kind": "EMOTE_SET", "ref_id": "SET1", "user": {"connections": [
                {"platform": "TWITCH", "id": "555"}]}}}}});
        assert!(matches!(dispatch(&body), Some(Ev::Grant { .. })));
        let paint = json!({"op": 0, "d": {"type": "entitlement.create", "body": {"object": {"kind": "PAINT"}}}});
        assert!(dispatch(&paint).is_none());
        assert!(dispatch(&json!({"op": 0})).is_none());
        assert!(dispatch(&json!({"op": 0, "d": {"type": 5}})).is_none());
        assert!(
            dispatch(&json!({"op": 0, "d": {"type": "emote_set.update", "body": {}}})).is_none()
        );
    }
}
