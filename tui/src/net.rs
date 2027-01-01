//! live relay client — one blocking WS connection on a background thread (no
//! async runtime). subscribes to every channel, parses frames via core::proto,
//! and streams normalized ChatLines back over an mpsc channel. reconnects with
//! backoff and re-subscribes; a read timeout lets the same thread heartbeat.
//! anon read — no auth needed to consume chat.

use crate::ytnamed::Said;
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use heatsync_core::proto::{self, Event, SpecialLine};
use heatsync_core::streamev::StreamEvents;
use heatsync_core::Platform;
use tungstenite::Message as WsMsg;

const WS_URL: &str = "wss://heatsync.org/ws";
const READ_TIMEOUT: Duration = Duration::from_millis(800);
const HEARTBEAT: Duration = Duration::from_secs(10);
const BACKOFF_MAX: Duration = Duration::from_secs(15);
/// the server answers every heartbeat (10s) with a pong: a line that has said nothing for three beats is dead.
const QUIET: Duration = Duration::from_secs(30);
/// gap between join/part frames — the extension spaces its connect burst 80ms
/// apart so the server's per-handler limits never drop a join. frames wait in
/// a queue and go out one per gap from the read loop, which never blocks.
const FRAME_GAP: Duration = Duration::from_millis(80);

use crate::dial::{self, tcp_of, Backoff};

/// a channel to subscribe to.
pub type Sub = (Platform, String);

/// outbound requests from the app to the WS thread.
pub enum Outbound {
    Chat {
        platform: Platform,
        channel: String,
        text: String,
        /// the send's id, one per typed line (empty = none).
        send_id: String,
    },
    Join {
        platform: Platform,
        channel: String,
    },
    Part {
        platform: Platform,
        channel: String,
    },
    /// the feed tab opened (true) or closed (false) — joins / leaves the site
    /// feed, and is re-joined on every reconnect while on.
    Feed(bool),
    /// ask the account for the tab list it has saved (answered with `multichat:config` or `multichat:none`).
    TabPull,
    /// a login made in another terminal (or none any more): the socket signs in with this one from here on, and
    /// dials again at once.
    Token(Option<String>),
}

/// the app's handle for sending outbound frames.
pub type Tx = mpsc::Sender<Outbound>;

/// what lives from one socket to the next: the id of the last relayed send, and what the socket
/// heard, so a new one can ask for what the old one missed.
#[derive(Default)]
struct Carry {
    req: u64,
    /// the relayed sends (kick, youtube) still waiting for their answer, by `reqId`.
    asked: Asked,
    seen: heatsync_core::resume::Seen,
    /// what each youtube tab was told: a new socket is answered the same again.
    live: crate::ytlive::YtLive,
    connected: crate::ytnamed::Connected,
    /// the joins, leaves and the rest that were queued while no socket was open, kept for the next one in their order
    /// (the chat lines among them were told as not sent, never kept).
    held: std::collections::VecDeque<Outbound>,
    /// the rooms past the socket's ceiling that were told to their tab already (once each, kept through a reconnect).
    full_told: Vec<Sub>,
}

/// the rooms the server refuses on a full socket: the joins past its ceiling, in the order they went out, that
/// `told` does not hold yet (and `told` is kept to those still past it, so a room that gets in and is pushed
/// out again is told again). the "max channels reached" frame names no room, so the ceiling names them.
fn refused_rooms(subs: &[Sub], told: &mut Vec<Sub>) -> Vec<Sub> {
    let past = subs
        .get(heatsync_core::tablegs::SOCKET_ROOMS..)
        .unwrap_or_default();
    told.retain(|t| past.contains(t));
    let fresh: Vec<Sub> = past.iter().filter(|s| !told.contains(s)).cloned().collect();
    told.extend(fresh.iter().cloned());
    fresh
}

/// the relayed sends still waiting for their answer: the `reqId` each went out under and the room it was for.
/// bounded, and an answer that never comes just ages out.
#[derive(Default)]
pub(crate) struct Asked(std::collections::VecDeque<(String, Platform, String)>);

impl Asked {
    const MAX: usize = 64;

    pub(crate) fn note(&mut self, req: u64, p: Platform, room: &str) {
        if self.0.len() >= Self::MAX {
            self.0.pop_front();
        }
        self.0.push_back((req.to_string(), p, room.to_string()));
    }

    /// the room of send `req`, once: an answer is that one send's.
    pub(crate) fn take(&mut self, req: &str) -> Option<(Platform, String)> {
        let i = self.0.iter().position(|(r, ..)| r == req)?;
        self.0.remove(i).map(|(_, p, room)| (p, room))
    }
}

/// spawn the live feed. returns the inbound chat receiver and an outbound sender.
/// the thread runs until the inbound receiver is dropped (app exit). if `token`
/// is set, the thread authenticates on every (re)connect so sends are allowed.
pub fn spawn(subs: Vec<Sub>, token: Option<String>, feed: bool) -> (Receiver<ChatEvent>, Tx) {
    let (tx, rx) = mpsc::channel();
    let (out_tx, out_rx) = mpsc::channel();
    thread::spawn(move || run(subs, token, feed, tx, out_rx));
    (rx, out_tx)
}

/// what the feed reports upward — chat plus connection state for the status bar.
// a line dwarfs the other variants, but they're short-lived and boxing every
// line buys nothing.
#[allow(clippy::large_enum_variant)]
pub enum ChatEvent {
    Line(proto::ChatLine),
    /// the server filed a platform message under a heatsync send (see `heatsync_core::sendfold`).
    Origin {
        platform: Platform,
        id: String,
        sid: String,
        legs: u32,
        chats: u8,
    },
    /// another device of this account sent these words as a heatsync send.
    Announce {
        sid: String,
        text: String,
        at_ms: u64,
    },
    /// a line the server replays (a backlog on every subscribe): drawn like a line, never news.
    Replay(proto::ChatLine),
    /// a mod removed lines (the mod-log note, if any, arrives as a Line).
    Delete(proto::Delete),
    /// which mod did a twitch action (`modlog:action`).
    ModBy(heatsync_core::modlog::Named),
    /// followed channels already live at connect (the server's catch-up).
    FollowLive(Vec<Sub>),
    /// the server's last day of follow events (oldest first, unix ms).
    FollowHistory(Vec<(proto::ChatLine, u64)>),
    /// followed channels' name colours (login → `#rrggbb`).
    FollowColors(Vec<(String, String)>),
    /// a channel pin was set / cleared.
    Pin(Platform, String, Option<heatsync_core::Pin>),
    /// a youtube handle tab's stream resolved to this video (its emote room hangs off it).
    YtVideo {
        key: String,
        video: String,
    },
    /// a youtube `connected` that adds the channel's name or the title (see ytnamed.rs).
    YtNamed(crate::ytnamed::Named),
    /// a youtube feed is up (`connected`) or is not (ended, not live, chat off, a waiting room): the tab's live mark.
    YtLive {
        key: String,
        on: bool,
    },
    /// a youtube feed said it is off the air (not live, ended: `off`) or on it again (connected, upcoming): the
    /// box's [Y] chip is struck while it is off. any other word says nothing.
    YtOff {
        key: String,
        off: bool,
    },
    /// a twitch channel's chat modes (roomstate).
    Room(String, proto::RoomState),
    /// the server refused to join this room: the socket holds the most rooms it may.
    RoomFull(Platform, String),
    /// a mention hit, whisper, DM or feed row for a virtual tab.
    Special(SpecialLine),
    /// your own whisper or dm, told back by the server (`whisper:sent`, `dm:sent`).
    Echo(heatsync_core::social::Echo),
    /// a message in one of your dm threads (`dm:message`), `from` = the sender's heatsync id.
    DmMessage {
        from: String,
        place: proto::DmPlace,
        line: SpecialLine,
    },
    /// a dm was deleted: the row id it has in the whispers tab.
    DmGone(String),
    /// somebody is typing in one of your dm threads: their heatsync id.
    DmTyping(String),
    /// the heatsync id this socket signed in as.
    Me(String),
    /// the picks a heatsync send was filed with, for one line of a room (`chat:refs`).
    Refs {
        platform: Platform,
        channel: String,
        id: String,
        emotes: Vec<heatsync_core::emote::Emote>,
    },
    /// the picks of a line its sender is sending now, told ahead of it (`chat:refs` with no message id).
    PendingRefs {
        platform: Platform,
        channel: String,
        user: String,
        th: String,
        emotes: Vec<heatsync_core::emote::Emote>,
    },
    /// the pictures of a twitch gif-keyboard line of a room (`chat:gif`).
    Gifs {
        channel: String,
        id: String,
        gifs: Vec<heatsync_core::gif::Gif>,
    },
    /// a signed-in sender's word and its picture (`emote:broadcast`), `login` lowercase.
    SenderPick {
        login: String,
        pick: heatsync_core::emote::Emote,
    },
    FeedHeat {
        id: String,
        heat: f64,
    },
    FeedHidden {
        id: String,
    },
    FeedDeleted {
        id: String,
    },
    Connected,
    Disconnected,
    Auth(bool),
    /// the server closed the socket to say the login is over (4001: the session ended or was
    /// revoked, 4003: the account is suspended): the thread reads as a guest from here on
    LoginEnded(Ended),
    /// the tabs the account has saved (`multichat:config`), and its revision.
    Tabs {
        tabs: Vec<Vec<(Platform, String)>>,
        /// every entry of it, as it came (what a write of the list sends back).
        raw: Vec<serde_json::Map<String, serde_json::Value>>,
        rev: Option<f64>,
    },
    /// the account has saved no tabs (the answer to a pull).
    TabsNone,
    SendResult {
        ok: bool,
        error: Option<String>,
        /// the room the answered send went to, when its `reqId` is one this socket sent: the answer is
        /// that send's, not the oldest one waiting.
        room: Option<(Platform, String)>,
    },
    /// a heatsync name color changed (paint-space id).
    Color {
        id: Option<String>,
        names: Vec<String>,
        color: String,
    },
    /// paints changed for these paint-space ids.
    Cosmetic(Vec<String>),
    /// a feed row was edited.
    FeedEdit {
        id: String,
        text: String,
        emotes: Vec<heatsync_core::emote::Emote>,
    },
    /// the account's linked platforms / scopes moved.
    Account,
    /// a streamer changed their emotes (see `Event::EmoteChanged`).
    EmoteChanged {
        keys: Vec<String>,
        username: String,
    },
    /// a room's emote set moved (see `Event::RoomEmotes`).
    RoomEmotes {
        platform: Platform,
        channel: String,
    },
    /// the follow list moved.
    Follows,
    /// a block, a ping rule or the name changed on another device: read the account again.
    AccountSync,
    /// your own emotes changed elsewhere: read the inventory now.
    Inventory,
    /// one of your emotes left the list elsewhere: gone from it now, read again as the check.
    InventoryRemoved {
        hash: Option<String>,
        name: Option<String>,
    },
    /// the account's emote-set counter, right after every connect.
    EmoteVer(Option<u64>),
    /// the site changed these settings keys.
    SettingsPatch(Vec<String>),
    /// an emote was blocked on another device.
    EmoteBlocked,
    /// a block key was dropped on another device.
    EmoteUnblocked(String),
    /// the account's blocks were cleared on another device.
    EmoteBlocksCleared,
    /// a moderator warned this account (the reason).
    Warned(String),
    /// automod is holding a message in a room a moderator watches.
    Held {
        room: String,
        row: heatsync_core::modpanel::lists::Row,
    },
    /// a held message was settled by anyone.
    HeldSettled {
        room: String,
        id: String,
    },
    /// a mute changed on another device.
    Mute(heatsync_core::people::Push),
}

/// hand one parsed frame upward. false = the receiver is gone.
pub(crate) fn forward(ev: Event, tx: &Sender<ChatEvent>) -> bool {
    match ev {
        Event::Chat(l) => {
            crate::sharedname::learn(&l.extra.shared);
            tx.send(ChatEvent::Line(l)).is_ok()
        }
        // a went-live never replays from a backfill (it was shown when it happened).
        Event::Backfill(lines) => lines
            .into_iter()
            .filter(|l| StreamEvents::replay_keeps(l, None))
            .all(|l| tx.send(ChatEvent::Replay(l)).is_ok()),
        Event::Delete { line, del } => {
            // a removal the relay replays from before is struck through, with no row saying it again
            let now = crate::clock::now_secs();
            let line = line.filter(|l| !proto::stale_removal(l, now));
            line.is_none_or(|l| tx.send(ChatEvent::Line(l)).is_ok())
                && tx.send(ChatEvent::Delete(del)).is_ok()
        }
        Event::ModBy(n) => tx.send(ChatEvent::ModBy(n)).is_ok(),
        Event::Special(s) => tx.send(ChatEvent::Special(s)).is_ok(),
        Event::Echo(e) => tx.send(ChatEvent::Echo(e)).is_ok(),
        Event::DmMessage { from, place, line } => {
            tx.send(ChatEvent::DmMessage { from, place, line }).is_ok()
        }
        Event::DmGone(id) => tx.send(ChatEvent::DmGone(id)).is_ok(),
        Event::DmTyping(id) => tx.send(ChatEvent::DmTyping(id)).is_ok(),
        Event::Me(id) => tx.send(ChatEvent::Me(id)).is_ok(),
        Event::Refs {
            platform,
            channel,
            id,
            emotes,
        } => tx
            .send(ChatEvent::Refs {
                platform,
                channel,
                id,
                emotes,
            })
            .is_ok(),
        Event::PendingRefs {
            platform,
            channel,
            user,
            th,
            emotes,
        } => tx
            .send(ChatEvent::PendingRefs {
                platform,
                channel,
                user,
                th,
                emotes,
            })
            .is_ok(),
        Event::Gifs { channel, id, gifs } => tx.send(ChatEvent::Gifs { channel, id, gifs }).is_ok(),
        Event::SenderPick { login, pick } => tx.send(ChatEvent::SenderPick { login, pick }).is_ok(),
        Event::FeedHeat { id, heat } => tx.send(ChatEvent::FeedHeat { id, heat }).is_ok(),
        Event::FeedHidden { id } => tx.send(ChatEvent::FeedHidden { id }).is_ok(),
        Event::FeedDeleted { id } => tx.send(ChatEvent::FeedDeleted { id }).is_ok(),
        Event::Batch(es) => es.into_iter().all(|e| forward(e, tx)),
        Event::Auth(ok) => {
            let _ = tx.send(ChatEvent::Auth(ok));
            true
        }
        Event::SendResult { ok, error, .. } => {
            let _ = tx.send(ChatEvent::SendResult {
                ok,
                error,
                room: None,
            });
            true
        }
        Event::Color { id, names, color } => tx.send(ChatEvent::Color { id, names, color }).is_ok(),
        Event::Cosmetic(ids) => tx.send(ChatEvent::Cosmetic(ids)).is_ok(),
        Event::FeedEdit { id, text, emotes } => {
            tx.send(ChatEvent::FeedEdit { id, text, emotes }).is_ok()
        }
        Event::Origin {
            platform,
            id,
            sid,
            legs,
            chats,
        } => tx
            .send(ChatEvent::Origin {
                platform,
                id,
                sid,
                legs,
                chats,
            })
            .is_ok(),
        Event::Announce { sid, text, at_ms } => {
            tx.send(ChatEvent::Announce { sid, text, at_ms }).is_ok()
        }
        Event::Account => tx.send(ChatEvent::Account).is_ok(),
        Event::EmoteChanged { keys, username } => {
            tx.send(ChatEvent::EmoteChanged { keys, username }).is_ok()
        }
        Event::RoomEmotes { platform, channel } => {
            tx.send(ChatEvent::RoomEmotes { platform, channel }).is_ok()
        }
        Event::Follows => tx.send(ChatEvent::Follows).is_ok(),
        Event::AccountSync => tx.send(ChatEvent::AccountSync).is_ok(),
        Event::Inventory => tx.send(ChatEvent::Inventory).is_ok(),
        Event::InventoryRemoved { hash, name } => {
            tx.send(ChatEvent::InventoryRemoved { hash, name }).is_ok()
        }
        Event::EmoteVer(v) => tx.send(ChatEvent::EmoteVer(v)).is_ok(),
        Event::SettingsPatch(k) => tx.send(ChatEvent::SettingsPatch(k)).is_ok(),
        Event::EmoteBlocked => tx.send(ChatEvent::EmoteBlocked).is_ok(),
        Event::Tabs { tabs, raw, rev } => tx.send(ChatEvent::Tabs { tabs, raw, rev }).is_ok(),
        Event::TabsNone => tx.send(ChatEvent::TabsNone).is_ok(),
        Event::EmoteUnblocked(k) => tx.send(ChatEvent::EmoteUnblocked(k)).is_ok(),
        Event::EmoteBlocksCleared => tx.send(ChatEvent::EmoteBlocksCleared).is_ok(),
        Event::Warned(r) => tx.send(ChatEvent::Warned(r)).is_ok(),
        Event::Held { room, row } => tx.send(ChatEvent::Held { room, row }).is_ok(),
        Event::HeldSettled { room, id } => tx.send(ChatEvent::HeldSettled { room, id }).is_ok(),
        Event::Mute(m) => tx.send(ChatEvent::Mute(m)).is_ok(),
        Event::FollowLive(v) => tx.send(ChatEvent::FollowLive(v)).is_ok(),
        Event::FollowHistory(h) => tx.send(ChatEvent::FollowHistory(h)).is_ok(),
        Event::FollowColors(c) => tx.send(ChatEvent::FollowColors(c)).is_ok(),
        Event::Pin(p, c, pin) => tx.send(ChatEvent::Pin(p, c, pin)).is_ok(),
        Event::Room(c, r) => tx.send(ChatEvent::Room(c, r)).is_ok(),
        Event::YtStatus { line, .. } => line.is_none_or(|l| tx.send(ChatEvent::Line(l)).is_ok()),
        Event::Pong | Event::RoomsFull | Event::Ignore => true,
    }
}

/// a kick line that is the relay's answer to what the socket asked it after a drop is history, like twitch's
/// backlog: drawn where its time puts it, never ringing.
pub(crate) fn answers(seen: &heatsync_core::resume::Seen, ev: Event, now_ms: u64) -> Event {
    match ev {
        Event::Chat(l) if seen.answer(&l, now_ms) => Event::Backfill(vec![l]),
        Event::Batch(es) => {
            Event::Batch(es.into_iter().map(|e| answers(seen, e, now_ms)).collect())
        }
        ev => ev,
    }
}

/// the lines in a frame move what the socket knows it has heard.
fn note_lines(seen: &mut heatsync_core::resume::Seen, ev: &Event) {
    match ev {
        Event::Chat(l) => seen.line(l),
        Event::Backfill(ls) => ls.iter().for_each(|l| seen.line(l)),
        Event::Batch(es) => es.iter().for_each(|e| note_lines(seen, e)),
        _ => {}
    }
}

/// why the server ended a login, from the socket's close code
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// 4001: the session expired or was revoked
    Session,
    /// 4003: the account is banned or suspended
    Suspended,
}

/// the close codes the relay uses to end a login (`ws-handlers.ts`, `ws-connections.ts`)
fn ended(code: u16) -> Option<Ended> {
    match code {
        4001 => Some(Ended::Session),
        4003 => Some(Ended::Suspended),
        _ => None,
    }
}

fn run(
    mut subs: Vec<Sub>,
    mut token: Option<String>,
    mut feed: bool,
    tx: Sender<ChatEvent>,
    out: Receiver<Outbound>,
) {
    let mut backoff = Backoff::new(BACKOFF_MAX);
    let mut carry = Carry::default();
    loop {
        let began = Instant::now();
        match session(
            &mut subs,
            &token,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (WS_URL, QUIET),
        ) {
            // receiver gone → app closed, stop the thread.
            SessionEnd::ReceiverGone => return,
            SessionEnd::Dropped => {
                let _ = tx.send(ChatEvent::Disconnected);
                if !refuse_stale(&out, &mut carry, &tx) {
                    return;
                }
                thread::sleep(backoff.wait(began.elapsed()));
            }
            // a login made in another terminal: straight back in with it, nothing to wait out
            SessionEnd::Login(t) => {
                token = t;
                if tx.send(ChatEvent::Disconnected).is_err() {
                    return;
                }
            }
            // the server said the login is over: the same token would be turned away every time,
            // so come back as a guest (rooms and feed still read) and say so once
            SessionEnd::LoginEnded(why) => {
                token = None;
                if tx.send(ChatEvent::LoginEnded(why)).is_err() {
                    return;
                }
                let _ = tx.send(ChatEvent::Disconnected);
                if !refuse_stale(&out, &mut carry, &tx) {
                    return;
                }
                thread::sleep(backoff.wait(began.elapsed()));
            }
        }
    }
}

/// what a youtube status says of the live mark: `connected` is on, a stream that is over, not there or only
/// waiting is off, anything else (an error, a busy server) says nothing either way.
fn yt_on(status: &str) -> Option<bool> {
    match status {
        "connected" => Some(true),
        "ended" | "not-live" | "chat-off" | "upcoming" => Some(false),
        _ => None,
    }
}

/// what a youtube status says of the feed being off the air: not live or ended is, connected or upcoming is not,
/// anything else (chat off, an error, a busy server) says nothing either way.
fn yt_off(status: &str) -> Option<bool> {
    match status {
        "not-live" | "ended" => Some(true),
        "connected" | "upcoming" => Some(false),
        _ => None,
    }
}

enum SessionEnd {
    ReceiverGone,
    Dropped,
    LoginEnded(Ended),
    /// the app took a login from another terminal: dial again with it.
    Login(Option<String>),
}

/// a chat line the socket could not write: it never left, so it is said plainly (the stand-in row says "not sent"
/// and the words come back to the box) and the session ends to dial again. never kept to go out later.
fn send_lost(tx: &Sender<ChatEvent>, platform: Platform, channel: &str) -> SessionEnd {
    let sent = tx.send(ChatEvent::SendResult {
        ok: false,
        error: Some(heatsync_core::i18n::tr("hsauth.err_offline").to_string()),
        room: Some((platform, channel.to_string())),
    });
    if sent.is_err() {
        return SessionEnd::ReceiverGone;
    }
    SessionEnd::Dropped
}

/// what was queued for the relay while no socket was open: a chat line typed in that time is stale (the person was
/// told the line is down and may have typed it again), so it is never sent late and never twice: each is told as not
/// sent, naming its room, and the words come back to the box. the rest (joins, leaves, the feed) waits for the next
/// socket in order. false = the app is gone.
fn refuse_stale(out: &Receiver<Outbound>, carry: &mut Carry, tx: &Sender<ChatEvent>) -> bool {
    while let Ok(o) = out.try_recv() {
        match o {
            // no twitch line is ever queued here: it goes over twitch's own socket (`twitch_tx`), which tells its own loss
            // (input/send.rs builds an `Outbound::Chat` for kick and youtube only)
            Outbound::Chat {
                platform: Platform::Twitch,
                ..
            } => {}
            Outbound::Chat {
                platform, channel, ..
            } => {
                if matches!(send_lost(tx, platform, &channel), SessionEnd::ReceiverGone) {
                    return false;
                }
            }
            other => carry.held.push_back(other),
        }
    }
    true
}

fn session(
    subs: &mut Vec<Sub>,
    token: &Option<String>,
    feed: &mut bool,
    tx: &Sender<ChatEvent>,
    out: &Receiver<Outbound>,
    carry: &mut Carry,
    (url, quiet): (&str, Duration),
) -> SessionEnd {
    // what was typed while the line was down (and through the wait) is told, not sent
    if !refuse_stale(out, carry, tx) {
        return SessionEnd::ReceiverGone;
    }
    let Ok(mut ws) = dial::dial(url, None, dial::DIAL) else {
        return SessionEnd::Dropped;
    };
    // non-blocking-ish reads so we can heartbeat + drain sends from one thread.
    if let Some(sock) = tcp_of(&mut ws) {
        let _ = sock.set_read_timeout(Some(READ_TIMEOUT));
    }
    let cli = token.as_deref().is_some_and(|t| t.starts_with("hscli_"));
    if crate::followtrace::on() {
        crate::followtrace::note(&format!("socket up token_sent={}", token.is_some()));
    }
    // authenticate first (required before any send is accepted).
    if let Some(t) = token {
        if ws.send(WsMsg::Text(proto::authenticate(t).into())).is_err() {
            return SessionEnd::Dropped;
        }
    }
    // resubscribe through the paced queue, not inline: 20+ tabs would stall
    // the loop (pings, heartbeat) for seconds.
    let mut queue: VecDeque<String> = subs.iter().flat_map(|(p, c)| proto::join(*p, c)).collect();
    let mut fast = false;
    let mut last_frame = Instant::now();
    // the server forgets feed joins when the socket drops — re-join.
    if *feed {
        queue.push_back(proto::feed_join());
    }
    // and what the twitch rooms said while there was no socket is asked for, once they are joined again
    queue.extend(carry.seen.asks(subs));
    carry
        .seen
        .asked(subs, crate::clock::now_ms().unsigned_abs());
    if tx.send(ChatEvent::Connected).is_err() {
        return SessionEnd::ReceiverGone;
    }

    let mut frame_log = std::env::var_os("HS_DEBUG_FRAMES").and_then(|p| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .ok()
    });
    let mut last_hb = Instant::now();
    let mut last_rx = Instant::now();
    let mut wake = dial::Wake::new();
    carry.live.reconnect();
    loop {
        // the machine slept: this line was dropped by the server long ago, whatever its quiet timer says
        if wake.slept() {
            return SessionEnd::Dropped;
        }
        // wake at the queue's cadence while frames wait, idle cadence otherwise.
        if fast == queue.is_empty() {
            fast = !queue.is_empty();
            if let Some(sock) = tcp_of(&mut ws) {
                let _ = sock.set_read_timeout(Some(if fast { FRAME_GAP } else { READ_TIMEOUT }));
            }
        }
        match ws.read() {
            Ok(WsMsg::Text(t)) => {
                last_rx = Instant::now();
                carry.seen.heard(crate::clock::now_ms().unsigned_abs());
                if crate::followtrace::on() {
                    crate::followtrace::frame(t.as_str());
                }
                let ev = proto::parse(t.as_str());
                if let Some(f) = frame_log.as_mut() {
                    log_frame(f, t.as_str(), &ev);
                }
                // a handle's status line shows once per change, and its video is remembered
                let ev = match ev {
                    proto::Event::YtStatus {
                        key,
                        video,
                        status,
                        owner,
                        title,
                        line,
                    } => {
                        if let Some(on) = yt_on(&status) {
                            if tx
                                .send(ChatEvent::YtLive {
                                    key: key.clone(),
                                    on,
                                })
                                .is_err()
                            {
                                return SessionEnd::ReceiverGone;
                            }
                        }
                        if let Some(off) = yt_off(&status) {
                            if tx
                                .send(ChatEvent::YtOff {
                                    key: key.clone(),
                                    off,
                                })
                                .is_err()
                            {
                                return SessionEnd::ReceiverGone;
                            }
                        }
                        let show = carry.live.note(&key, &video, &status, Instant::now());
                        // a `connected` is told once, and told better when the name comes after: it
                        // goes the relabelling way, which also labels the tab with the channel's name
                        let said = carry.connected.judge(&key, &status, &video, &owner, &title);
                        let (named, owner, title) = match said {
                            Said::Line if status == "connected" => (Some(None), owner, title),
                            Said::Named { was, owner, title } => (Some(Some(was)), owner, title),
                            Said::Line | Said::Nothing => (None, owner, title),
                        };
                        let show = show && status != "connected";
                        if matches!(status.as_str(), "connected" | "upcoming")
                            && !video.is_empty()
                            && heatsync_core::ytname::kind(&key)
                                != heatsync_core::ytname::Kind::Video
                            && tx
                                .send(ChatEvent::YtVideo {
                                    key: key.clone(),
                                    video: video.clone(),
                                })
                                .is_err()
                        {
                            return SessionEnd::ReceiverGone;
                        }
                        if let Some(was) = named {
                            let named = crate::ytnamed::Named {
                                key,
                                was,
                                owner,
                                title,
                                line,
                            };
                            if tx.send(ChatEvent::YtNamed(named)).is_err() {
                                return SessionEnd::ReceiverGone;
                            }
                            proto::Event::Ignore
                        } else {
                            line.filter(|_| show)
                                .map_or(proto::Event::Ignore, proto::Event::Chat)
                        }
                    }
                    other => other,
                };
                // an answer to a send goes up with the room its `reqId` names
                let ev = match ev {
                    proto::Event::SendResult { ok, error, req } => {
                        let room = req.and_then(|r| carry.asked.take(&r));
                        if tx.send(ChatEvent::SendResult { ok, error, room }).is_err() {
                            return SessionEnd::ReceiverGone;
                        }
                        proto::Event::Ignore
                    }
                    other => other,
                };
                // a full socket refused a join: the rooms past its ceiling are told to their tabs, once each
                if matches!(ev, proto::Event::RoomsFull) {
                    for (p, c) in refused_rooms(subs, &mut carry.full_told) {
                        if tx.send(ChatEvent::RoomFull(p, c)).is_err() {
                            return SessionEnd::ReceiverGone;
                        }
                    }
                }
                let ev = answers(&carry.seen, ev, crate::clock::now_ms().unsigned_abs());
                note_lines(&mut carry.seen, &ev);
                if !forward(ev, tx) {
                    return SessionEnd::ReceiverGone;
                }
            }
            Ok(WsMsg::Ping(p)) => {
                last_rx = Instant::now();
                let _ = ws.send(WsMsg::Pong(p));
            }
            Ok(WsMsg::Close(frame)) => {
                let why = frame.and_then(|f| ended(u16::from(f.code)));
                return match why {
                    // only a login that was sent can have ended
                    Some(w) if token.is_some() => SessionEnd::LoginEnded(w),
                    _ => SessionEnd::Dropped,
                };
            }
            Ok(_) => last_rx = Instant::now(),
            // read timeout / would-block → not an error, go drain sends + heartbeat.
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return SessionEnd::Dropped,
        }
        // a line that has said nothing for this long is dead, whatever the kernel still believes
        if last_rx.elapsed() > quiet {
            return SessionEnd::Dropped;
        }

        // drain queued outbound requests.
        while let Some(o) = carry.held.pop_front().or_else(|| out.try_recv().ok()) {
            // a terminal login's socket may only join, leave and heartbeat —
            // the server refuses chat frames on it, so they never go out.
            if cli && matches!(o, Outbound::Chat { .. }) {
                continue;
            }
            // chat goes out at once; only join/part frames wait their turn.
            let frames = match o {
                Outbound::Chat {
                    platform: Platform::Kick,
                    channel,
                    text,
                    send_id,
                } => {
                    carry.req += 1;
                    carry.asked.note(carry.req, Platform::Kick, &channel);
                    if ws
                        .send(WsMsg::Text(
                            proto::send_kick(&channel, &text, carry.req, &send_id).into(),
                        ))
                        .is_err()
                    {
                        return send_lost(tx, Platform::Kick, &channel);
                    }
                    continue;
                }
                Outbound::Chat {
                    platform: Platform::Youtube,
                    channel,
                    text,
                    send_id,
                } => {
                    // a handle sends to the stream it is showing now; none = nobody to hear it
                    let Some(video) = carry.live.video(&channel) else {
                        let error = Some(heatsync_core::i18n::tr("proto.yt_not_live").to_string());
                        let room = Some((Platform::Youtube, channel.to_string()));
                        if tx
                            .send(ChatEvent::SendResult {
                                ok: false,
                                error,
                                room,
                            })
                            .is_err()
                        {
                            return SessionEnd::ReceiverGone;
                        }
                        continue;
                    };
                    carry.req += 1;
                    carry.asked.note(carry.req, Platform::Youtube, &channel);
                    if ws
                        .send(WsMsg::Text(
                            proto::send_youtube(video, &text, carry.req, &send_id).into(),
                        ))
                        .is_err()
                    {
                        return send_lost(tx, Platform::Youtube, &channel);
                    }
                    continue;
                }
                // twitch has no relay send path — silently drop.
                Outbound::Chat {
                    platform: Platform::Twitch,
                    ..
                } => continue,
                Outbound::Join { platform, channel } => {
                    if !subs.iter().any(|(p, c)| *p == platform && c == &channel) {
                        subs.push((platform, channel.clone()));
                        // a room joined fresh is asked from nothing: what an earlier stay heard is not its gap
                        carry.seen.forget_kick(&channel);
                    }
                    proto::join(platform, &channel)
                }
                Outbound::Part { platform, channel } => {
                    subs.retain(|(p, c)| !(*p == platform && c == &channel));
                    if platform == Platform::Kick {
                        carry.seen.forget_kick(&channel);
                    }
                    if platform == Platform::Youtube {
                        carry.connected.forget(&channel);
                        carry
                            .live
                            .leave(&channel)
                            .map(|v| proto::part_video(&v))
                            .into_iter()
                            .collect()
                    } else {
                        proto::part(platform, &channel)
                    }
                }
                Outbound::TabPull => vec![proto::tab_pull(true)],
                Outbound::Token(t) => return SessionEnd::Login(t),
                Outbound::Feed(on) => {
                    *feed = on;
                    vec![if on {
                        proto::feed_join()
                    } else {
                        proto::feed_leave()
                    }]
                }
            };
            queue.extend(frames);
        }

        // a handle that is not live is asked again now and then: it lights up by itself
        let open: Vec<&str> = subs
            .iter()
            .filter(|(p, _)| *p == Platform::Youtube)
            .map(|(_, c)| c.as_str())
            .collect();
        if let Some(name) = carry.live.due(&open, Instant::now()) {
            queue.extend(proto::join(Platform::Youtube, &name));
        }

        if last_frame.elapsed() >= FRAME_GAP {
            if let Some(f) = queue.pop_front() {
                if ws.send(WsMsg::Text(f.into())).is_err() {
                    return SessionEnd::Dropped;
                }
                last_frame = Instant::now();
            }
        }

        if last_hb.elapsed() >= HEARTBEAT {
            if ws.send(WsMsg::Text(proto::heartbeat().into())).is_err() {
                return SessionEnd::Dropped;
            }
            last_hb = Instant::now();
        }
    }
}

/// `HS_DEBUG_FRAMES=<path>`: one line per inbound frame — its type, whether we
/// understood it, and the server's words for an error frame.
fn log_frame(f: &mut std::fs::File, raw: &str, ev: &Event) {
    use std::io::Write;
    let v: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("?");
    let sub = v
        .get("message")
        .and_then(|m| m.get("type"))
        .and_then(|t| t.as_str())
        .map(|t| format!("/{t}"))
        .unwrap_or_default();
    let words = if ty == "error" {
        v.get("message").and_then(|m| m.as_str()).unwrap_or("")
    } else {
        ""
    };
    let seen = if matches!(ev, Event::Ignore) {
        "ignored"
    } else {
        "ok"
    };
    let _ = writeln!(f, "{ty}{sub}\t{seen}\t{words}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// run one session against `url` on its own thread; its end comes back on the channel.
    fn session_on(
        url: String,
        quiet: Duration,
    ) -> (Receiver<SessionEnd>, Receiver<ChatEvent>, Sender<Outbound>) {
        let (tx, events) = mpsc::channel();
        let (out_tx, out) = mpsc::channel();
        let (end_tx, end) = mpsc::channel();
        thread::spawn(move || {
            let (mut subs, mut feed, mut carry) = (Vec::new(), false, Carry::default());
            let e = session(
                &mut subs,
                &None,
                &mut feed,
                &tx,
                &out,
                &mut carry,
                (&url, quiet),
            );
            let _ = end_tx.send(e);
        });
        (end, events, out_tx)
    }

    // restart, reconnect, sleep, lost network: a line the socket could not write is told as not sent, naming its
    // room, so the row says so and the words come back to the box, and the session ends to dial again
    #[test]
    fn a_chat_line_the_socket_could_not_write_is_told_as_not_sent() {
        let (tx, events) = mpsc::channel();
        assert!(matches!(
            send_lost(&tx, Platform::Kick, "ex_p5"),
            SessionEnd::Dropped
        ));
        match events.try_recv() {
            Ok(ChatEvent::SendResult { ok, error, room }) => {
                assert!(!ok);
                assert_eq!(
                    error.as_deref(),
                    Some(heatsync_core::i18n::tr("hsauth.err_offline"))
                );
                assert_eq!(room, Some((Platform::Kick, "ex_p5".to_string())));
            }
            _ => panic!("a line lost on the socket must be told"),
        }
        drop(events);
        assert!(matches!(
            send_lost(&tx, Platform::Youtube, "@h"),
            SessionEnd::ReceiverGone
        ));
    }

    // restart, reconnect, sleep, lost network: a chat line queued for the relay while no socket was open is told as
    // not sent, in its room, and never goes out on the next socket, late or twice; the joins queued beside it still happen
    #[test]
    fn a_relay_line_queued_while_no_socket_was_open_is_told_not_sent_and_never_goes_out_late() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            ws.get_mut()
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut sent = Vec::new();
            while let Ok(WsMsg::Text(t)) = ws.read() {
                sent.push(t.to_string());
            }
            sent
        });
        let (tx, events) = mpsc::channel();
        let (out_tx, out) = mpsc::channel();
        let chat = |platform, channel: &str, text: &str| Outbound::Chat {
            platform,
            channel: channel.into(),
            text: text.into(),
            send_id: "s1".into(),
        };
        out_tx
            .send(chat(Platform::Kick, "ex_p5", "late kick line"))
            .unwrap();
        out_tx
            .send(Outbound::Join {
                platform: Platform::Kick,
                channel: "ex_p6".into(),
            })
            .unwrap();
        out_tx
            .send(chat(Platform::Youtube, "@h", "late yt line"))
            .unwrap();
        let (mut subs, mut feed, mut carry) = (Vec::new(), false, Carry::default());
        let end = session(
            &mut subs,
            &None,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (&url, Duration::from_millis(1500)),
        );
        assert!(matches!(end, SessionEnd::Dropped));
        let sent = server.join().unwrap().join(" ");
        assert!(
            !sent.contains("late kick line") && !sent.contains("late yt line"),
            "{sent}"
        );
        assert!(
            subs.contains(&(Platform::Kick, "ex_p6".to_string())),
            "the join beside them still happens: {subs:?}"
        );
        let told: Vec<_> = events
            .try_iter()
            .filter_map(|e| match e {
                ChatEvent::SendResult {
                    ok: false, room, ..
                } => room,
                _ => None,
            })
            .collect();
        assert_eq!(
            told,
            [
                (Platform::Kick, "ex_p5".to_string()),
                (Platform::Youtube, "@h".to_string())
            ]
        );
    }

    // a socket that drops comes back, joins its rooms and asks each twitch room for what it said
    // meanwhile; the answer is drawn as replayed lines. a socket's first connect asks nothing.
    #[test]
    fn a_socket_that_comes_back_asks_for_what_the_room_said_and_hears_the_answer() {
        let one = TcpListener::bind("127.0.0.1:0").unwrap();
        let url1 = format!("ws://{}/", one.local_addr().unwrap());
        let two = TcpListener::bind("127.0.0.1:0").unwrap();
        let url2 = format!("ws://{}/", two.local_addr().unwrap());
        // the first socket: reads what the client sends for a moment (a first connect resumes nothing),
        // says one line of the room, and closes
        let first = thread::spawn(move || {
            let (s, _) = one.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            ws.get_mut()
                .set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let mut sent = Vec::new();
            while let Ok(WsMsg::Text(t)) = ws.read() {
                sent.push(t.to_string());
            }
            let line = r#"{"type":"irc:message","channel":"x_7","message":{"type":"privmsg","id":"m1","username":"amy","content":"before the drop","timestamp":1700000050000}}"#;
            ws.send(WsMsg::Text(line.into())).unwrap();
            thread::sleep(Duration::from_millis(100));
            let _ = ws.close(None);
            let _ = ws.flush();
            sent
        });
        // the second: collects what the client sends until it has asked, then answers with a backlog
        let second = thread::spawn(move || {
            let (s, _) = two.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            let mut sent = Vec::new();
            while let Ok(m) = ws.read() {
                if let WsMsg::Text(t) = m {
                    sent.push(t.to_string());
                    if t.contains("irc:resume") {
                        break;
                    }
                }
            }
            let back = r#"{"type":"irc:backlog","channel":"x_7","messages":[
                {"type":"privmsg","id":"m1","username":"amy","content":"before the drop","timestamp":1700000050000},
                {"type":"privmsg","id":"m2","username":"bob","content":"while it was down","timestamp":1700000060000},
                {"type":"clearmsg","id":"m3","username":"bob","timestamp":1700000061000}]}"#;
            ws.send(WsMsg::Text(back.into())).unwrap();
            thread::sleep(Duration::from_millis(300));
            let _ = ws.close(None);
            let _ = ws.flush();
            sent
        });
        let (tx, events) = mpsc::channel();
        let (_out_tx, out) = mpsc::channel();
        let mut subs = vec![
            (Platform::Twitch, "x_7".to_string()),
            (Platform::Kick, "ex_p5".to_string()),
        ];
        let (mut feed, mut carry) = (false, Carry::default());
        let q = Duration::from_secs(5);
        let e = session(
            &mut subs,
            &None,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (&url1, q),
        );
        assert!(matches!(e, SessionEnd::Dropped));
        let _ = session(
            &mut subs,
            &None,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (&url2, q),
        );
        let first = first.join().unwrap();
        assert!(
            first.iter().all(|f| !f.contains("irc:resume")),
            "a first connect asks for nothing: {first:?}"
        );
        let second = second.join().unwrap();
        let asks: Vec<_> = second.iter().filter(|f| f.contains("irc:resume")).collect();
        assert_eq!(
            asks.len(),
            1,
            "one ask, for the twitch room only: {second:?}"
        );
        assert!(asks[0].contains(r#""channel":"x_7""#), "{}", asks[0]);
        assert!(
            asks[0].contains(r#""since":1700000040000"#),
            "from 10s before the newest line it heard: {}",
            asks[0]
        );
        let join = second.iter().position(|f| f.contains("irc:join")).unwrap();
        let ask = second
            .iter()
            .position(|f| f.contains("irc:resume"))
            .unwrap();
        assert!(join < ask, "the room is joined before it is asked");
        let replayed: Vec<String> = events
            .try_iter()
            .filter_map(|e| match e {
                ChatEvent::Replay(l) => Some(l.content),
                _ => None,
            })
            .collect();
        assert_eq!(
            replayed,
            ["before the drop", "while it was down"],
            "the answer's lines come back as replays (a delete in it is no line)"
        );
    }

    // a kick room's lines carry the relay's own count (`_seq`); a socket that comes back says the last count it
    // heard, once the room is joined again, and what the relay resends is drawn like any line
    #[test]
    fn a_socket_that_comes_back_tells_each_kick_room_the_last_count_it_heard() {
        let one = TcpListener::bind("127.0.0.1:0").unwrap();
        let url1 = format!("ws://{}/", one.local_addr().unwrap());
        let two = TcpListener::bind("127.0.0.1:0").unwrap();
        let url2 = format!("ws://{}/", two.local_addr().unwrap());
        let first = thread::spawn(move || {
            let (s, _) = one.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            ws.get_mut()
                .set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let mut sent = Vec::new();
            while let Ok(WsMsg::Text(t)) = ws.read() {
                sent.push(t.to_string());
            }
            for (n, id) in [(4, "k1"), (5, "k2")] {
                let line = format!(
                    r#"{{"type":"kick-chat-message","_seq":{n},"_ch":"kick/ex_p5","data":{{"channel":"ex_p5","id":"{id}","username":"amy","content":"line {n}"}}}}"#
                );
                ws.send(WsMsg::Text(line.into())).unwrap();
            }
            // a room this socket is not in does not pin a count
            let stray = r#"{"type":"kick-chat-message","_seq":9,"_ch":"kick/other","data":{"channel":"other","id":"s1","username":"bob","content":"x"}}"#;
            ws.send(WsMsg::Text(stray.into())).unwrap();
            thread::sleep(Duration::from_millis(100));
            let _ = ws.close(None);
            let _ = ws.flush();
            sent
        });
        let second = thread::spawn(move || {
            let (s, _) = two.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            let mut sent = Vec::new();
            while let Ok(m) = ws.read() {
                if let WsMsg::Text(t) = m {
                    sent.push(t.to_string());
                    if t.contains("ack:channels") {
                        break;
                    }
                }
            }
            let missed = r#"{"type":"kick-chat-message","_seq":6,"_ch":"kick/ex_p5","data":{"channel":"ex_p5","id":"k3","username":"cy","content":"while it was down"}}"#;
            ws.send(WsMsg::Text(missed.into())).unwrap();
            thread::sleep(Duration::from_millis(300));
            let _ = ws.close(None);
            let _ = ws.flush();
            sent
        });
        let (tx, events) = mpsc::channel();
        let (_out_tx, out) = mpsc::channel();
        let mut subs = vec![
            (Platform::Twitch, "x_7".to_string()),
            (Platform::Kick, "ex_p5".to_string()),
        ];
        let (mut feed, mut carry) = (false, Carry::default());
        let q = Duration::from_secs(5);
        let e = session(
            &mut subs,
            &None,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (&url1, q),
        );
        assert!(matches!(e, SessionEnd::Dropped));
        let _ = session(
            &mut subs,
            &None,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (&url2, q),
        );
        let first = first.join().unwrap();
        assert!(
            first.iter().all(|f| !f.contains("ack:channels")),
            "a first connect asks for nothing: {first:?}"
        );
        let second = second.join().unwrap();
        let asks: Vec<_> = second
            .iter()
            .filter(|f| f.contains("ack:channels"))
            .collect();
        assert_eq!(asks.len(), 1, "one frame for every kick room: {second:?}");
        let v: serde_json::Value = serde_json::from_str(asks[0]).unwrap();
        assert_eq!(
            v["channels"],
            serde_json::json!([{"channel": "kick/ex_p5", "lastSeq": 5}]),
            "the newest count of the room it is in, none for the stray"
        );
        let join = second
            .iter()
            .position(|f| f.contains(r#""platform":"kick""#) && f.contains("channel:join"))
            .unwrap();
        let ask = second
            .iter()
            .position(|f| f.contains("ack:channels"))
            .unwrap();
        assert!(join < ask, "the room is joined before it is asked");
        let heard: Vec<String> = events
            .try_iter()
            .filter_map(|e| match e {
                ChatEvent::Line(l) => Some(l.content),
                _ => None,
            })
            .collect();
        assert!(
            heard.contains(&"while it was down".to_string()),
            "what the relay resends is a line: {heard:?}"
        );
    }

    // what a youtube tab was told outlives the socket: each new one is answered the same again, and the
    // line is not said again. after the stream was really up, going away is said once more.
    #[test]
    fn a_youtube_status_is_said_once_across_reconnects() {
        let off = r#"{"type":"youtube:status","channelId":"@made_up","status":"not-live"}"#;
        let on = r#"{"type":"youtube:status","channelId":"@made_up","status":"connected","videoId":"vid12345678","channelName":"made up","title":"show"}"#;
        let (tx, events) = mpsc::channel();
        let (_out_tx, out) = mpsc::channel();
        let mut subs = vec![(Platform::Youtube, "@made_up".to_string())];
        let (mut feed, mut carry) = (false, Carry::default());
        let mut said = |frames: Vec<&'static str>| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("ws://{}/", l.local_addr().unwrap());
            let server = thread::spawn(move || {
                let (s, _) = l.accept().unwrap();
                let mut ws = tungstenite::accept(s).unwrap();
                for f in frames {
                    ws.send(WsMsg::Text(f.into())).unwrap();
                }
                let _ = ws.close(None);
                let _ = ws.flush();
                thread::sleep(Duration::from_millis(300));
            });
            let q = Duration::from_secs(5);
            let _ = session(
                &mut subs,
                &None,
                &mut feed,
                &tx,
                &out,
                &mut carry,
                (&url, q),
            );
            server.join().unwrap();
            events
                .try_iter()
                .filter(|e| matches!(e, ChatEvent::Line(_) | ChatEvent::YtNamed(_)))
                .count()
        };
        assert_eq!(said(vec![off]), 1, "offline is said");
        assert_eq!(said(vec![off]), 0, "a new socket says nothing new");
        assert_eq!(said(vec![off]), 0);
        assert_eq!(said(vec![on]), 1, "the stream came up");
        assert_eq!(said(vec![on]), 0, "a new socket onto the same stream");
        assert_eq!(said(vec![off]), 1, "gone again after being up");
        assert_eq!(said(vec![off]), 0);
    }

    // the live mark of a youtube tab is the feed's own word: connected is on, a stream that ended, a channel
    // that is not live and a chat that is off are off, a waiting room is off too, an error says nothing
    #[test]
    fn a_youtube_feeds_status_moves_its_tabs_live_mark() {
        let status = |s: &str| {
            format!(
                r#"{{"type":"youtube:status","channelId":"@made_up","status":"{s}","videoId":"vid12345678","channelName":"made up","title":"show"}}"#
            )
        };
        let (tx, events) = mpsc::channel();
        let (_out_tx, out) = mpsc::channel();
        let mut subs = vec![(Platform::Youtube, "@made_up".to_string())];
        let (mut feed, mut carry) = (false, Carry::default());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let frames: Vec<String> = [
            "connected",
            "error",
            "upcoming",
            "connected",
            "ended",
            "not-live",
        ]
        .iter()
        .map(|s| status(s))
        .collect();
        let server = thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            for f in frames {
                ws.send(WsMsg::Text(f.into())).unwrap();
            }
            let _ = ws.close(None);
            let _ = ws.flush();
            thread::sleep(Duration::from_millis(300));
        });
        let _ = session(
            &mut subs,
            &None,
            &mut feed,
            &tx,
            &out,
            &mut carry,
            (&url, Duration::from_secs(5)),
        );
        server.join().unwrap();
        let got: Vec<ChatEvent> = events.try_iter().collect();
        let marks: Vec<(String, bool)> = got
            .iter()
            .filter_map(|e| match e {
                ChatEvent::YtLive { key, on } => Some((key.clone(), *on)),
                _ => None,
            })
            .collect();
        // the box's chip: struck while off the air (not live, ended), plain on connected or upcoming; an error and a
        // chat that is off say nothing
        let offs: Vec<bool> = got
            .iter()
            .filter_map(|e| match e {
                ChatEvent::YtOff { off, .. } => Some(*off),
                _ => None,
            })
            .collect();
        assert_eq!(offs, [false, false, false, true, true]);
        let at = |on| ("@made_up".to_string(), on);
        assert_eq!(
            marks,
            [at(true), at(false), at(true), at(false), at(false)],
            "an error moves nothing"
        );
    }

    // a server that ends a login says so with a close code; the same token would be turned away
    // again, so the session reports it and the thread reads as a guest after
    #[test]
    fn a_close_that_ends_the_login_is_told_apart_from_a_plain_drop() {
        use tungstenite::protocol::frame::coding::CloseCode;
        use tungstenite::protocol::CloseFrame;
        let close_with = |code: u16, token: Option<&str>| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("ws://{}/", l.local_addr().unwrap());
            let server = thread::spawn(move || {
                let (s, _) = l.accept().unwrap();
                let mut ws = tungstenite::accept(s).unwrap();
                let _ = ws.close(Some(CloseFrame {
                    code: CloseCode::from(code),
                    reason: "".into(),
                }));
                let _ = ws.flush();
                // let the client read the close before the socket goes
                thread::sleep(Duration::from_millis(300));
            });
            let (tx, _events) = mpsc::channel();
            let (_out_tx, out) = mpsc::channel();
            let token = token.map(String::from);
            let mut subs = vec![(Platform::Twitch, "x_7".to_string())];
            let (mut feed, mut carry) = (false, Carry::default());
            let e = session(
                &mut subs,
                &token,
                &mut feed,
                &tx,
                &out,
                &mut carry,
                (&url, Duration::from_secs(5)),
            );
            server.join().unwrap();
            e
        };
        assert!(matches!(
            close_with(4001, Some("hscli_x")),
            SessionEnd::LoginEnded(Ended::Session)
        ));
        assert!(matches!(
            close_with(4003, Some("hscli_x")),
            SessionEnd::LoginEnded(Ended::Suspended)
        ));
        // any other code, and a guest's socket, is a plain drop to come back from
        assert!(matches!(
            close_with(1001, Some("hscli_x")),
            SessionEnd::Dropped
        ));
        assert!(matches!(close_with(4001, None), SessionEnd::Dropped));
    }

    #[test]
    fn a_line_that_says_nothing_is_dropped_and_a_line_that_pongs_is_kept() {
        // a server that takes the handshake and then never says a word
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let held = thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let ws = tungstenite::accept(s).unwrap();
            thread::sleep(Duration::from_secs(4));
            drop(ws);
        });
        let began = Instant::now();
        let (end, events, _keep) = session_on(url, Duration::from_millis(600));
        assert!(
            matches!(
                end.recv_timeout(Duration::from_secs(3)),
                Ok(SessionEnd::Dropped)
            ),
            "a dead line is let go"
        );
        assert!(began.elapsed() < Duration::from_secs(3));
        assert!(matches!(events.try_recv(), Ok(ChatEvent::Connected)));
        held.join().unwrap();

        // a server that keeps answering is never called dead
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let talker = thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            for _ in 0..12 {
                thread::sleep(Duration::from_millis(150));
                let _ = ws.send(WsMsg::Text(r#"{"type":"pong"}"#.into()));
            }
            let _ = ws.close(None);
            let _ = ws.flush();
        });
        let (end, _events, _keep) = session_on(url, Duration::from_millis(600));
        let began = Instant::now();
        let e = end
            .recv_timeout(Duration::from_secs(8))
            .expect("the session ends when the server closes");
        assert!(matches!(e, SessionEnd::Dropped));
        assert!(
            began.elapsed() > Duration::from_millis(1200),
            "it outlived the quiet limit because the line kept answering"
        );
        talker.join().unwrap();
    }
}

#[cfg(test)]
#[path = "netfull_tests.rs"]
mod netfull_tests;
