use crate::app::{App, Feed, PinMsg};
use crate::emote::fb::FbEmotes;
use crate::emote::render::EmoteStore;
use crate::http;
use crate::layout::each_stack;
use crate::mentions::Mention;
use crate::net::ChatEvent;
use crate::special;
use crate::talk;
use heatsync_core::emote::EmoteSet;
use heatsync_core::events::Switch;
use heatsync_core::proto::{ChatLine, StreamKind};
use heatsync_core::{Extra, Message, Platform};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// fetch a channel's emote set on a detached thread and hand it back over `tx`.
/// keeps the blocking HTTP call off the UI thread so joins never freeze.
pub(crate) fn spawn_emote_fetch(
    tx: &Sender<(Platform, String, EmoteSet)>,
    platform: Platform,
    name: String,
) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let set = http::emote_set(&name, platform).unwrap_or_default();
        let _ = tx.send((platform, name, set));
    });
}

/// the waits before each new ask for the global set when one finds nothing (start-up offline, a blip).
const GLOBALS_AGAIN: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(20),
    Duration::from_secs(60),
    Duration::from_secs(300),
];

/// fetch the pooled global emote set at startup, delivered over the same
/// channel as per-channel sets under an empty name (no real sub is ever "").
/// an ask that finds nothing is made again a few times, longer apart.
pub(crate) fn spawn_global_emotes(tx: &Sender<(Platform, String, EmoteSet)>) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        for wait in std::iter::once(Duration::ZERO).chain(GLOBALS_AGAIN) {
            std::thread::sleep(wait);
            let set = http::global_emotes().unwrap_or_default();
            if !set.is_empty() {
                let _ = tx.send((Platform::Twitch, String::new(), set));
                return;
            }
        }
    });
}

/// a channel's fetched scrollback, plus when its live twitch stream began.
pub(crate) struct Hist {
    pub(crate) platform: Platform,
    pub(crate) name: String,
    pub(crate) msgs: Vec<Message>,
    /// (unix seconds, game) — twitch only, and only while the stream is live.
    pub(crate) live: Option<(u64, String)>,
    /// the archive could not be asked: the tab says so instead of opening silently empty.
    pub(crate) failed: bool,
    /// the room's heatsync sends: (platform message id, send id).
    pub(crate) origins: Vec<(String, String, u32, u8)>,
    /// (lowercase login, twitch id) of history senders the archive gave no id for, asked of heatsync: the id the
    /// paint, plus mark and badges are looked up by.
    pub(crate) ids: Vec<(String, String)>,
}

/// the archive holds a room by its twitch or kick name, and a youtube one by its channel id (in any
/// case): a youtube tab opened by video or @handle has no name the archive knows, so it asks for none.
pub(crate) fn has_history(platform: Platform, name: &str) -> bool {
    platform != Platform::Youtube || heatsync_core::ytname::channel_id(name)
}

/// fetch a channel's recent archive tail on a detached thread — scrollback on
/// open instead of an empty pane waiting for the feed to warm up. the room's
/// heatsync sends and a twitch channel's stream start are asked for alongside,
/// so none waits on another.
pub(crate) fn spawn_history(tx: &Sender<Hist>, platform: Platform, name: String) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let ask = (platform == Platform::Twitch).then(|| {
            let n = name.clone();
            std::thread::spawn(move || http::twitch_live(&n))
        });
        let sends = {
            let n = name.clone();
            std::thread::spawn(move || http::origins(platform, &n))
        };
        // the room's recent lines, asked beside the archive: they carry what its rows lack (a sender's id, a first message)
        let lines = (platform == Platform::Twitch).then(|| {
            let n = name.clone();
            std::thread::spawn(move || http::recent_lines(&n))
        });
        let got = http::recent(&name, platform, 60);
        let origins = sends.join().unwrap_or_default();
        let live = ask.and_then(|h| h.join().ok()).flatten();
        let lines = lines.and_then(|h| h.join().ok()).flatten();
        let failed = got.is_none();
        let mut msgs = got.unwrap_or_default();
        if let Some(v) = &lines {
            crate::histflags::mark(&mut msgs, &crate::histflags::read(v));
        }
        // who spoke, to look the id up for: the archive's lines have none
        let said: Vec<String> = if platform == Platform::Twitch {
            msgs.iter()
                .filter(|m| m.uid.is_none() && m.note.is_none())
                .map(|m| m.user.to_lowercase())
                .collect()
        } else {
            Vec::new()
        };
        if failed || !msgs.is_empty() || !origins.is_empty() {
            let _ = tx.send(Hist {
                platform,
                name: name.clone(),
                msgs,
                live,
                failed,
                origins,
                ids: Vec::new(),
            });
        }
        // the archive's rows carry no sender id, and the paint, plus mark and badges are looked up by id: the lines
        // are on screen first, then the room's recent lines (the one request the extension and the desktop app make
        // for their history) say who is who
        if let (false, Some(v)) = (said.is_empty(), &lines) {
            let ids: Vec<(String, String)> = http::ids_in(v)
                .into_iter()
                .filter(|(n, _)| said.contains(n))
                .collect();
            if !ids.is_empty() {
                let _ = tx.send(Hist {
                    platform,
                    name,
                    msgs: Vec::new(),
                    live: None,
                    failed: false,
                    origins: Vec::new(),
                    ids,
                });
            }
        }
    });
}

/// stamp the ids that came for a room's history on the lines that have none, and ask for their looks.
fn apply_ids(
    ch: &mut heatsync_core::Channel,
    paints: &mut crate::paints::Paints,
    ids: &[(String, String)],
) {
    for (login, id) in ids {
        paints.want(id);
        for m in ch.messages.iter_mut().filter(|m| {
            m.uid.is_none()
                && m.note.is_none()
                && m.platform == Platform::Twitch
                && m.user.to_lowercase() == *login
        }) {
            m.uid = Some(id.clone());
        }
    }
}

/// the rooms the open tabs read, each once (a room open in two tabs is one), at most what one socket holds.
fn open_rooms(channels: &[heatsync_core::Channel]) -> Vec<(Platform, String)> {
    let mut rooms: Vec<(Platform, String)> = Vec::new();
    for c in channels
        .iter()
        .filter(|c| c.kind == heatsync_core::TabKind::Channel)
    {
        for (p, n) in c.subs() {
            let room = (p, n.to_ascii_lowercase());
            if !rooms.contains(&room) && rooms.len() < heatsync_core::tablegs::SOCKET_ROOMS {
                rooms.push(room);
            }
        }
    }
    rooms
}

/// every open room's origins, asked again once each.
fn reseed_origins(app: &App) {
    for (platform, name) in open_rooms(&app.channels) {
        spawn_origins(&app.hist_tx, platform, name);
    }
}

/// fetch a room's origins on a detached thread, handed over as a history with no lines.
fn spawn_origins(tx: &Sender<Hist>, platform: Platform, name: String) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let origins = http::origins(platform, &name);
        if !origins.is_empty() {
            let _ = tx.send(Hist {
                platform,
                name,
                msgs: Vec::new(),
                live: None,
                failed: false,
                origins,
                ids: Vec::new(),
            });
        }
    });
}

/// fetch a channel's pin on a detached thread; a channel with none sends nothing.
pub(crate) fn spawn_pin(tx: &Sender<PinMsg>, platform: Platform, name: String) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        if let Some(pin) = http::pin(platform, &name) {
            let _ = tx.send((platform, name, Some(pin)));
        }
    });
}

/// land fetched pins in their tabs.
pub(crate) fn drain_pins(app: &mut App) {
    while let Ok((platform, name, pin)) = app.pin_rx.try_recv() {
        set_pin(app, platform, &name, pin);
    }
}

fn set_pin(app: &mut App, platform: Platform, name: &str, pin: Option<heatsync_core::Pin>) {
    for c in app
        .channels
        .iter_mut()
        .filter(|c| c.matches(platform, name))
    {
        c.set_pin(pin.clone());
    }
}

/// merge fetched history behind whatever live lines already landed, and start
/// image loads for the emotes it references.
pub(crate) fn drain_history(app: &mut App) {
    let App {
        channels,
        emotes,
        store,
        fb,
        hist_rx,
        focus,
        big_lines,
        me,
        me_twitch,
        me_kick,
        me_yt,
        zebra,
        marks,
        status,
        paints,
        hs,
        special,
        ..
    } = app;
    let names = crate::layout::Names::of(me, me_twitch, me_kick, me_yt);
    while let Ok(Hist {
        platform,
        name,
        msgs,
        live,
        failed,
        origins,
        ids,
    }) = hist_rx.try_recv()
    {
        if failed {
            *status = Some(heatsync_core::i18n::trf(
                "history.failed",
                &[("name", &name)],
            ));
            continue;
        }
        if let Some(i) = channels.iter().position(|c| c.matches(platform, &name)) {
            // history reaches back to its oldest timed line; the stream-start
            // row goes in only when that is at or before the start.
            let oldest = msgs
                .iter()
                .map(|m| m.extra.ts)
                .filter(|t| *t > 0)
                .min()
                .unwrap_or(0);
            // its own lines are yours; its time is what orders it among the copies of a send
            let msgs = msgs.into_iter().map(|mut m| {
                m.extra.mine = is_me(names, m.platform, &m.user);
                if m.extra.said_ms == 0 {
                    m.extra.said_ms = m.extra.ts * 1000;
                }
                m
            });
            channels[i].backfill(&name, msgs.collect());
            for c in channels.iter_mut().filter(|c| c.matches(platform, &name)) {
                apply_ids(c, paints, &ids);
            }
            // then what the server says went out through heatsync folds them
            for c in channels.iter_mut().filter(|c| c.matches(platform, &name)) {
                for (id, sid, legs, chats) in &origins {
                    c.filed_chats(platform, id, sid, *legs, *chats);
                }
            }
            // a channel the person hid gets no went-live row at the stream's start either
            if let Some((start, game)) =
                live.filter(|_| !crate::eventhide::hides_in(hs.is_some(), special, platform, &name))
            {
                crate::streamrow::start_row(
                    &mut channels[i],
                    &name,
                    oldest,
                    start,
                    &game,
                    crate::clock::now_secs(),
                );
            }
            // focused channel only — background history warms up via the tick
            // sweep when it's actually looked at.
            if i == *focus {
                for m in backlog(&channels[i]) {
                    request_stacks(
                        store,
                        fb,
                        emotes[i].for_row(m),
                        m.refs(),
                        &m.text,
                        *big_lines,
                        crate::zebra::under(m, names, *zebra, marks.first),
                    );
                }
            }
        }
    }
}

/// merge any emote sets that finished fetching into their channel columns, and
/// prefetch images for the backlog those sets just made resolvable — messages
/// that arrived before the set landed were scanned against an empty set.
pub(crate) fn drain_emotes(app: &mut App) {
    let App {
        channels,
        emotes,
        globals,
        store,
        fb,
        emote_rx,
        focus,
        refresh,
        big_lines,
        me,
        me_twitch,
        me_kick,
        me_yt,
        zebra,
        marks,
        ..
    } = app;
    let names = crate::layout::Names::of(me, me_twitch, me_kick, me_yt);
    let mut dirty = false;
    while let Ok((platform, name, set)) = emote_rx.try_recv() {
        // the empty name is the global set (see spawn_global_emotes): keep it
        // for tabs opened later, and pool it into every open tab now.
        if name.is_empty() {
            *globals = set;
            for (ch, es) in channels.iter().zip(emotes.iter_mut()) {
                *es = crate::emotesync::tab_set(ch, refresh, globals);
            }
            dirty = true;
            continue;
        }
        // the refresh keeps this as the room's last good set
        let key = crate::refresh::key(platform, &name);
        refresh.seed(key.clone(), &set, std::time::Instant::now());
        // rebuild every tab that draws from this room, whole, from its sources
        // in the tab's own order — arrival order never decides a word.
        for (i, ch) in channels.iter().enumerate() {
            if crate::emotesync::drawn_keys(ch, refresh).contains(&key) {
                emotes[i] = crate::emotesync::tab_set(ch, refresh, globals);
                // rescan only the channel on screen — a background channel's
                // backlog is warmed by the tick sweep if and when it's focused.
                dirty |= i == *focus;
            }
        }
    }
    // one rescan of the visible backlog no matter how many sets landed.
    if dirty && !channels.is_empty() {
        let i = (*focus).min(channels.len() - 1);
        for m in backlog(&channels[i]) {
            request_stacks(
                store,
                fb,
                emotes[i].for_row(m),
                m.refs(),
                &m.text,
                *big_lines,
                crate::zebra::under(m, names, *zebra, marks.first),
            );
        }
    }
}

/// a line's sender id: the one it came with, else (a history line carries none) the id the tab's name book
/// heard that name with. the one rule the draw and the picture sweep both read, so what is drawn is what is asked for.
pub(crate) fn sender_uid<'a>(ch: &'a heatsync_core::Channel, m: &'a Message) -> Option<&'a str> {
    m.uid.as_deref().or_else(|| {
        ch.names
            .find(m.platform, &m.user, false)
            .and_then(|h| h.uid.as_deref())
    })
}

/// the whole months a line's sender has been a heatsync plus member: the step whose art the sweep asks for.
fn plus_months_of(paints: &crate::paints::Paints, uid: Option<&str>, m: &Message) -> Option<u32> {
    paints
        .look_for(uid, &m.user, m.color.is_some())
        .and_then(|l| l.plus_months())
}

/// the lines a tab's pictures are asked for in one go: its last 60, newest first, so the ones at the
/// bottom of the screen are first in line for a loader.
pub(crate) fn backlog(ch: &heatsync_core::Channel) -> impl Iterator<Item = &Message> {
    ch.messages.iter().rev().take(60)
}

/// kick off image loads for every emote stack in `text` (idempotent — a key
/// already cached or in flight is a no-op). the prefetch model: each incoming
/// line is scanned ONCE as it arrives, plus a cheap focused-channel sweep on
/// the tick — nothing rescans every channel's backlog anymore.
pub(crate) fn request_stacks(
    store: &mut Option<EmoteStore>,
    fb: &Option<FbEmotes>,
    set: &EmoteSet,
    refs: &EmoteSet,
    text: &str,
    big: bool,
    under: crate::zebra::Under,
) {
    // per-message refs can resolve emotes the channel set doesn't have.
    if set.is_empty() && refs.is_empty() {
        return;
    }
    // on a stripe or a fill, the tiers that flatten onto a background load their own copy
    let under = under.for_loader(store, fb);
    let key = |k: &str| crate::zebra::picture_key(k.to_string(), under);
    each_stack(text, set, refs, big, |k| {
        crate::backends::request(store, fb, &key(k))
    });
}

/// land one line in its tab (if it has one): emote prefetch, the repeat-note
/// guard, heat/unread, ping and stream-event flags.
pub(crate) fn deliver(app: &mut App, l: ChatLine, now: u64) {
    deliver_as(app, l, now, true)
}

/// one live line, as the socket's own: routed, guarded and shown the way every line of the feed is. `now` is
/// milliseconds since the feed started. what is polled for follows (`devlive`) comes in here too.
pub(crate) fn take_line(app: &mut App, l: ChatLine, now: u64) {
    for l in route(app, l, now) {
        deliver_news(app, l, now);
    }
}

/// a live line to its own tab, and a went-live / switched-to / went-offline row of a room also to every other room
/// tab: the news is for whichever chat is on screen, as a followed channel's row is. its twin (the follow line for
/// the same change) is dropped by the stream guards, so the change is one row in each tab. a replay is history and
/// stays where it was said.
fn deliver_news(app: &mut App, l: ChatLine, now: u64) {
    if l.stream.is_some() {
        for i in 0..app.channels.len() {
            let c = &app.channels[i];
            if c.kind == heatsync_core::TabKind::Channel && !c.matches(l.platform, &l.channel) {
                deliver_at(app, i, l.clone(), now, false, false);
            }
        }
    }
    deliver(app, l, now);
}

/// a replayed line: drawn and flagged like any, but it is history, so it never rings.
fn deliver_replayed(app: &mut App, l: ChatLine, now: u64) {
    deliver_as(app, l, now, false)
}

fn deliver_as(app: &mut App, l: ChatLine, now: u64, live: bool) {
    if let Some(i) = app
        .channels
        .iter()
        .position(|c| c.matches(l.platform, &l.channel))
    {
        learn_kick(app, &l);
        deliver_at(app, i, l, now, true, live);
    }
}

/// a kick line from MY kick login carrying kick's own token proves the emote is
/// mine in that room: keep it (drawn and sent as kick's own) and rebuild the
/// tabs holding the room. anyone else's token is positional: it draws on its
/// own line and teaches the client nothing.
fn learn_kick(app: &mut App, l: &ChatLine) {
    if l.platform != Platform::Kick || !app.me_kick.iter().any(|m| m.eq_ignore_ascii_case(&l.user))
    {
        return;
    }
    let key = crate::refresh::key(l.platform, &l.channel);
    let mut new = false;
    for e in l.emotes.iter().filter(|e| e.provider == "kick") {
        new |= app.refresh.prove(&key, e);
    }
    if !new {
        return;
    }
    for i in 0..app.channels.len() {
        if crate::emotesync::keys_of(&app.channels[i], &app.refresh).contains(&key) {
            app.emotes[i] = crate::emotesync::tab_set(&app.channels[i], &app.refresh, &app.globals);
        }
    }
}

/// a followed channel's stream row, for every room tab (it has no tab of its
/// own). a guest in someone else's tab: no heat, no unread, no light.
fn fan_out(app: &mut App, l: &ChatLine, now: u64) {
    for i in 0..app.channels.len() {
        if app.channels[i].kind == heatsync_core::TabKind::Channel {
            deliver_at(app, i, l.clone(), now, false, false);
        }
    }
}

/// land `l` in tab `i`. `own` = the line belongs to this tab (it counts as chat
/// activity); otherwise it is only shown. `live` = it just happened (a replay never rings).
fn deliver_at(app: &mut App, i: usize, l: ChatLine, now: u64, own: bool, live: bool) {
    // a go-live and the switch into its game are one stream start: only the went-live row stays, whichever came first
    let echo = crate::streamrow::beat_of(&l).map(|_| (l.platform, l.user.clone()));
    deliver_row(app, i, l, now, own, live);
    if let Some((platform, user)) = echo {
        crate::streamrow::drop_echoes(&mut app.channels[i], platform, &user);
    }
}

fn deliver_row(app: &mut App, i: usize, mut l: ChatLine, now: u64, own: bool, live: bool) {
    let App {
        channels,
        emotes,
        store,
        fb,
        focus,
        me,
        me_twitch,
        me_kick,
        me_yt,
        status,
        paints,
        heat,
        marks,
        personal,
        tickets,
        livepicks,
        livegifs,
        seen,
        big_lines,
        zebra,
        filters,
        people,
        rules,
        found,
        feed,
        collapse_timeouts,
        locks,
        event_light,
        chatlog,
        badges,
        ..
    } = app;
    let names = crate::layout::Names::of(me, me_twitch, me_kick, me_yt);
    // a later telling of a go-live or switch this tab already drew takes its mark on that row, in place
    if l.extra.joins {
        if channels[i].join_row(&l.extra.row, l.platform) {
            return;
        }
        l.extra.joins = false;
    }
    // one platform message is one row: the server replays a joined room's backlog
    // on every (re)subscribe, and the relay double-broadcasts some event frames
    // (a usernotice arrives twice with the same id). a seen id is dropped here,
    // before it can count as heat, unread, or a ping.
    if !channels[i].first_sight(l.platform, &l.channel, l.id.as_deref()) {
        return;
    }
    // a youtube member's badge art rides on the line that wears it: kept for the room, not on the row
    if let Some(url) = l.extra.badge_art.take() {
        badges.learn_member(&l.channel, &url);
    }
    // a gif-keyboard line whose pictures the room told first: its caption is the picture's word
    livegifs.born(&mut l);
    // fetch starts the instant the line lands — but only for
    // the channel on screen. prefetching every background
    // channel's emotes burned network + decode for images
    // that might never be looked at; a switched-to channel is
    // filled by the tick sweep within 200ms instead.
    // a line with no sender id (a backfilled one) takes the id its sender's other lines gave this tab
    if l.uid.is_none() && l.note.is_none() {
        l.uid = channels[i]
            .names
            .find(l.platform, &l.user, false)
            .and_then(|h| h.uid.clone());
    }
    // a went-live and a switch of one channel name the streamer alike: the id either frame carried is the id of both
    // rows (look() reads it back for a row whose own frame had none)
    if l.stream.is_some() {
        seen.note(l.platform, &l.user, None, l.uid.as_deref());
    }
    if let Some(u) = &l.uid {
        paints.want(u);
    }
    // a twitch chatter's heat, for the bar before their name
    if marks.badge && l.note.is_none() && l.platform == Platform::Twitch {
        heat.want(&l.user);
    }
    if l.note.is_none() {
        seen.note(l.platform, &l.user, l.color.as_deref(), l.uid.as_deref());
    }
    // your own line's echo draws the pictures its stand-in drew (sendmark::like_the_list)
    if !l.emotes.is_empty() && l.note.is_none() && is_me(names, l.platform, &l.user) {
        crate::sendmark::like_the_list(emotes[i].for_line(l.platform, &l.channel), &mut l.emotes);
    }
    let refs = (!l.emotes.is_empty())
        .then(|| std::sync::Arc::new(heatsync_core::emote::ref_set(&l.emotes)));
    // a twitch chatter's own 7tv personal emotes, on their own line only
    let refs = personal.attach(l.platform, l.uid.as_deref(), &l.content, refs);
    // the sender's own heatsync emotes the server's cache did not hold when the line came: from the set the
    // look batch already fetched, for the words this line has
    let extra = paints.sender_refs(l.uid.as_deref(), &l.content, l.extra.said_ms, personal.on());
    let refs = if extra.is_empty() {
        refs
    } else {
        Some(std::sync::Arc::new(
            refs.as_deref().unwrap_or(EmoteSet::none()).with_refs(extra),
        ))
    };
    // the picks a signed-out heatsync sender filed for it, once known
    let refs = tickets.attach(l.extra.ticket, refs, std::time::Instant::now());
    // what the sender's app told the room it picked, for this line or for their next word
    let refs = livepicks.born(
        l.platform,
        &l.channel,
        l.id.as_deref(),
        &l.user,
        &l.content,
        refs,
        std::time::Instant::now(),
    );
    // a cheer's words are drawn as twitch's art, once the room's art is here (the demo asks nothing)
    let refs = if matches!(feed, crate::app::Feed::Live { .. }) {
        let art = found.cheers.line(
            l.platform,
            &l.channel,
            l.extra.bits,
            &l.content,
            crate::clock::now_secs(),
        );
        crate::cheers::dressed(refs, art)
    } else {
        refs
    };
    if i == *focus {
        let r = refs.as_deref().unwrap_or(EmoteSet::none());
        request_stacks(
            store,
            fb,
            emotes[i].for_line(l.platform, &l.channel),
            r,
            &l.content,
            *big_lines,
            // the stripe it is about to be stamped with: a filled line corrects at the next tick
            if *zebra && channels[i].next_stripe() {
                crate::zebra::Under::Stripe
            } else {
                crate::zebra::Under::Black
            },
        );
    }
    let evented = l.stream.is_some();
    let beat = crate::streamrow::beat_of(&l);
    let mine = l.note.is_none() && is_me(names, l.platform, &l.user);
    let chan = l.channel.clone();
    // a replayed line that says when it was said goes in by that time, cold. youtube says it in ms
    // only (`said_ms`), twitch and kick in either: whichever came, the line is placed by it
    let said = (!live)
        .then_some(match (l.extra.ts, l.extra.said_ms) {
            (0, ms) => ms / 1000,
            (ts, _) => ts,
        })
        .filter(|t| *t > 0);
    let msg = Message {
        platform: l.platform,
        user: l.user,
        text: l.content,
        color: l.color,
        badges: l.badges,
        id: l.id,
        gone: None,
        reply_to: l.reply_to,
        note: l.note,
        extra: Extra {
            ts: said.unwrap_or_else(crate::clock::now_secs),
            channel: chan.clone(),
            beat,
            mine,
            // when the platform did not say, the line was said as it arrived (a replay that only gave
            // seconds was said at them, not now)
            said_ms: match (l.extra.said_ms, said) {
                (0, Some(secs)) => secs * 1000,
                (0, None) => crate::clock::now_ms().unsigned_abs(),
                (ms, _) => ms,
            },
            // a timeout or ban joins the run above it unless folding them is switched off
            run: l.extra.run.filter(|_| *collapse_timeouts),
            ..l.extra
        },
        emotes: refs,
        tags: Vec::new(),
        heat: 0.0,
        uid: l.uid,
    };
    if !own {
        channels[i].system(msg);
        return;
    }
    // your own line coming back settles the stand-in typed a moment ago
    let msg = if is_me(names, msg.platform, &msg.user) {
        // a line of yours landing means whatever kept you out of the room is over (a replay is history)
        if live {
            locks.clear(msg.platform, &chan);
        }
        let held = crate::sendmark::held_for(&channels[i], msg.platform, &chan, &msg.text);
        match crate::sendmark::settle(&mut channels[i], msg) {
            None => {
                if held {
                    *status = Some(heatsync_core::i18n::tr("send.held_through").into());
                }
                return;
            }
            Some(m) => m,
        }
    } else {
        msg
    };
    let ctx = heatsync_core::filter::Ctx {
        me,
        people,
        rules,
        now: crate::clock::now_ms(),
    };
    let ch = &mut channels[i];
    // a copy of a line already drawn (another feed's, or another device's) joins its row
    let met = if msg.note.is_none() {
        ch.meet(msg)
    } else {
        Some(msg)
    };
    let Some(mut msg) = met else { return };
    let chan_id = ch.rule_id();
    msg.extra.look = filters.look(
        &msg,
        &ctx,
        &chan_id,
        &ch.hidden_users,
        &ch.crowd,
        &mut ch.last_text,
    );
    if heatsync_core::filter::other_leg(ch.only, &msg) {
        msg.extra.look |= heatsync_core::filter::HIDDEN;
    }
    // aimed at you, and from someone allowed to ping you (blocked and no-pings people are not; one you
    // only hid or muted still pings when aimed at you). the same gate the row is drawn by.
    let pinged = msg.note.is_none() && !msg.extra.mine && crate::layout::pings_me(&msg, names);
    if said.is_some() {
        // cold: no heat, no unread, no ping; the mentions list still hears of it
        let mention = pinged.then(|| Mention {
            platform: msg.platform,
            channel: chan,
            user: msg.user.clone(),
            color: msg.color.clone(),
            text: msg.text.clone(),
            id: msg.id.clone(),
            at: msg.extra.ts as i64,
            emotes: msg.refs().refs_list(),
        });
        channels[i].place_cold(msg);
        if let Some(m) = mention {
            special::mention(app, m, live);
        }
        return;
    }
    // a timeout or ban is not chat: it joins the run above it (no heat, no unread, nothing to ping)
    if msg.extra.run.is_some() {
        channels[i].system(msg);
        return;
    }
    // saved on this machine when chat logs are on: a channel's live lines, never a whisper or the app's own
    if ch_kind_is_room(&channels[i]) {
        chatlog.log(&chan, &msg, crate::clock::now_secs());
    }
    let ch = &mut channels[i];
    crate::summary::count(
        &mut ch.tally,
        &msg,
        pinged,
        emotes[i].for_line(msg.platform, &chan),
        crate::clock::now_ms().unsigned_abs(),
    );
    channels[i].record(msg, now);
    let mention = pinged
        .then(|| channels[i].messages.back())
        .flatten()
        .map(|m| Mention {
            platform: m.platform,
            channel: chan,
            user: m.user.clone(),
            color: m.color.clone(),
            text: m.text.clone(),
            id: m.id.clone(),
            at: crate::clock::now_secs() as i64,
            emotes: m.refs().refs_list(),
        });
    if pinged {
        channels[i].ping();
    }
    if evented && *event_light {
        channels[i].flag_event();
    }
    if let Some(m) = mention {
        special::mention(app, m, live);
    }
}

/// a live line through the stream-event guards. a followed-channel twin of an
/// open tab is dropped (the room's own event lands there); one for a channel
/// with no tab becomes a status flash. returns what to deliver now.
pub(crate) fn route(app: &mut App, l: ChatLine, now: u64) -> Vec<ChatLine> {
    // the tab's live mark moves the moment the socket says so, whatever is drawn of it
    match l.stream.as_ref().map(|s| &s.kind) {
        Some(StreamKind::Online) => {
            crate::summary::stream(app, l.platform, &l.channel, true);
            app.live_tabs.mark(l.platform, &l.channel, true)
        }
        Some(StreamKind::Offline) => {
            crate::summary::stream(app, l.platform, &l.channel, false);
            app.live_tabs.mark(l.platform, &l.channel, false)
        }
        _ => false,
    };
    // a stream row's streamer with no colour of their own on it: twitch's, asked for in the background
    if l.platform == Platform::Twitch
        && l.color.is_none()
        && matches!(
            l.note.as_ref().map(|n| n.kind),
            Some(
                heatsync_core::NoteKind::Live
                    | heatsync_core::NoteKind::Offline
                    | heatsync_core::NoteKind::Category
            )
        )
    {
        app.special.follow.want(&l.user);
    }
    let follow = l.stream.as_ref().is_some_and(|s| s.follow);
    if follow {
        // live list changed — the picker's cached rows are now stale.
        app.pick_cache.stale();
        // a followed channel's line is for every room tab, the channel's own among them: the room's frame for the same
        // change (heatsync sends both to every device) is one row, whichever comes first (`streamev`'s guards)
    }
    // a channel the person hid says nothing, by whichever door it spoke (the server's follow frame, the room's
    // own, the poll): no row, no status flash, no spike call, its own tab included. the stream and spike
    // bookkeeping above already ran, so showing it again brings back future lines only
    if hidden_line(app, &l) {
        return Vec::new();
    }
    // the hot-chat callout (ext handleMomentSpike): for a channel you have a tab for, once per channel
    // per 10 minutes, and in every room tab — the news is for whichever chat you are reading
    if l.extra.event == Some(Switch::Spike) {
        let tabbed = app
            .channels
            .iter()
            .any(|c| c.matches(l.platform, &l.channel));
        if tabbed && app.events.shows(l.extra.event) && app.streams.spike_due(&l, now) {
            fan_out(app, &l, now);
        }
        return Vec::new();
    }
    let mut out = app.streams.push(l, now);
    // one stream start is one row: another platform telling the same go-live (or switch) inside ten minutes
    // adds its mark to the row already drawn (`joinrow`), and says nothing more
    for l in out.iter_mut().filter(|l| app.events.shows(l.extra.event)) {
        app.joins.tell(l, now);
    }
    for l in out.iter().filter(|l| !l.extra.joins) {
        special::went_live(app, l);
    }
    // a switched-off event still went through the guards above (a go-live that is not drawn still
    // swallows its "switched" twin), and it is gone here
    let out: Vec<ChatLine> = out
        .into_iter()
        .filter(|l| app.events.shows(l.extra.event))
        .collect();
    if follow {
        follow_out(app, &out, now);
        return Vec::new();
    }
    out
}

/// a yellow line (went live, switched, offline, a raid, a hot-chat call) of a channel the person's list hides.
fn hidden_line(app: &App, l: &ChatLine) -> bool {
    let yellow = l.stream.is_some() || matches!(l.extra.event, Some(Switch::Spike | Switch::Raid));
    yellow && crate::eventhide::hides_line(app, l)
}

/// followed-channel lines that passed the guards: every room tab (never the mentions tab: that holds the
/// lines that ping you, nothing else). the rows are the news; nothing is said by the box as well.
fn follow_out(app: &mut App, lines: &[ChatLine], now: u64) {
    for l in lines {
        fan_out(app, l, now);
    }
}

/// the first-game updates whose wait for a go-live ran out, shown. true = one was.
pub(crate) fn release_held(app: &mut App, now: u64) -> bool {
    let due = app.streams.tick(now);
    let any = !due.is_empty();
    for l in due {
        release(app, l, now);
    }
    any
}

/// a first-game update whose wait for a go-live ran out. a followed channel's goes where its twin would
/// have: every room tab (it has none of its own); a room's own goes to the room.
fn release(app: &mut App, l: ChatLine, now: u64) {
    if !app.events.shows(l.extra.event) {
        return;
    }
    if !l.stream.as_ref().is_some_and(|s| s.follow) {
        let mut l = l;
        app.joins.tell(&mut l, now);
        deliver_news(app, l, now);
        return;
    }
    // the channel hidden while it waited
    if hidden_line(app, &l) {
        return;
    }
    let mut l = l;
    app.joins.tell(&mut l, now);
    follow_out(app, &[l], now);
}

/// what the youtube pacer still holds, drawn now: a test that is not about pacing reads the room as the
/// frames left it
#[cfg(test)]
pub(crate) fn settle_paced(app: &mut App) {
    let now = match &app.feed {
        Feed::Live { start, .. } => start.elapsed().as_millis() as u64,
        _ => 0,
    };
    for l in app.yt_pace.flush() {
        take_line(app, l, now);
    }
}

/// drain the live feed into the channel buffers. runs on every event-loop wake,
/// so a chat line shows on the very next frame instead of the next data tick.
pub(crate) fn drain_feed(app: &mut App) -> bool {
    let Feed::Live { rx, start, .. } = &app.feed else {
        // mock advances on the tick — it's a synthetic cadence; a finished call (a file read in) still lands
        talk::drain(app);
        return false;
    };
    let now = start.elapsed().as_millis() as u64;
    let mut got = false;
    let mut evs = Vec::new();
    // virtual-tab events are queued and run once the channel borrows are done.
    let mut specials: Vec<ChatEvent> = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        evs.push(ev);
    }
    // the youtube lines whose turn has come
    for l in app.yt_pace.due(now as i64) {
        take_line(app, l, now);
        got = true;
    }
    for ev in evs {
        got = true;
        match ev {
            ChatEvent::Line(l) => {
                // youtube lines come a poll at a time: let them out a line at a time, in order
                if l.platform == Platform::Youtube && l.note.is_none() && l.stream.is_none() {
                    let ts = i64::try_from(l.extra.said_ms).unwrap_or(0);
                    let key = l.channel.to_ascii_lowercase();
                    for l in app.yt_pace.push(&key, ts, l, now as i64) {
                        take_line(app, l, now);
                    }
                } else {
                    take_line(app, l, now)
                }
            }
            ChatEvent::Replay(l) => {
                for l in route(app, l, now) {
                    deliver_replayed(app, l, now);
                }
            }
            ChatEvent::Origin {
                platform,
                id,
                sid,
                legs,
                chats,
            } => {
                // an id names one message anywhere: every tab that reads the platform hears it
                for c in app
                    .channels
                    .iter_mut()
                    .filter(|c| c.subs().any(|(p, _)| p == platform))
                {
                    c.filed_chats(platform, &id, &sid, legs, chats);
                }
            }
            ChatEvent::Announce { sid, text, at_ms } => {
                for c in app
                    .channels
                    .iter_mut()
                    .filter(|c| c.kind == heatsync_core::TabKind::Channel)
                {
                    c.announce(&sid, &text, at_ms);
                }
            }
            ChatEvent::FollowLive(live) => app.streams.seed_live(live),
            ChatEvent::FollowHistory(h) => special::follow_history(app, h),
            ChatEvent::FollowColors(c) => special::follow_colors(app, c),
            ChatEvent::Pin(p, c, pin) => set_pin(app, p, &c, pin),
            ChatEvent::YtVideo { key, video } => {
                app.refresh.yt_video.insert(key.to_ascii_lowercase(), video);
            }
            ChatEvent::YtNamed(named) => crate::ytnamed::relabel(app, named, now),
            ChatEvent::YtLive { key, on } => {
                app.live_tabs.mark(Platform::Youtube, &key, on);
            }
            // a room past the socket's ceiling: one plain line in its tab, so it is not silently dead
            ChatEvent::RoomFull(p, name) => {
                let words = heatsync_core::i18n::trf(
                    "proto.room_full",
                    &[("n", &heatsync_core::tablegs::SOCKET_ROOMS.to_string())],
                );
                if let Some(ch) = app.channels.iter_mut().find(|c| c.matches(p, &name)) {
                    ch.system(note_row(p, &words));
                }
            }
            ChatEvent::YtOff { key, off } => {
                app.live_tabs.mark_off_air(&key, off);
            }
            ChatEvent::Room(c, r) => {
                for l in app.rooms.update(&c, r) {
                    deliver(app, l, now);
                }
            }
            ChatEvent::Delete(d) => {
                // a delete sees every line first, those waiting for their turn too
                for l in app.yt_pace.flush() {
                    take_line(app, l, now);
                }
                crate::modtab::record(app, &d);
                crate::lock::told(app, &d);
                for c in app.channels.iter_mut() {
                    // youtube's frame names a video; an empty channel = any tab
                    // of that platform (the id still has to match a line).
                    let here = if d.channel.is_empty() {
                        c.subs().any(|(p, _)| p == d.platform)
                    } else {
                        c.matches(d.platform, &d.channel)
                    };
                    if here {
                        c.apply(&d);
                    }
                }
            }
            ChatEvent::ModBy(n) => crate::modtab::named(app, n),
            ChatEvent::Me(id) => app.special.my_id = Some(id),
            ChatEvent::Refs {
                platform,
                channel,
                id,
                emotes,
            } => crate::livepick::refs(app, platform, &channel, &id, emotes),
            ChatEvent::PendingRefs {
                platform,
                channel,
                user,
                th,
                emotes,
            } => crate::livepick::pending(app, platform, &channel, &user, &th, emotes),
            ChatEvent::Gifs { channel, id, gifs } => crate::livegif::told(app, &channel, &id, gifs),
            ChatEvent::SenderPick { login, pick } => crate::livepick::sender(app, &login, pick),
            ev @ (ChatEvent::Special(_)
            | ChatEvent::Echo(_)
            | ChatEvent::DmMessage { .. }
            | ChatEvent::DmGone(_)
            | ChatEvent::DmTyping(_)
            | ChatEvent::FeedHeat { .. }
            | ChatEvent::FeedHidden { .. }
            | ChatEvent::FeedDeleted { .. }
            | ChatEvent::FeedEdit { .. }) => specials.push(ev),
            ChatEvent::Account => special::account_changed(app),
            ChatEvent::Follows => talk::refresh_follows(app),
            ChatEvent::AccountSync => special::account_catch_up(app),
            ChatEvent::Inventory => crate::emotesync::inventory_changed(app),
            ChatEvent::InventoryRemoved { hash, name } => {
                crate::emotesync::inventory_removed(app, hash.as_deref(), name.as_deref())
            }
            ChatEvent::EmoteVer(v) => crate::emotesync::ver_seen(app, v),
            ChatEvent::SettingsPatch(keys) => special::settings_patched(app, &keys),
            ChatEvent::EmoteBlocked => crate::blocks::pushed(app),
            ChatEvent::Tabs { tabs, raw, rev } => crate::accounttabs::arrived(app, tabs, raw, rev),
            ChatEvent::TabsNone => crate::accounttabs::none(app),
            ChatEvent::EmoteUnblocked(key) => crate::blocks::unblocked(&key),
            ChatEvent::EmoteBlocksCleared => crate::blocks::cleared(),
            ChatEvent::Warned(why) => special::warned(app, &why),
            ChatEvent::Held { room, row } => app.panel.held(&room, row),
            ChatEvent::HeldSettled { room, id } => app.panel.settled(&room, &id),
            ChatEvent::Mute(m) => crate::mutesync::pushed(app, m),
            ChatEvent::EmoteChanged { keys, username } => {
                crate::emotesync::owner_changed(app, &keys, &username)
            }
            ChatEvent::RoomEmotes { platform, channel } => {
                crate::emotesync::room_changed(app, platform, &channel)
            }
            ChatEvent::Color { id, names, color } => {
                app.paints.set_color(id.as_deref(), &names, &color)
            }
            ChatEvent::Cosmetic(ids) => app.paints.invalidate(&ids),
            ChatEvent::Connected | ChatEvent::Disconnected => {
                if let Feed::Live { connected, .. } = &mut app.feed {
                    *connected = matches!(ev, ChatEvent::Connected);
                }
                // a reconnect re-reads every open room (spread out, see refresh.rs), and asks again
                // which of their lines went out through heatsync: the pushes of the gap were missed
                if app.refresh.socket(
                    matches!(ev, ChatEvent::Connected),
                    std::time::Instant::now(),
                ) {
                    reseed_origins(app);
                    special::account_catch_up(app);
                }
            }
            ChatEvent::Auth(ok) => special::auth(app, ok),
            ChatEvent::LoginEnded(why) => special::login_ended(app, why),
            ChatEvent::SendResult { ok, error, room } => {
                if !ok {
                    let why = error.unwrap_or_default();
                    let room_of_answer = room.clone();
                    // an answer that names its send settles that one; one that names none is the oldest waiting
                    let told = room.is_some_and(|(p, chan)| refuse_in(app, p, &chan, &why))
                        || refuse_relayed(app, &why);
                    // a refusal that found its line is a row where the line was; one that did not is said
                    // in the tab on screen
                    if !told && !refused_nowhere(app, room_of_answer.as_ref(), &why) {
                        app.status = Some(format!("send failed: {why}"));
                    }
                }
            }
        }
    }
    // first-game updates whose wait for a go-live ran out.
    got |= release_held(app, now);
    for ev in specials {
        special::event(app, ev);
    }
    special::drain_backlog(app);
    talk::drain(app);
    crate::devwhispers::tick(app);
    crate::devlive::tick(app);
    crate::accounttabs::sync(app);
    got
}

/// the server turned down a relayed send and no stand-in is left to say so: a red ✗ row with the reason, in
/// the room it names or else the tab on screen. its words are not on that frame, so the row has none.
/// false = no tab to put it in.
fn refused_nowhere(app: &mut App, room: Option<&(Platform, String)>, why: &str) -> bool {
    let at = match room {
        Some((p, chan)) => app.channels.iter().position(|c| c.matches(*p, chan)),
        None => Some(app.focus).filter(|&i| {
            app.channels
                .get(i)
                .is_some_and(|c| c.kind == heatsync_core::TabKind::Channel)
        }),
    };
    let Some(i) = at else { return false };
    let (platform, name) = match room {
        Some((p, chan)) => (*p, chan.clone()),
        None => (app.channels[i].platform, app.channels[i].name.clone()),
    };
    let who = if platform == Platform::Kick {
        app.me_kick.first()
    } else {
        app.me.first()
    };
    let who = who.map_or("you", String::as_str);
    let row = crate::sendmark::refused_row(platform, &name, who, "", why, crate::clock::now_secs());
    app.channels[i].system(row);
    true
}

/// the server turned down the relayed send to `chan` on `p`: the oldest stand-in waiting for that room says
/// why (the tab being looked at first), and its words come back to the box if that tab is where the person
/// is. false = no tab has one waiting.
fn refuse_in(app: &mut App, p: Platform, chan: &str, why: &str) -> bool {
    let n = app.channels.len();
    for i in (0..n).map(|d| (app.focus + d) % n.max(1)) {
        let Some(ch) = app.channels.get_mut(i) else {
            return false;
        };
        if let Some(words) = crate::sendmark::refuse(ch, p, chan, why) {
            crate::input::give_back(app, p, chan, &words);
            return true;
        }
    }
    false
}

/// the server said a relayed send (kick, youtube) did not go and named no room: it is the oldest
/// such line still waiting, in the tab being looked at first and then any other. that tab's stand-in
/// turns into the reason, and its words come back to the box if that tab is where the person is.
/// false = no tab has one waiting.
fn refuse_relayed(app: &mut App, why: &str) -> bool {
    let n = app.channels.len();
    for i in (0..n).map(|d| (app.focus + d) % n.max(1)) {
        let Some(ch) = app.channels.get_mut(i) else {
            return false;
        };
        if let Some((p, name, words)) = crate::sendmark::refuse_relayed(ch, why) {
            crate::input::give_back(app, p, &name, &words);
            return true;
        }
    }
    false
}

/// a channel's own room (not the mentions, feed, whispers or mod log tab).
fn ch_kind_is_room(ch: &heatsync_core::Channel) -> bool {
    ch.kind == heatsync_core::TabKind::Channel
}

/// a row this app says about itself (a confirmation, a refusal, a sender's complaint): a note in
/// the tab that wears no platform mark (see `layout::wears_mark`). every client-voiced row is
/// built here, so none can forget the flag.
pub(crate) fn note_row(platform: Platform, text: &str) -> Message {
    Message {
        platform,
        user: String::new(),
        text: String::new(),
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note: Some(heatsync_core::Note {
            kind: heatsync_core::NoteKind::Notice,
            what: text.to_string(),
        }),
        extra: Extra {
            local: true,
            ..Extra::default()
        },
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

/// twitch sender feedback → a system line in the tab it belongs to (so a
/// rejection stays in scrollback). connection-wide notes have no tab: they are said in the tab on screen.
pub(crate) fn drain_twitch(app: &mut App) {
    drain_notes(app, Platform::Twitch);
    drain_notes(app, Platform::Kick);
}

fn drain_notes(app: &mut App, platform: Platform) {
    let rx = match platform {
        Platform::Kick => &app.kick_notes,
        _ => &app.twitch_notes,
    };
    let Some(rx) = rx else { return };
    // taken out first: handing a refused line back needs the whole app
    let notes: Vec<_> = rx.try_iter().collect();
    for n in notes {
        if let (Some(name), Some(lock)) = (&n.channel, n.lock) {
            crate::lock::noted(app, platform, name, lock);
        }
        // said as a row in its own tab when it has one; the tab on screen says the rest
        let mut told = false;
        if let Some(name) = &n.channel {
            let mut back = None;
            if let Some(ch) = app.channels.iter_mut().find(|c| c.matches(platform, name)) {
                // automod holding a line is not a refusal: it stays, marked, and may still post
                let held = n.held && crate::sendmark::hold(ch, platform, name);
                if !held {
                    told = true;
                    match crate::sendmark::refuse(ch, platform, name, &n.text) {
                        Some(words) => back = Some(words),
                        None => ch.system(note_row(platform, &n.text)),
                    }
                }
            }
            if let Some(words) = back {
                crate::input::give_back(app, platform, name, &words);
            }
        }
        if !told {
            app.status = Some(n.text);
        }
    }
}

/// is `user` one of my names on `platform`? case and a leading `@` (a youtube handle) don't matter, and a name
/// of mine on another platform is a stranger here (the same names the ping check goes by).
fn is_me(names: crate::layout::Names, platform: Platform, user: &str) -> bool {
    let u = heatsync_core::filter::key(user);
    !u.is_empty()
        && names
            .on(platform)
            .iter()
            .any(|n| heatsync_core::filter::key(n) == u)
}

/// finished heatsync sends / mod actions → a line in the tab they belong to (so
/// a confirmation or a refusal stays in scrollback); one with no tab is said in the tab on screen.
/// a clean send has no words: nothing to say.
pub(crate) fn drain_hs(app: &mut App) {
    while let Ok(names) = app.names_rx.try_recv() {
        // each answer names the linked kick login outright: an unlinked or
        // changed one drops out, so a recycled name can't count as mine
        if !names.is_empty() {
            app.me_kick.clear();
            // the account answered again: the feeds a send found unlinked are asked once more
            app.unlinked.clear();
        }
        for (plat, n) in names {
            if plat == Platform::Kick {
                app.me_kick.push(n.clone());
            }
            if plat == Platform::Twitch && !app.me_twitch.iter().any(|m| m.eq_ignore_ascii_case(&n))
            {
                app.me_twitch.push(n.clone());
            }
            if plat == Platform::Youtube && !app.me_yt.iter().any(|m| m.eq_ignore_ascii_case(&n)) {
                app.me_yt.push(n.clone());
            }
            if !app.me.iter().any(|m| m.eq_ignore_ascii_case(&n)) {
                app.me.push(n);
            }
        }
    }
    while let Ok(n) = app.hs_notes.try_recv() {
        if n.logged_out {
            app.hs = None; // the session file is already gone; stop using the dead login
            crate::liststore::account_gone(app); // and what it listed is not whoever signs in next's
        }
        // the account would not take a block change made here: put it back before saying so
        if let Some(u) = n.undo {
            crate::blocks::undo(app, u);
        }
        if n.sent {
            // the server took the line: now its emotes count as used
            crate::input::record_use(app, &n.used);
        }
        if n.sent {
            app.unlinked.remove(&n.platform);
        }
        if n.text.is_empty() {
            continue;
        }
        // a mod action may have started, locked or paid out a prediction: look again soon
        if !n.is_send && n.platform == Platform::Twitch {
            app.preds.ask_again(&n.channel.to_lowercase());
        }
        // the account is not linked there (or lapsed): a known state, so the feed is left out of the next
        // merged sends. the refusal below is still a red row every time, with its words
        if n.is_send && n.link {
            app.unlinked.insert(n.platform);
        }
        let mut back = None;
        let mut told = false;
        if let Some(ch) = app
            .channels
            .iter_mut()
            .find(|c| c.matches(n.platform, &n.channel))
        {
            told = true;
            match n
                .is_send
                .then(|| crate::sendmark::refuse(ch, n.platform, &n.channel, &n.text))
            {
                Some(Some(words)) => back = Some(words),
                // a send turned down with no stand-in left to carry it (it timed out first): still a red
                // row with the words, never a plain note
                Some(None) if !n.words.is_empty() => {
                    let who = if n.platform == Platform::Kick {
                        app.me_kick.first()
                    } else {
                        app.me.first()
                    };
                    let who = who.map_or("you", String::as_str);
                    ch.system(crate::sendmark::refused_row(
                        n.platform,
                        &n.channel,
                        who,
                        &n.words,
                        &n.text,
                        crate::clock::now_secs(),
                    ));
                }
                _ => ch.system(note_row(n.platform, &n.text)),
            }
        }
        if let Some(words) = back {
            crate::input::give_back(app, n.platform, &n.channel, &words);
        }
        // a tab that has the row needs no second saying
        if !told {
            app.status = Some(n.text);
        }
    }
}

/// merge finished emote loads into the cache (every wake — a built emote is on
/// screen the next frame, never parked until the tick). true when an emote picture
/// finished loading: the next frame must be laid out again.
pub(crate) fn pump_loads(app: &mut App) -> bool {
    // a sender's emote set arriving redraws their lines already on screen (the tick sweep fetches the pictures)
    app.paints.set_stv(app.show.seventv);
    let fresh = app.paints.pump();
    if !fresh.is_empty() {
        app.paints
            .rescan(&mut app.channels, &fresh, app.personal.on());
    }
    app.heat.pump();
    // a streamer's twitch colour landing restyles the rows that name them
    let coloured = app.special.follow.pump();
    app.previews.pump(app.alerts.streamer);
    app.badges.pump();
    crate::card::pump(app);
    crate::archive::pump(app);
    app.update.again(std::time::Instant::now());
    let news = app.update.pump();
    // both backends are pumped: a picture the other one was asked for before the client moved still lands
    let pics = app.store.as_mut().is_some_and(|s| s.pump());
    if let Some(fb) = &mut app.fb {
        fb.pump();
    }
    // a picture paint's colours landing restyles the names already on screen
    let painted = app.paints.take_swatched();
    pics || news || painted || coloured
}

/// when the focused tab's last lines were last asked for their pictures. a line asks once as it
/// lands (`drain_feed`); this sweep is for what that misses: another tab coming into view, stripes or
/// big lines turned on (other pictures), and an emote the cache let go. so it runs when the tab or
/// those settings change, else once a second, not on every tick.
#[derive(Default)]
pub(crate) struct Sweep {
    last: Option<((usize, bool, bool), Instant)>,
}

/// how long a sweep of the same tab and settings holds.
const SWEEP_EVERY: Duration = Duration::from_secs(1);

impl Sweep {
    /// is a sweep due for `now` and these settings? marks it done when so.
    fn due(&mut self, what: (usize, bool, bool), now: Instant) -> bool {
        let fresh = self
            .last
            .is_some_and(|(w, at)| w == what && now.saturating_duration_since(at) < SWEEP_EVERY);
        if !fresh {
            self.last = Some((what, now));
        }
        !fresh
    }
}

/// the slow-cadence work: heat decay, the mock driver, and a prefetch sweep of
/// the focused channel only (covers focus switches and cache-evicted emotes;
/// arrival-time scans in drain_feed cover everything else).
pub(crate) fn tick_advance(app: &mut App, sweep: &mut Sweep) {
    // a season's own picture picked in the box stops being a pick when its season ends
    let live = app.season();
    app.picks.expire_seasons(live);
    // a chat log that could not be written says so once (it has stopped)
    if let Some(t) = app.chatlog.trouble() {
        app.status = Some(t);
    }
    let App {
        channels,
        emotes,
        feed,
        store,
        fb,
        focus,
        big_lines,
        badges,
        me,
        me_twitch,
        me_kick,
        me_yt,
        zebra,
        marks,
        previews,
        alerts,
        paints,
        show,
        ..
    } = app;
    let names = crate::layout::Names::of(me, me_twitch, me_kick, me_yt);
    match feed {
        Feed::Mock(driver) => {
            let before: Vec<u64> = channels.iter().map(|c| c.seq).collect();
            driver.tick(channels);
            // the demo's lines are counted for /summary as live ones are
            let now = crate::clock::now_ms().unsigned_abs();
            for (i, ch) in channels.iter_mut().enumerate() {
                let new = ch.seq.saturating_sub(before[i]) as usize;
                let set = emotes
                    .get(i)
                    .map_or(EmoteSet::none(), |e| e.for_line(ch.platform, &ch.name));
                for m in ch.messages.iter().rev().take(new) {
                    let pinged = crate::layout::pings_me(m, names);
                    crate::summary::count(&mut ch.tally, m, pinged, set, now);
                }
            }
        }
        Feed::Live { start, .. } => {
            let now = start.elapsed().as_millis() as u64;
            for ch in channels.iter_mut() {
                ch.cool(now);
            }
        }
    }
    let secs = crate::clock::now_secs();
    for ch in channels.iter_mut() {
        crate::sendmark::lapse(ch, secs);
    }
    let due = sweep.due((*focus, *zebra, *big_lines), Instant::now());
    if let Some(ch) = channels.get(*focus).filter(|_| due) {
        for m in backlog(ch) {
            let under = crate::zebra::under(m, names, *zebra, marks.first);
            request_stacks(
                store,
                fb,
                emotes[*focus].for_row(m),
                m.refs(),
                &m.text,
                *big_lines,
                under,
            );
            badges.want_extras(m);
            let uid = sender_uid(ch, m);
            let stv = show
                .seventv
                .then(|| paints.look_for(uid, &m.user, m.color.is_some()))
                .flatten()
                .and_then(|l| l.stv_badge.clone());
            badges.request(
                store,
                fb,
                ch,
                m,
                under,
                crate::badgepics::Lookups {
                    stv: stv.as_deref(),
                    uid,
                },
            );
            if let Some(months) = plus_months_of(paints, uid, m) {
                crate::plusmark::request(store, fb, badges.on(), under, months);
            }
            // a link in what is on screen: ask heatsync what it is (only when the switch is on)
            if previews.active(alerts.streamer) {
                previews.want(&m.text);
            }
        }
    }
    badges.sweep(store.is_some() || fb.is_some(), channels);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{forward, ChatEvent};
    use heatsync_core::emote::Emote;
    use heatsync_core::{proto, Unread};
    use std::sync::mpsc::{channel, Sender};

    /// a live-mode app (x_7 twitch, ex_p5 kick, vid1 youtube): frames pushed into
    /// the sender reach the tabs through the real drain, as net.rs hands them over.
    fn live() -> (App, Sender<ChatEvent>) {
        let mut a = crate::special::tests::app();
        let (tx, rx) = channel();
        a.feed = Feed::Live {
            rx,
            start: Instant::now(),
            connected: true,
        };
        a.channels
            .push(heatsync_core::Channel::new("vid1", Platform::Youtube, 50));
        a.emotes.push(EmoteSet::new().into());
        (a, tx)
    }

    /// one raw ws frame in, drained into the tabs.
    fn frame(a: &mut App, tx: &Sender<ChatEvent>, raw: &str) {
        assert!(forward(proto::parse(raw), tx));
        drain_feed(a);
        settle_paced(a);
    }

    fn texts(a: &App, tab: usize) -> Vec<&str> {
        a.channels[tab]
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect()
    }

    const KICK_TAB: usize = 1;
    const YT_TAB: usize = 2;

    // a block, a ping rule or a name change made on another device reaches the terminal as it happens, not at
    // the next reconnect: each frame ends in the same account catch-up a reconnect runs
    #[test]
    fn an_account_frame_from_another_device_reads_the_account_again() {
        use crate::hsauth::testkit::{client as fake_client, Fake};
        for raw in [
            r#"{"type":"user:blocked","blocked_user_id":"7","timestamp":1}"#,
            r#"{"type":"user:unblocked","blocked_user_id":"7","timestamp":1}"#,
            r#"{"type":"mention-rules:changed"}"#,
            r#"{"type":"own-name:changed"}"#,
            r#"{"type":"you:changed","what":"display"}"#,
        ] {
            let f = Fake::new((0..24).map(|_| Ok((200, serde_json::json!({})))).collect());
            let (mut a, tx) = live();
            a.hs = Some(fake_client(&f));
            frame(&mut a, &tx, raw);
            let t = Instant::now();
            while !f
                .seen
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.1.ends_with("/api/cli/blocks"))
            {
                assert!(
                    t.elapsed() < Duration::from_secs(5),
                    "{raw}: nothing was read"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    // an emote unblocked on the site (or the account's blocks cleared) stops being hidden here: before this
    // the union saved in the config only ever grew
    #[test]
    fn an_unblock_or_a_clear_on_another_device_lifts_the_block_here() {
        let (mut a, tx) = live();
        let acct = |n: u32| format!("ztest-feed-acct-{n}");
        heatsync_core::block::merge_keys([acct(1), acct(2)]);
        assert!(heatsync_core::block::list()
            .iter()
            .any(|(k, _)| *k == acct(1)));
        frame(
            &mut a,
            &tx,
            &format!(r#"{{"type":"emote:unblocked","hash":"{}"}}"#, acct(1)),
        );
        let held = |k: String| heatsync_core::block::list().iter().any(|(h, _)| *h == k);
        assert!(!held(acct(1)) && held(acct(2)), "only the key named goes");
        frame(&mut a, &tx, r#"{"type":"emote:blocks-cleared"}"#);
        assert!(!held(acct(2)), "what only the account named goes");
    }

    #[test]
    fn a_stream_event_lights_its_tab_unless_the_tab_light_is_off() {
        let switched = r##"{"type":"stream:update","platform":"kick","channel":"ex_p5",
            "isLive":true,"game":"Elden Ring","title":"t","prevGame":"Just Chatting","prevTitle":"t"}"##;
        let (mut a, tx) = live();
        a.focus = 0;
        frame(&mut a, &tx, switched);
        assert_eq!(a.channels[KICK_TAB].unread(), Unread::Event);
        let (mut a, tx) = live();
        a.focus = 0;
        a.event_light = false;
        frame(&mut a, &tx, switched);
        assert_eq!(
            a.channels[KICK_TAB].messages.len(),
            1,
            "the row still lands"
        );
        assert_eq!(
            a.channels[KICK_TAB].unread(),
            Unread::Chat,
            "the tab is not lit"
        );
    }

    const XMAS: &str = "01FNXTBTSR0001BCZZ99DVHQN2";

    fn twitch_line(id: &str, user: &str, text: &str, at_ms: u64) -> String {
        format!(
            r#"{{"type":"irc:message","channel":"x_7","message":{{"type":"privmsg","id":"{id}","username":"{user}","content":"{text}","timestamp":{at_ms}}}}}"#
        )
    }

    fn refs_frame(room: &str, id: &str) -> String {
        format!(
            r#"{{"type":"chat:refs","platform":"twitch","channel":"{room}","messageId":"{id}","refs":{{"YEPPERS":{{"p":"7tv","id":"{XMAS}"}}}}}}"#
        )
    }

    fn picture_of_word(a: &App, tab: usize, id: &str) -> Option<String> {
        let m = a.channels[tab]
            .messages
            .iter()
            .find(|m| m.id.as_deref() == Some(id))?;
        m.refs().get("YEPPERS").map(|e| e.url.clone())
    }

    // a heatsync sender's pick is told to the room by the line's message id, on its own socket: it may come
    // after the line (the line is changed) or before it (the pick waits), and it is the line's own, never
    // another line's, another room's or the room's emote of that word
    #[test]
    fn a_senders_pick_told_to_the_room_reaches_the_line_in_either_order() {
        let (mut a, tx) = live();
        let now = crate::clock::now_ms().unsigned_abs();
        frame(&mut a, &tx, &twitch_line("m1", "amy", "hi YEPPERS", now));
        assert_eq!(picture_of_word(&a, 0, "m1"), None);
        frame(&mut a, &tx, &refs_frame("X_7", "m1"));
        assert_eq!(
            picture_of_word(&a, 0, "m1").as_deref(),
            Some(&format!("https://cdn.7tv.app/emote/{XMAS}/1x.webp")[..]),
            "the line already on screen takes the pick"
        );
        // told first: it waits for its line
        frame(&mut a, &tx, &refs_frame("x_7", "m2"));
        frame(&mut a, &tx, &twitch_line("m2", "bob", "YEPPERS", now));
        frame(&mut a, &tx, &twitch_line("m3", "bob", "YEPPERS", now));
        assert!(picture_of_word(&a, 0, "m2").is_some());
        assert_eq!(
            picture_of_word(&a, 0, "m3"),
            None,
            "the next line is its own"
        );
        // a room no tab holds is never kept
        frame(&mut a, &tx, &refs_frame("nobody", "m9"));
        assert_eq!(a.livepicks.lines(), 2, "only the rooms here are kept");
    }

    fn gif_frame(room: &str, id: &str, text: &str) -> String {
        format!(
            r#"{{"type":"chat:gif","platform":"twitch","channel":"{room}","messageId":"{id}","gifs":[{{"text":"{text}","url":"https://media4.giphy.com/media/abc/giphy.gif?cid=x"}}]}}"#
        )
    }

    fn gif_of_line(a: &App, id: &str) -> Option<(String, Option<String>)> {
        let m = a.channels[0]
            .messages
            .iter()
            .find(|m| m.id.as_deref() == Some(id))?;
        let url = m.refs().get("[Mood_GIF]").map(|e| e.url.clone());
        Some((m.text.clone(), url))
    }

    // twitch's gif keyboard says only a caption; the room's `chat:gif` frame names the picture by the line's
    // id, before or after the line, and the caption becomes the picture's word: never another line's with the
    // same words, never an address off the gif hosts
    #[test]
    fn a_gif_told_to_the_room_dresses_the_caption_in_either_order() {
        let (mut a, tx) = live();
        let now = crate::clock::now_ms().unsigned_abs();
        frame(&mut a, &tx, &twitch_line("g1", "amy", "[Mood GIF]", now));
        assert_eq!(gif_of_line(&a, "g1").unwrap().1, None, "the caption alone");
        frame(&mut a, &tx, &gif_frame("X_7", "g1", "[Mood GIF]"));
        let (text, url) = gif_of_line(&a, "g1").unwrap();
        assert_eq!(text, "[Mood_GIF]");
        assert_eq!(
            url.as_deref(),
            Some("https://media4.giphy.com/media/abc/giphy.gif"),
            "the line already on screen takes the picture, the query gone"
        );
        // told first: it waits for its line, and the line after it with the same words is its own
        frame(&mut a, &tx, &gif_frame("x_7", "g2", "[Mood GIF]"));
        frame(&mut a, &tx, &twitch_line("g2", "bob", "[Mood GIF]", now));
        frame(&mut a, &tx, &twitch_line("g3", "bob", "[Mood GIF]", now));
        assert_eq!(gif_of_line(&a, "g2").unwrap().0, "[Mood_GIF]");
        assert_eq!(gif_of_line(&a, "g3").unwrap(), ("[Mood GIF]".into(), None));
        // a room no tab holds is never kept, and an address off the gif hosts draws nothing
        frame(&mut a, &tx, &gif_frame("nobody", "g9", "[Mood GIF]"));
        assert_eq!(a.livegifs.lines(), 2, "only the rooms here are kept");
        frame(&mut a, &tx, &twitch_line("g4", "cy", "[Mood GIF]", now));
        frame(
            &mut a,
            &tx,
            r#"{"type":"chat:gif","platform":"twitch","channel":"x_7","messageId":"g4","gifs":[{"text":"[Mood GIF]","url":"https://evil.example/a.gif"}]}"#,
        );
        assert_eq!(gif_of_line(&a, "g4").unwrap(), ("[Mood GIF]".into(), None));
    }

    // `emote:broadcast` names no line, only who said the word: it dresses their line of the last moments
    // that holds the word, else waits for their next; the same word of anyone else, or in a line that
    // does not hold it, is left alone
    #[test]
    fn a_senders_broadcast_word_dresses_their_own_lines_only() {
        let (mut a, tx) = live();
        let now = crate::clock::now_ms().unsigned_abs();
        let said = |who: &str| {
            format!(
                r##"{{"type":"emote:broadcast","username":"{who}","emoteName":"YEPPERS","emoteData":{{
                "url":"https://cdn.7tv.app/emote/{XMAS}/1x.webp","provider":"7tv"}}}}"##
            )
        };
        frame(&mut a, &tx, &twitch_line("a1", "amy", "YEPPERS", now));
        frame(&mut a, &tx, &twitch_line("b1", "bob", "no word here", now));
        frame(
            &mut a,
            &tx,
            &twitch_line("c1", "cy", "YEPPERS", now - 60_000),
        );
        frame(&mut a, &tx, &said("Amy"));
        assert!(
            picture_of_word(&a, 0, "a1").is_some(),
            "their line on screen"
        );
        assert_eq!(picture_of_word(&a, 0, "b1"), None);
        assert_eq!(
            picture_of_word(&a, 0, "c1"),
            None,
            "too old, and not theirs"
        );
        // told before the line: it waits for the next line of theirs that names the word
        frame(&mut a, &tx, &said("bob"));
        assert_eq!(
            picture_of_word(&a, 0, "b1"),
            None,
            "that line has no such word"
        );
        frame(&mut a, &tx, &twitch_line("b2", "Bob", "so YEPPERS", now));
        assert!(picture_of_word(&a, 0, "b2").is_some());
        frame(&mut a, &tx, &twitch_line("b3", "bob", "YEPPERS", now));
        assert_eq!(
            picture_of_word(&a, 0, "b3"),
            None,
            "one told word is one send"
        );
        // your own word is never taken from the room
        a.me.push("me".into());
        frame(&mut a, &tx, &said("me"));
        frame(&mut a, &tx, &twitch_line("e1", "me", "YEPPERS", now));
        assert_eq!(picture_of_word(&a, 0, "e1"), None);
    }

    #[test]
    fn a_link_on_screen_is_asked_about_only_with_previews_on_and_not_in_streamer_mode() {
        let say = |text: &str| {
            format!(
                r##"{{"type":"irc:message","channel":"x_7","message":{{"username":"bob","displayName":"bob","content":"{text}"}}}}"##
            )
        };
        let sweep = |a: &mut App| tick_advance(a, &mut Sweep::default());
        let (mut a, tx) = live();
        frame(&mut a, &tx, &say("look https://example.org/a"));
        sweep(&mut a);
        assert!(
            a.previews.pending_for_test().is_empty(),
            "off by default: nothing asked"
        );
        let (mut a, tx) = live();
        a.previews.on = true;
        frame(&mut a, &tx, &say("look https://example.org/a"));
        sweep(&mut a);
        assert_eq!(a.previews.pending_for_test(), ["https://example.org/a"]);
        let (mut a, tx) = live();
        a.previews.on = true;
        a.alerts.streamer = true;
        frame(&mut a, &tx, &say("look https://example.org/a"));
        sweep(&mut a);
        assert!(
            a.previews.pending_for_test().is_empty(),
            "streamer mode: nothing asked"
        );
    }

    #[test]
    fn a_twitch_chatters_heat_is_asked_for_and_only_with_the_bar_on() {
        let say = |user: &str| {
            format!(
                r##"{{"type":"irc:message","channel":"x_7","message":{{"username":"{user}","displayName":"{user}","content":"hi"}}}}"##
            )
        };
        let (mut a, tx) = live();
        frame(&mut a, &tx, &say("Bob"));
        assert_eq!(
            a.heat.pending_for_test(),
            ["bob"],
            "asked by login, in lowercase"
        );
        let (mut a, tx) = live();
        a.marks.badge = false;
        frame(&mut a, &tx, &say("Bob"));
        assert!(
            a.heat.pending_for_test().is_empty(),
            "off: nothing is asked"
        );
        // a kick chatter is not twitch's: no heat is asked
        let (mut a, tx) = live();
        frame(
            &mut a,
            &tx,
            r##"{"type":"kick-chat-message","data":{"channel":"ex_p5","username":"kim","content":"hi"}}"##,
        );
        assert!(a.heat.pending_for_test().is_empty());
    }

    #[test]
    fn timeouts_fold_into_one_row_unless_folding_them_is_switched_off() {
        let out = |who: &str| {
            format!(
                r##"{{"type":"irc:message","channel":"x_7","message":{{"type":"clearchat","targetUsername":"{who}","banDuration":60}}}}"##
            )
        };
        let (mut a, tx) = live();
        assert!(
            a.collapse_timeouts,
            "folded by default, like the desktop app"
        );
        frame(&mut a, &tx, &out("bob"));
        frame(&mut a, &tx, &out("cat"));
        assert_eq!(a.channels[0].messages.len(), 1, "one run");
        assert!(a.channels[0].messages[0]
            .extra
            .run
            .as_deref()
            .is_some_and(|r| r.many()));
        let (mut a, tx) = live();
        a.collapse_timeouts = false;
        frame(&mut a, &tx, &out("bob"));
        frame(&mut a, &tx, &out("cat"));
        assert_eq!(a.channels[0].messages.len(), 2, "every one keeps its row");
        assert!(a.channels[0].messages.iter().all(|m| m.extra.run.is_none()));
    }

    // a youtube line in a merged tab wears the platform its own frame names, never the tab's first leg
    #[test]
    fn a_youtube_line_in_a_twitch_and_youtube_tab_wears_y_not_t() {
        use crate::layout::{layout_message, EmoteMode, Look};
        let (mut a, tx) = live();
        let mut tab = heatsync_core::Channel::new("nl_demo1", Platform::Twitch, 50);
        tab.extra = vec![(Platform::Youtube, "@examplename".into())];
        a.channels.push(tab);
        a.emotes.push(EmoteSet::new().into());
        let i = a.channels.len() - 1;
        frame(
            &mut a,
            &tx,
            r#"{"type":"youtube:chat","videoId":"W4c5CM1el64","channelId":"@examplename",
                "messages":[{"id":"y1","user":"zed","authorChannelId":"UCzed","text":"yo"}]}"#,
        );
        let m = a.channels[i]
            .messages
            .back()
            .expect("the youtube line lands in the merged tab");
        assert_eq!(m.platform, Platform::Youtube);
        let look = Look {
            tag_platform: true,
            ..Look::default()
        };
        let rows = layout_message(m, &EmoteSet::new(), EmoteMode::Text, 60, &look);
        let row: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(row.starts_with("[Y] "), "{row}");
    }

    // a youtube poll is a batch: it drips out a line at a time, in order, and never lands as one block
    #[test]
    fn a_youtube_batch_drips_in_order_and_never_as_one_block() {
        let (mut a, tx) = live();
        let mut tab = heatsync_core::Channel::new("nl_demo1", Platform::Twitch, 50);
        tab.extra = vec![(Platform::Youtube, "@examplename".into())];
        a.channels.push(tab);
        a.emotes.push(EmoteSet::new().into());
        let i = a.channels.len() - 1;
        let msgs: Vec<String> = (0..4)
            .map(|n| {
                format!(
                    r#"{{"id":"y{n}","user":"zed","authorChannelId":"UCzed","text":"line {n}","timestamp":{}}}"#,
                    1_700_000_000_000u64 + n * 100
                )
            })
            .collect();
        let raw = format!(
            r#"{{"type":"youtube:chat","videoId":"W4c5CM1el64","channelId":"@examplename","messages":[{}]}}"#,
            msgs.join(",")
        );
        assert!(forward(proto::parse(&raw), &tx));
        drain_feed(&mut a);
        let n = |a: &App| a.channels[i].messages.len();
        assert_eq!(n(&a), 1, "the first at once, the rest wait their turn");
        let mut seen = n(&a);
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drain_feed(&mut a);
            assert!(n(&a) <= seen + 1, "a block of lines landed at once");
            seen = n(&a);
            if seen == 4 {
                break;
            }
        }
        let said: Vec<&str> = a.channels[i]
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect();
        assert_eq!(said, ["line 0", "line 1", "line 2", "line 3"]);
    }

    #[test]
    fn a_line_with_a_known_ticket_draws_its_senders_picks() {
        let (mut a, tx) = live();
        let pog = heatsync_core::emote::msg_ref("Pog", "https://cdn.hs/p.webp", "7tv", false)
            .unwrap()
            .into_pick();
        a.tickets.hold_for_test(77, vec![pog]);
        let say = |id: &str, text: String| {
            serde_json::json!({"type": "youtube:chat", "videoId": "vid1",
                "messages": [{"id": id, "user": "zed", "authorChannelId": "UCzed", "text": text}]})
            .to_string()
        };
        frame(
            &mut a,
            &tx,
            &say("t1", heatsync_core::dupe::with_ticket("hi Pog", 77)),
        );
        let m = a.channels[YT_TAB].messages.back().unwrap();
        assert_eq!((m.text.as_str(), m.extra.ticket), ("hi Pog", Some(77)));
        assert!(m.refs().get("Pog").is_some());
        let uid = m.uid.clone();
        assert!(uid.is_some());
        // another ticket, not known yet: the line is plain until its answer comes
        frame(
            &mut a,
            &tx,
            &say("t2", heatsync_core::dupe::with_ticket("yo Pog", 78)),
        );
        let m = a.channels[YT_TAB].messages.back().unwrap();
        assert_eq!(m.extra.ticket, Some(78));
        assert!(m.refs().get("Pog").is_none());
    }

    // the feed's word reaches the tab bar: a youtube tab wears the live mark while its feed is connected
    #[test]
    fn a_youtube_live_word_marks_and_clears_its_tab() {
        let (mut a, tx) = live();
        assert!(!a.live_tabs.has(&a.channels[YT_TAB]));
        tx.send(ChatEvent::YtLive {
            key: "vid1".into(),
            on: true,
        })
        .unwrap();
        drain_feed(&mut a);
        assert!(a.live_tabs.has(&a.channels[YT_TAB]));
        tx.send(ChatEvent::YtLive {
            key: "vid1".into(),
            on: false,
        })
        .unwrap();
        drain_feed(&mut a);
        assert!(!a.live_tabs.has(&a.channels[YT_TAB]));
    }

    // the server refused a join on a full socket: that room's tab says so in one plain note, no other tab does
    #[test]
    fn a_room_the_full_socket_refused_says_so_in_its_own_tab_once() {
        let (mut a, tx) = live();
        let (before, other) = (
            a.channels[YT_TAB].messages.len(),
            a.channels[0].messages.len(),
        );
        tx.send(ChatEvent::RoomFull(Platform::Youtube, "VID1".into()))
            .unwrap();
        drain_feed(&mut a);
        let rows = &a.channels[YT_TAB].messages;
        assert_eq!(rows.len(), before + 1);
        let m = rows.back().unwrap();
        let what = &m.note.as_ref().unwrap().what;
        assert!(what.contains("50") && m.extra.local, "{what:?}");
        assert_eq!(a.channels[0].messages.len(), other);
    }

    // the feed's word reaches the box: a youtube chip is struck while its feed is off the air, plain again when it
    // is back, and a feed that never answered is not struck
    #[test]
    fn a_youtube_off_air_word_strikes_and_clears_its_chip() {
        let (mut a, tx) = live();
        assert!(!a.live_tabs.is_off_air("Vid1"));
        for (off, want) in [(true, true), (false, false)] {
            tx.send(ChatEvent::YtOff {
                key: "vid1".into(),
                off,
            })
            .unwrap();
            drain_feed(&mut a);
            assert_eq!(a.live_tabs.is_off_air("Vid1"), want, "case never matters");
        }
    }

    #[test]
    fn a_youtube_connected_that_brings_the_name_relabels_the_tab_and_its_line() {
        let (mut a, tx) = live();
        frame(
            &mut a,
            &tx,
            r#"{"type":"youtube:status","videoId":"vid1","status":"connected","channelName":"","title":""}"#,
        );
        assert_eq!(a.channels[YT_TAB].label(), "vid1");
        let before = a.channels[YT_TAB].messages.len();
        let named = |was: &str, line| crate::ytnamed::Named {
            key: "vid1".into(),
            was: Some(was.into()),
            owner: "Peanut".into(),
            title: "games night".into(),
            line,
        };
        tx.send(ChatEvent::YtNamed(named("", None))).unwrap();
        drain_feed(&mut a);
        let ch = &a.channels[YT_TAB];
        assert_eq!(ch.label(), "Peanut", "the tab shows the channel's name");
        assert_eq!(ch.messages.len(), before, "no second line");
        let m = ch.messages.back().unwrap();
        assert_eq!(
            m.note.as_ref().unwrap().what,
            heatsync_core::proto::yt_connected("Peanut")
        );
        assert_eq!(m.text, "games night");
        // its line gone from the tab: the news goes in as a line of its own
        a.channels[YT_TAB].messages.clear();
        let line = match proto::parse(
            r#"{"type":"youtube:status","videoId":"vid1","status":"connected","channelName":"Peanut","title":"t"}"#,
        ) {
            proto::Event::YtStatus { line, .. } => line,
            e => panic!("{e:?}"),
        };
        tx.send(ChatEvent::YtNamed(named("Nobody", line))).unwrap();
        drain_feed(&mut a);
        assert_eq!(a.channels[YT_TAB].messages.len(), 1);
    }

    #[test]
    fn a_connected_that_names_the_channel_at_once_labels_the_tab_and_a_new_title_retells_it() {
        let (mut a, tx) = live();
        let status = |title: &str| {
            format!(
                r#"{{"type":"youtube:status","videoId":"vid1","status":"connected","channelName":"Peanut","title":"{title}"}}"#
            )
        };
        let mut connected = crate::ytnamed::Connected::default();
        // as net.rs hands it over: every `connected` takes the relabelling way
        let mut hear = |a: &mut App, raw: &str| {
            let proto::Event::YtStatus {
                key,
                video,
                status,
                owner,
                title,
                line,
            } = proto::parse(raw)
            else {
                panic!("{raw}")
            };
            let (was, owner, title) = match connected.judge(&key, &status, &video, &owner, &title) {
                crate::ytnamed::Said::Line => (None, owner, title),
                crate::ytnamed::Said::Named { was, owner, title } => (Some(was), owner, title),
                crate::ytnamed::Said::Nothing => return,
            };
            let named = crate::ytnamed::Named {
                key,
                was,
                owner,
                title,
                line,
            };
            tx.send(ChatEvent::YtNamed(named)).unwrap();
            drain_feed(a);
        };
        let before = a.channels[YT_TAB].messages.len();
        hear(&mut a, &status("games"));
        let ch = &a.channels[YT_TAB];
        assert_eq!(ch.label(), "Peanut", "named by its first connected");
        assert_eq!(ch.messages.len(), before + 1);
        hear(&mut a, &status("games day 2"));
        let ch = &a.channels[YT_TAB];
        assert_eq!(ch.messages.len(), before + 1, "a new title is no new line");
        assert_eq!(ch.messages.back().unwrap().text, "games day 2");
        hear(&mut a, &status("games day 2"));
        assert_eq!(a.channels[YT_TAB].messages.len(), before + 1);
        // one that comes back without its title keeps the line's
        hear(&mut a, &status(""));
        let ch = &a.channels[YT_TAB];
        assert_eq!(ch.messages.len(), before + 1);
        assert_eq!(ch.messages.back().unwrap().text, "games day 2");
    }

    #[test]
    fn the_sweep_runs_on_a_change_of_tab_or_look_else_once_a_second() {
        let mut s = Sweep::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        assert!(s.due((0, false, false), at(0)), "the first");
        assert!(
            !s.due((0, false, false), at(200)),
            "the next tick: nothing new to ask"
        );
        assert!(s.due((1, false, false), at(400)), "another tab");
        assert!(s.due((1, true, false), at(600)), "stripes on");
        assert!(s.due((1, true, true), at(800)), "big lines on");
        assert!(!s.due((1, true, true), at(1000)));
        assert!(s.due((1, true, true), at(1900)), "a second on");
    }

    /// a refusal that names no room lands on the tab that has the kick line waiting, not on whichever
    /// tab happens to be in front.
    #[test]
    fn a_refused_kick_send_lands_on_its_own_tab_not_the_focused_one() {
        let (mut a, tx) = live();
        a.channels[KICK_TAB].system(crate::sendmark::stand_in(
            Platform::Kick,
            "ex_p5",
            "me",
            "to kick",
            1,
        ));
        a.focus = 0; // the person moved on to x_7
        tx.send(ChatEvent::SendResult {
            ok: false,
            error: Some("slow mode".into()),
            room: None,
        })
        .unwrap();
        drain_feed(&mut a);
        let mark = a.channels[KICK_TAB]
            .messages
            .back()
            .and_then(|m| m.extra.send.clone());
        assert_eq!(
            mark,
            Some(heatsync_core::SendMark::Refused("slow mode".into()))
        );
        assert!(a.channels[0]
            .messages
            .iter()
            .all(|m| m.extra.send.is_none()));
        // the refusal is the row on that tab: nothing is said a second time by the box
        assert_eq!(a.status, None);
    }

    /// a relayed send the server turned down with no stand-in left to carry it (it timed out first, or the
    /// answer came late): still a red ✗ row with the reason in the room it names, else the tab on screen, never
    /// only the status line.
    #[test]
    fn a_relayed_refusal_with_no_stand_in_left_is_a_red_row() {
        let (mut a, tx) = live();
        a.focus = KICK_TAB;
        tx.send(ChatEvent::SendResult {
            ok: false,
            error: Some("slow mode".into()),
            room: Some((Platform::Youtube, "vid1".into())),
        })
        .unwrap();
        drain_feed(&mut a);
        let row = a.channels[YT_TAB]
            .messages
            .back()
            .expect("a row in the named room");
        assert_eq!(
            row.extra.send,
            Some(heatsync_core::SendMark::Refused("slow mode".into()))
        );
        assert_eq!(a.status, None);
        // no room named: the tab on screen
        tx.send(ChatEvent::SendResult {
            ok: false,
            error: Some("too fast".into()),
            room: None,
        })
        .unwrap();
        drain_feed(&mut a);
        let row = a.channels[KICK_TAB]
            .messages
            .back()
            .expect("a row on the focused tab");
        assert_eq!(
            row.extra.send,
            Some(heatsync_core::SendMark::Refused("too fast".into()))
        );
    }

    /// a youtube member's line brings its badge art: the room keeps it (so the member badge draws as the
    /// channel's picture, not a letter), and the row itself keeps none
    #[test]
    fn a_youtube_members_line_teaches_its_room_the_member_art() {
        let (mut a, tx) = live();
        frame(
            &mut a,
            &tx,
            r#"{"type":"youtube:chat","videoId":"vid1","messages":[{"id":"y1","user":"@m","text":"hi",
              "badges":[{"name":"member","version":"1","url":"https://yt3.ggpht.com/m=s32-c-k"}]}]}"#,
        );
        assert_eq!(
            a.badges.member_art("vid1"),
            Some("https://yt3.ggpht.com/m=s32-c-k")
        );
        let row = a.channels[YT_TAB].messages.back().expect("the line");
        assert_eq!(row.extra.badge_art, None);
        assert_eq!(row.badges.len(), 1);
    }

    /// a youtube-only tab: every refused send is the same red ✗ row with its reason, whether its stand-in is
    /// still waiting or gone, and a not-linked answer never goes quiet the second time
    #[test]
    fn a_youtube_only_tab_shows_every_refused_send_as_a_red_row() {
        use heatsync_core::SendMark::Refused;
        let (mut a, _tx) = live();
        a.me.push("me".into());
        let note = |words: &str, link: bool| crate::hsauth::Note {
            platform: Platform::Youtube,
            channel: "vid1".into(),
            text: "link youtube first".into(),
            sent: false,
            is_send: true,
            used: Vec::new(),
            logged_out: false,
            undo: None,
            link,
            words: words.into(),
        };
        let stand = |a: &mut App, text: &str| {
            let row = crate::sendmark::stand_in(Platform::Youtube, "vid1", "me", text, 1);
            a.channels[YT_TAB].system(row);
        };
        // two sends in flight, both turned down as not linked: both rows red, the second is not quiet
        stand(&mut a, "one");
        stand(&mut a, "two");
        for _ in 0..2 {
            a.hs_tx.send(note("", true)).unwrap();
        }
        drain_hs(&mut a);
        let rows = &a.channels[YT_TAB].messages;
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .all(|m| m.extra.send == Some(Refused("link youtube first".into()))));
        // and a refusal with no stand-in left still draws the red row, with the words
        a.hs_tx.send(note("three", true)).unwrap();
        drain_hs(&mut a);
        let last = a.channels[YT_TAB].messages.back().expect("a row");
        assert_eq!(
            (last.text.as_str(), last.extra.send.clone()),
            ("three", Some(Refused("link youtube first".into())))
        );
        assert_eq!(a.channels[YT_TAB].messages.len(), 3);
    }

    /// a signed-out youtube send comes back as `chat:send_youtube_result` with its `reqId`: it settles the
    /// youtube line that went out under that id, in words that say what to do, and leaves the older kick
    /// line (still waiting) alone. nothing is sent again, and no other platform is told it is signed out.
    #[test]
    fn a_youtube_send_that_needs_a_login_says_so_on_its_own_row_only() {
        use crate::net::Asked;
        let (mut a, tx) = live();
        a.channels[KICK_TAB].system(crate::sendmark::stand_in(
            Platform::Kick,
            "ex_p5",
            "me",
            "to kick",
            1,
        ));
        a.channels[YT_TAB].system(crate::sendmark::stand_in(
            Platform::Youtube,
            "vid1",
            "me",
            "to youtube",
            2,
        ));
        // the socket's own book: kick went out as send 1, youtube as send 2
        let mut asked = Asked::default();
        asked.note(1, Platform::Kick, "ex_p5");
        asked.note(2, Platform::Youtube, "vid1");
        let ev = proto::parse(
            r#"{"type":"chat:send_youtube_result","ok":false,"error":"auth_required","reqId":2}"#,
        );
        let proto::Event::SendResult { ok, error, req } = ev else {
            panic!("a send result")
        };
        let room = req.and_then(|r| asked.take(&r));
        assert_eq!(room, Some((Platform::Youtube, "vid1".to_string())));
        tx.send(ChatEvent::SendResult { ok, error, room }).unwrap();
        drain_feed(&mut a);
        let mark = |tab: usize| {
            a.channels[tab]
                .messages
                .back()
                .and_then(|m| m.extra.send.clone())
        };
        let why = heatsync_core::i18n::tr("input.talk_no_login").to_string();
        assert_eq!(mark(YT_TAB), Some(heatsync_core::SendMark::Refused(why)));
        assert_eq!(mark(KICK_TAB), Some(heatsync_core::SendMark::Pending));
        assert!(asked.take("2").is_none(), "an answer settles its send once");
    }

    fn kick_live(id: &str, user: &str, text: &str) -> String {
        format!(
            r#"{{"type":"kick-chat-message","data":{{"channel":"ex_p5","id":"{id}","username":"{user}","content":"{text}"}}}}"#
        )
    }

    fn kick_from(id: &str, uid: u32, text: &str) -> String {
        format!(
            r#"{{"type":"kick-chat-message","data":{{"channel":"ex_p5","id":"{id}","username":"u{uid}","senderId":{uid},"content":"{text}"}}}}"#
        )
    }

    fn has(a: &App, row: usize, word: &str) -> bool {
        a.channels[KICK_TAB].messages[row]
            .refs()
            .get(word)
            .is_some()
    }

    #[test]
    fn a_senders_set_the_servers_cache_lacked_draws_on_their_first_line_and_on_lines_already_there()
    {
        let (mut a, tx) = live();
        // a line before the set is known: plain words, and a stranger's line with the same word
        frame(&mut a, &tx, &kick_from("k1", 77, "hi catJAM"));
        frame(&mut a, &tx, &kick_from("k2", 78, "hi catJAM"));
        assert!(!has(&a, 0, "catJAM") && !has(&a, 1, "catJAM"));
        // their set lands with the look batch: the line already on screen gets it, only for that sender
        let held = heatsync_core::senderset::parse(
            &serde_json::json!([{"custom_name": "catJAM", "url": "https://cdn.heatsync.org/c.webp"},
                {"custom_name": "Unused", "url": "https://cdn.heatsync.org/n.webp"}]),
            0,
        );
        a.paints.land_for_test(
            &["kick_77"],
            std::collections::HashMap::from([("kick_77".to_string(), held)]),
        );
        pump_loads(&mut a);
        assert!(has(&a, 0, "catJAM"), "the line already there");
        assert!(
            !has(&a, 1, "catJAM"),
            "someone else's line is never given their emote"
        );
        assert!(!has(&a, 0, "Unused"), "only the words the line has");
        // their next line has it the moment it lands
        frame(&mut a, &tx, &kick_from("k3", 77, "catJAM again"));
        assert!(has(&a, 2, "catJAM"));
        frame(&mut a, &tx, &kick_from("k4", 77, "no emote word"));
        assert!(!has(&a, 3, "catJAM"));
    }

    const KICK_BACKFILL: &str = r#"{"type":"kick-chat-backfill","channel":"ex_p5","replay":true,"messages":[
        {"channel":"ex_p5","id":"k1","username":"a","content":"one"},
        {"channel":"ex_p5","id":"k2","username":"b","content":"two"},
        {"channel":"ex_p5","id":"k3","username":"a","content":"one"}]}"#;

    #[test]
    fn a_timed_replay_lands_by_its_time_cold_even_after_live_lines() {
        let (mut a, tx) = live();
        frame(&mut a, &tx, &kick_live("l1", "z", "live"));
        let (heat, unread) = (
            a.channels[KICK_TAB].heat,
            a.channels[KICK_TAB].unread_count(),
        );
        let old = crate::clock::now_secs() * 1000 - 600_000;
        frame(
            &mut a,
            &tx,
            &format!(
                r#"{{"type":"kick-chat-backfill","channel":"ex_p5","replay":true,"messages":[
                {{"channel":"ex_p5","id":"r1","username":"a","content":"old one","timestamp":{old}}},
                {{"channel":"ex_p5","id":"r2","username":"b","content":"old two","timestamp":{}}}]}}"#,
                old + 1000
            ),
        );
        assert_eq!(texts(&a, KICK_TAB), ["old one", "old two", "live"]);
        assert_eq!(
            (
                a.channels[KICK_TAB].heat,
                a.channels[KICK_TAB].unread_count()
            ),
            (heat, unread),
            "cold: no heat, no unread"
        );
    }

    #[test]
    fn a_kick_rooms_day_of_notices_lands_by_its_time_once_beside_the_ones_seen_live() {
        let (mut a, tx) = live();
        let now = crate::clock::now_secs() * 1000;
        frame(&mut a, &tx, &kick_live("l1", "z", "live"));
        // one notice seen live, with the id and time the relay stamps it with (a second before the line above)
        frame(
            &mut a,
            &tx,
            &format!(
                r#"{{"type":"kick-sub-event","channel":"ex_p5","id":"kn-live","timestamp":{},"eventType":"new","username":"amy","message":"amy subscribed!"}}"#,
                now - 1000
            ),
        );
        let (heat, unread) = (
            a.channels[KICK_TAB].heat,
            a.channels[KICK_TAB].unread_count(),
        );
        let day = format!(
            r#"{{"type":"kick-notices-backfill","channel":"ex_p5","notices":[
            {{"type":"kick-sub-event","channel":"ex_p5","id":"kn-old","timestamp":{},"eventType":"renewal","months":3,"username":"bo","message":"bo resubscribed for 3 months!"}},
            {{"type":"kick-kicks-event","channel":"ex_p5","id":"kn-kicks","timestamp":{},"username":"cy","amount":100,"giftName":"Kicks","message":"take it"}},
            {{"type":"kick-sub-event","channel":"ex_p5","id":"kn-live","timestamp":{},"eventType":"new","username":"amy","message":"amy subscribed!"}},
            {{"type":"kick-ban","channel":"ex_p5","id":"kn-x","timestamp":{}}}]}}"#,
            now - 600_000,
            now - 300_000,
            now - 1000,
            now - 200_000
        );
        frame(&mut a, &tx, &day);
        let ids = |a: &App| -> Vec<String> {
            a.channels[KICK_TAB]
                .messages
                .iter()
                .map(|m| m.id.clone().unwrap_or_default())
                .collect()
        };
        assert_eq!(
            ids(&a),
            ["kn-old", "kn-kicks", "l1", "kn-live"],
            "the day's older notices by time; the one seen live stays where it landed (at the bottom, under l1, whatever it was stamped) and is not drawn again; a type it does not read is skipped"
        );
        let old = &a.channels[KICK_TAB].messages[0];
        assert_eq!(
            (
                old.user.as_str(),
                old.note.as_ref().map(|n| n.what.as_str())
            ),
            ("bo", Some("resubscribed for 3 months!"))
        );
        assert_eq!(
            (
                a.channels[KICK_TAB].heat,
                a.channels[KICK_TAB].unread_count()
            ),
            (heat, unread),
            "history: no heat, no unread, no ping"
        );
        // a socket that came back is told the day again on joining: nothing is drawn twice
        frame(&mut a, &tx, &day);
        assert_eq!(ids(&a).len(), 4);
    }

    #[test]
    fn one_send_posted_elsewhere_is_one_row_however_its_copies_and_the_servers_word_arrive() {
        let (mut a, tx) = live();
        a.channels[0].extra = vec![
            (Platform::Kick, "ex_p5".into()),
            (Platform::Youtube, "vid1".into()),
        ];
        let sid = "s-1";
        // the youtube copy carries the poller's tag, the kick copy nothing, the server names kick's
        frame(
            &mut a,
            &tx,
            r#"{"type":"youtube:chat","videoId":"vid1","messages":[{"id":"y9","user":"zed","text":"yo","timestamp":1700000002000,"_sendId":"s-1"}]}"#,
        );
        frame(&mut a, &tx, &kick_live("k9", "zed", "yo"));
        assert_eq!(
            a.channels[0].messages.len(),
            2,
            "two copies, not yet one send"
        );
        frame(
            &mut a,
            &tx,
            &format!(
                r#"{{"type":"chat:origin","origin":"heatsync","platform":"kick","channel":"ex_p5","messageId":"k9","sendId":"{sid}"}}"#
            ),
        );
        let rows = &a.channels[0].messages;
        assert_eq!(rows.len(), 1, "the server's word folds them");
        let legs = &rows[0].extra.sent.as_ref().expect("a heatsync send").legs;
        assert_eq!(legs.len(), 2);
        // the same lines again (a reconnect) are not new rows
        frame(&mut a, &tx, &kick_live("k9", "zed", "yo"));
        assert_eq!(a.channels[0].messages.len(), 1);
        // a stranger's line with the same words is a line of its own
        frame(&mut a, &tx, &kick_live("k10", "other", "yo"));
        assert_eq!(a.channels[0].messages.len(), 2);
    }

    #[test]
    fn a_youtube_pin_lands_in_the_youtube_tab_hides_for_you_and_clears_on_pin_clear() {
        let (mut a, tx) = live();
        // the key the server names back is the one the subscribe sent: the tab's name
        let sub = &proto::join(Platform::Youtube, "vid1")[0];
        assert!(sub.contains(r#""channelId":"vid1""#));
        let set = r##"{"type":"pin:set","platform":"youtube","channel":"vid1","source":"youtube",
            "pin":{"id":"p1","display_name":"host","content":"be kind in chat"}}"##;
        frame(&mut a, &tx, set);
        let p = a.channels[YT_TAB].visible_pin().expect("pinned");
        assert_eq!(p.text, "be kind in chat");
        assert!(a.channels[0].visible_pin().is_none(), "only that room");
        // a merged tab holding the youtube leg shows it too
        a.channels[0].extra = vec![(Platform::Youtube, "VID1".into())];
        frame(&mut a, &tx, set);
        assert!(a.channels[0].visible_pin().is_some());
        // P hides it for you; there is no unpin
        assert!(a.channels[YT_TAB].dismiss_pin());
        assert!(a.channels[YT_TAB].visible_pin().is_none());
        // the server clears it
        frame(
            &mut a,
            &tx,
            r#"{"type":"pin:clear","platform":"youtube","channel":"vid1","source":"youtube"}"#,
        );
        assert!(a.channels[0].visible_pin().is_none());
    }

    #[test]
    fn a_sent_line_is_pending_until_its_echo_replaces_it_and_a_refusal_says_why() {
        use heatsync_core::SendMark;
        let (mut a, tx) = live();
        a.me.push("me".into());
        let put = |a: &mut App, text: &str| {
            let row = crate::sendmark::stand_in(Platform::Kick, "ex_p5", "me", text, 1);
            a.channels[KICK_TAB].system(row);
        };
        put(&mut a, "hello");
        assert_eq!(
            a.channels[KICK_TAB].messages[0].extra.send,
            Some(SendMark::Pending)
        );
        // someone else's line never settles it
        frame(&mut a, &tx, &kick_live("k1", "other", "hello"));
        assert_eq!(a.channels[KICK_TAB].messages.len(), 2);
        assert_eq!(
            a.channels[KICK_TAB].messages[0].extra.send,
            Some(SendMark::Pending)
        );
        // your own echo takes the stand-in's place: one row, no mark
        frame(&mut a, &tx, &kick_live("k2", "me", "hello"));
        let rows = &a.channels[KICK_TAB].messages;
        assert_eq!(rows.len(), 2, "replaced in place, not added");
        assert_eq!(
            (rows[0].id.as_deref(), rows[0].extra.send.clone()),
            (Some("k2"), None)
        );
        // a refused send says why on its own row, and no second note row is added
        put(&mut a, "again");
        a.hs_tx
            .send(crate::hsauth::Note {
                platform: Platform::Kick,
                channel: "ex_p5".into(),
                text: "you are timed out".into(),
                sent: false,
                is_send: true,
                used: Vec::new(),
                logged_out: false,
                undo: None,
                link: false,
                words: String::new(),
            })
            .unwrap();
        drain_hs(&mut a);
        let rows = &a.channels[KICK_TAB].messages;
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[2].extra.send,
            Some(SendMark::Refused("you are timed out".into()))
        );
    }

    /// does the word `dellorChat` draw as a picture on this tab's first row?
    fn draws_sub_emote(a: &App, row: usize) -> bool {
        let m = &a.channels[0].messages[row];
        heatsync_core::emote::segments_with(&m.text, a.emotes[0].for_row(m), m.refs())
            .iter()
            .any(|s| matches!(s, heatsync_core::emote::Segment::Stack(_)))
    }

    fn with_sub_emote() -> (App, Sender<ChatEvent>) {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        let sub = heatsync_core::subemotes::from_helix(
            &serde_json::json!({"data": [{"id": "emotesv2_abc123", "name": "dellorChat"}]}),
        )
        .0;
        a.emotes[0].set_native(std::sync::Arc::from(sub), |_, _| None);
        (a, tx)
    }

    const SUB_ECHO: &str = r#"{"type":"irc:message","channel":"x_7","message":{"type":"privmsg","id":"e1","username":"me","content":"dellorChat hi","emotes":"emotesv2_abc123:0-9"}}"#;

    // twitch's own positions on the echo draw it, whatever the room's public list holds
    #[test]
    fn a_sub_emote_you_own_draws_on_the_echo_that_replaces_the_stand_in() {
        let (mut a, tx) = with_sub_emote();
        let row = crate::sendmark::stand_in(Platform::Twitch, "x_7", "me", "dellorChat hi", 1);
        a.channels[0].system(row);
        frame(&mut a, &tx, SUB_ECHO);
        assert_eq!(a.channels[0].messages.len(), 1, "settled in place");
        assert_eq!(a.channels[0].messages[0].id.as_deref(), Some("e1"));
        assert!(draws_sub_emote(&a, 0));
    }

    fn clearchat(who: &str, secs: Option<u32>) -> String {
        let dur = secs.map_or(String::new(), |s| format!(r#","banDuration":{s}"#));
        format!(
            r#"{{"type":"irc:message","channel":"x_7","message":{{"type":"clearchat","targetUsername":"{who}"{dur}}}}}"#
        )
    }

    #[test]
    fn a_timeout_or_ban_aimed_at_one_of_your_names_locks_that_room_and_only_yours() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_twitch = vec!["me".into()];
        let now = crate::clock::now_ms();
        frame(&mut a, &tx, &clearchat("other", Some(60)));
        assert!(a.locks.get(Platform::Twitch, "x_7", now).is_none());
        frame(&mut a, &tx, &clearchat("ME", Some(600)));
        let l = a
            .locks
            .get(Platform::Twitch, "x_7", now)
            .expect("timed out");
        assert!(l.blocks(), "a timeout holds sends");
        let left = l.until.unwrap() - now;
        assert!((599_000..=700_000).contains(&left), "{left}");
        // the same name timed out on kick is not a twitch lock
        assert!(a.locks.get(Platform::Kick, "x_7", now).is_none());
        // a ban replaces it and has no end
        frame(&mut a, &tx, &clearchat("me", None));
        let l = a.locks.get(Platform::Twitch, "x_7", now).unwrap();
        assert!(!l.blocks() && l.until.is_none());
    }

    #[test]
    fn a_login_made_here_with_no_heatsync_account_still_locks_the_box_the_moment_you_are_timed_out_or_banned(
    ) {
        // the names a start with only `login twitch` and `login kick` holds: no heatsync login to ask
        let (mut a, tx) = live();
        assert!(a.hs.is_none(), "no heatsync login");
        a.me = vec!["tw_me".into(), "kk_me".into()];
        a.me_twitch = vec!["tw_me".into()];
        a.me_kick = vec!["kk_me".into()];
        let now = crate::clock::now_ms();
        let kick = |who: &str, extra: &str| {
            format!(
                r#"{{"type":"kick-moderation","channel":"x_7","action":"timeout","username":"{who}"{extra}}}"#
            )
        };
        // each name on the other platform is a stranger
        frame(&mut a, &tx, &clearchat("kk_me", Some(60)));
        frame(&mut a, &tx, &kick("tw_me", r#","durationSec":60"#));
        assert!(a.locks.get(Platform::Twitch, "x_7", now).is_none());
        assert!(a.locks.get(Platform::Kick, "x_7", now).is_none());
        // your own on its own platform: locked at once, with no send to learn it from
        frame(&mut a, &tx, &clearchat("tw_me", Some(600)));
        assert!(a.locks.get(Platform::Twitch, "x_7", now).unwrap().blocks());
        frame(&mut a, &tx, &kick("KK_me", r#","durationSec":600"#));
        assert!(a.locks.get(Platform::Kick, "x_7", now).unwrap().blocks());
    }

    #[test]
    fn a_timeout_of_you_the_relay_replays_runs_from_when_it_was_given_not_from_now() {
        let (mut a, tx) = live();
        a.me = vec!["kk_me".into()];
        a.me_kick = vec!["kk_me".into()];
        let now = crate::clock::now_ms();
        let own = |len: u64, ago_ms: Option<i64>| {
            let at = ago_ms.map_or(String::new(), |g| format!(r#","timestamp":{}"#, now - g));
            format!(
                r#"{{"type":"kick-moderation","channel":"x_7","action":"timeout","username":"kk_me","durationSec":{len}{at}}}"#
            )
        };
        // given nine minutes ago for ten: a minute left, not ten
        frame(&mut a, &tx, &own(600, Some(9 * 60_000)));
        let l = a
            .locks
            .get(Platform::Kick, "x_7", now)
            .expect("still locked");
        let left = l.until.unwrap() - now;
        assert!((55_000..=65_000).contains(&left), "{left}ms left");
        // given eleven minutes ago for ten: over before the frame came, so no lock
        a.locks = Default::default();
        frame(&mut a, &tx, &own(600, Some(11 * 60_000)));
        assert!(a.locks.get(Platform::Kick, "x_7", now).is_none());
        // a frame with no time is news: the whole length from now
        frame(&mut a, &tx, &own(600, None));
        let left = a
            .locks
            .get(Platform::Kick, "x_7", now)
            .unwrap()
            .until
            .unwrap()
            - now;
        assert!((595_000..=605_000).contains(&left), "{left}ms left");
        // a frame dated ahead of the clock is taken as now, never a longer lock than it carried
        a.locks = Default::default();
        frame(&mut a, &tx, &own(600, Some(-30 * 60_000)));
        let left = a
            .locks
            .get(Platform::Kick, "x_7", now)
            .unwrap()
            .until
            .unwrap()
            - now;
        assert!(left <= 605_000, "{left}ms left");
    }

    #[test]
    fn a_ban_of_you_is_said_for_an_hour_from_when_it_was_given_then_the_box_is_quiet() {
        // nobody tells the banned that it was lifted: the site lets a ban go an hour on, the box does too
        let (mut a, tx) = live();
        a.me = vec!["kk_me".into()];
        a.me_kick = vec!["kk_me".into()];
        let now = crate::clock::now_ms();
        let hour = heatsync_core::lock::BAN_SAID_MS;
        let ban = |ago_ms: Option<i64>| {
            let at = ago_ms.map_or(String::new(), |g| format!(r#","timestamp":{}"#, now - g));
            format!(
                r#"{{"type":"kick-moderation","channel":"x_7","action":"ban","username":"kk_me"{at}}}"#
            )
        };
        // given just now: said, and gone an hour on
        frame(&mut a, &tx, &ban(None));
        assert!(a
            .locks
            .get(Platform::Kick, "x_7", now + hour - 5_000)
            .is_some());
        assert!(a
            .locks
            .get(Platform::Kick, "x_7", now + hour + 5_000)
            .is_none());
        // replayed from half an hour ago: half an hour left
        a.locks = Default::default();
        frame(&mut a, &tx, &ban(Some(hour / 2)));
        assert!(a.locks.get(Platform::Kick, "x_7", now).is_some());
        assert!(a
            .locks
            .get(Platform::Kick, "x_7", now + hour / 2 + 5_000)
            .is_none());
        // replayed from three hours ago: it is over, nothing is said
        a.locks = Default::default();
        frame(&mut a, &tx, &ban(Some(3 * hour)));
        assert!(a.locks.get(Platform::Kick, "x_7", now).is_none());
    }

    #[test]
    fn a_kick_timeout_the_relay_replays_from_before_two_minutes_ago_is_no_new_row() {
        let (mut a, tx) = live();
        let now = crate::clock::now_ms();
        let ban = |who: &str, at: i64| {
            format!(
                r#"{{"type":"kick-moderation","channel":"ex_p5","action":"timeout","username":"{who}","durationSec":600,"timestamp":{at}}}"#
            )
        };
        let rows = |a: &App| a.channels[KICK_TAB].messages.len();
        let before = rows(&a);
        // news: a row
        frame(&mut a, &tx, &ban("fresh", now));
        assert_eq!(rows(&a), before + 1);
        // a replay from three minutes back: no row (the lines it names would still be struck through)
        frame(&mut a, &tx, &ban("old", now - 3 * 60_000));
        assert_eq!(rows(&a), before + 1);
        // a frame with no time is news (in a tab of its own: a burst folds into the row above it)
        let (mut a, tx) = live();
        let before = rows(&a);
        frame(
            &mut a,
            &tx,
            r#"{"type":"kick-moderation","channel":"ex_p5","action":"timeout","username":"untimed","durationSec":600}"#,
        );
        assert_eq!(rows(&a), before + 1);
    }

    #[test]
    fn a_twitch_user_who_shares_your_kick_name_timed_out_does_not_lock_your_twitch_box() {
        let (mut a, tx) = live();
        // my twitch login is "me_tw"; my kick login is "bob" (both are in `me`, for mentions)
        a.me = vec!["me_tw".into(), "bob".into()];
        a.me_twitch = vec!["me_tw".into()];
        a.me_kick = vec!["bob".into()];
        let now = crate::clock::now_ms();
        frame(&mut a, &tx, &clearchat("bob", Some(600)));
        assert!(
            a.locks.get(Platform::Twitch, "x_7", now).is_none(),
            "a stranger on twitch named bob"
        );
        frame(&mut a, &tx, &clearchat("me_tw", Some(600)));
        assert!(a.locks.get(Platform::Twitch, "x_7", now).is_some());
    }

    /// a line is yours only on the platform its name is yours on: the twitch name marks twitch lines, the kick name
    /// kick lines, the youtube handle youtube lines. a stranger on another platform who shares the name is not you:
    /// not marked as yours, and their line does not end your lock.
    #[test]
    fn a_name_of_yours_marks_only_lines_of_its_own_platform_as_yours() {
        let (mut a, tx) = live();
        a.me = vec!["bob".into(), "kimme".into(), "yt_me".into()];
        a.me_twitch = vec!["bob".into()];
        a.me_kick = vec!["kimme".into()];
        a.me_yt = vec!["yt_me".into()];
        let now = crate::clock::now_ms();
        let lock = heatsync_core::lock::Lock::timeout(600, now);
        a.locks.put(Platform::Kick, "ex_p5", lock, now);
        // someone on kick named like your twitch name: not you, and the lock stays
        frame(&mut a, &tx, &kick_live("s1", "bob", "i am not you"));
        assert!(!a.channels[KICK_TAB].messages.back().unwrap().extra.mine);
        assert!(a.locks.get(Platform::Kick, "ex_p5", now).is_some());
        // your kick name on a youtube line is a stranger too
        let yt = |id: &str, user: &str| {
            format!(
                r#"{{"type":"youtube:chat","videoId":"vid1","messages":[{{"id":"{id}","user":"{user}","text":"hello"}}]}}"#
            )
        };
        frame(&mut a, &tx, &yt("y1", "kimme"));
        assert!(!a.channels[YT_TAB].messages.back().unwrap().extra.mine);
        frame(&mut a, &tx, &yt("y2", "yt_me"));
        assert!(a.channels[YT_TAB].messages.back().unwrap().extra.mine);
        // your kick name on kick is you, and ends the lock
        frame(&mut a, &tx, &kick_live("s2", "kimme", "i can talk"));
        assert!(a.channels[KICK_TAB].messages.back().unwrap().extra.mine);
        assert!(a.locks.get(Platform::Kick, "ex_p5", now).is_none());
    }

    #[test]
    fn a_line_of_yours_landing_ends_the_lock_and_a_replay_of_one_does_not() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_kick = vec!["me".into()];
        let now = crate::clock::now_ms();
        let lock = heatsync_core::lock::Lock::timeout(600, now);
        a.locks.put(Platform::Kick, "ex_p5", lock, now);
        let replay = r#"{"type":"kick-chat-backfill","channel":"ex_p5","replay":true,"messages":[
            {"channel":"ex_p5","id":"r1","username":"me","content":"old line"}]}"#;
        frame(&mut a, &tx, replay);
        assert!(
            a.locks.get(Platform::Kick, "ex_p5", now).is_some(),
            "history is not a line landing"
        );
        frame(&mut a, &tx, &kick_live("n1", "someone", "hi"));
        assert!(
            a.locks.get(Platform::Kick, "ex_p5", now).is_some(),
            "nor is someone else's"
        );
        frame(&mut a, &tx, &kick_live("n2", "me", "i can talk"));
        assert!(a.locks.get(Platform::Kick, "ex_p5", now).is_none());
    }

    fn rung(a: &mut App) -> Vec<u8> {
        a.alerts.take()
    }

    #[test]
    fn a_live_ping_rings_once_and_a_flood_of_them_rings_once_a_second() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_kick = vec!["me".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        frame(&mut a, &tx, &kick_live("p1", "amy", "hey me"));
        assert_eq!(rung(&mut a), [7]);
        for n in 0..50 {
            frame(&mut a, &tx, &kick_live(&format!("f{n}"), "amy", "hey me"));
        }
        assert!(rung(&mut a).is_empty(), "inside the second: no second bell");
    }

    #[test]
    fn a_live_youtube_ping_rings_once_and_the_same_line_again_does_not() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_yt = vec!["me".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        let live = r#"{"type":"youtube:chat","videoId":"vid1","messages":[
            {"id":"y9","user":"amy","text":"hey @me"}]}"#;
        frame(&mut a, &tx, live);
        assert_eq!(rung(&mut a), [7]);
        frame(&mut a, &tx, live);
        assert!(rung(&mut a).is_empty(), "one id, one ring");
    }

    #[test]
    fn a_youtube_handle_pings_with_or_without_the_at_and_your_own_line_never_does() {
        let (mut a, tx) = live();
        a.me = crate::hsauth::my_names(&serde_json::json!({"youtube":{"login":"@SomeHandle"}}))
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        let say = |id: &str, user: &str, text: &str| {
            format!(
                r#"{{"type":"youtube:chat","videoId":"vid1","messages":[{{"id":"{id}","user":"{user}","text":"{text}"}}]}}"#
            )
        };
        // the verdict the row, the bar and the bell all go by: the line is not mine and it names me
        let pings = |a: &mut App, id: &str, user: &str, text: &str| {
            frame(a, &tx, &say(id, user, text));
            let m = a.channels[YT_TAB].messages.back().expect("the line landed");
            assert_eq!(m.text, text);
            !m.extra.mine && crate::layout::pings_me(m, a.names())
        };
        assert!(pings(&mut a, "a", "amy", "hi @somehandle"));
        assert!(pings(&mut a, "b", "amy", "hi SOMEHANDLE"));
        assert!(!pings(&mut a, "c", "amy", "hi somehandlex"));
        // your own line, under the handle with or without its @, quotes your name and pings nothing
        assert!(!pings(&mut a, "d", "@SomeHandle", "me @somehandle"));
        assert!(!pings(&mut a, "e", "somehandle", "me @somehandle"));
    }

    #[test]
    fn a_youtube_subscribe_or_reconnect_batch_full_of_pings_rings_zero() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_yt = vec!["me".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        let batch = r#"{"type":"youtube:chat","videoId":"vid1","replay":true,"messages":[
            {"id":"r1","user":"amy","text":"hey @me"},{"id":"r2","user":"bob","text":"me me"}]}"#;
        frame(&mut a, &tx, batch);
        frame(&mut a, &tx, batch); // the reconnect's copy
        assert_eq!(texts(&a, YT_TAB).len(), 2, "it still draws");
        assert!(rung(&mut a).is_empty());
    }

    #[test]
    fn lines_that_do_not_ping_do_not_ring_and_neither_do_your_own() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_twitch = vec!["me".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        frame(&mut a, &tx, &kick_live("n1", "amy", "hello chat"));
        frame(&mut a, &tx, &kick_live("n2", "me", "talking to me"));
        assert!(rung(&mut a).is_empty());
    }

    #[test]
    fn a_replayed_backlog_full_of_pings_never_rings() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_kick = vec!["me".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        let backlog = r#"{"type":"kick-chat-backfill","channel":"ex_p5","replay":true,"messages":[
            {"channel":"ex_p5","id":"b1","username":"amy","content":"hey me"},
            {"channel":"ex_p5","id":"b2","username":"bob","content":"me me me"},
            {"channel":"ex_p5","id":"b3","username":"cat","content":"@me"}]}"#;
        frame(&mut a, &tx, backlog);
        assert_eq!(texts(&a, KICK_TAB).len(), 3, "the backlog still draws");
        assert!(rung(&mut a).is_empty(), "history is not news");
        frame(&mut a, &tx, &kick_live("live1", "amy", "hey me"));
        assert_eq!(rung(&mut a), [7], "the next live one does");
    }

    #[test]
    fn a_kick_line_the_relay_resent_after_a_drop_is_history_and_never_rings() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_kick = vec!["me".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        let now = crate::clock::now_ms().unsigned_abs();
        let kick = |seq: u64, id: &str, said: u64, text: &str| {
            format!(
                r#"{{"type":"kick-chat-message","_seq":{seq},"data":{{"channel":"ex_p5","id":"{id}","username":"amy","content":"{text}","timestamp":{said}}}}}"#
            )
        };
        // the socket heard the room up to count 5, dropped, and asked for what came after
        let mut seen = heatsync_core::resume::Seen::default();
        let heard = proto::parse(&kick(5, "k5", now - 60_000, "before"));
        if let proto::Event::Chat(l) = &heard {
            seen.line(l);
        }
        seen.asked(&[(Platform::Kick, "ex_p5".to_string())], now);
        let hear = |a: &mut App, raw: &str| {
            let ev = crate::net::answers(&seen, proto::parse(raw), now + 200);
            assert!(forward(ev, &tx));
            drain_feed(a);
        };
        // said while it was down, resent as the very frame it was: drawn, not news
        hear(&mut a, &kick(6, "k6", now - 20_000, "hey me"));
        hear(&mut a, &kick(7, "k7", now - 10_000, "me me me"));
        assert_eq!(
            texts(&a, KICK_TAB),
            ["hey me", "me me me"],
            "drawn by its time"
        );
        assert!(rung(&mut a).is_empty(), "history is not news");
        assert_eq!(a.channels[KICK_TAB].unread_count(), 0);
        // said after the asking: live, and it rings
        hear(&mut a, &kick(8, "k8", now + 100, "hey me again"));
        assert_eq!(rung(&mut a), [7]);
    }

    #[test]
    fn a_ping_while_away_flashes_the_title_and_asks_for_a_notification() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_kick = vec!["me".into()];
        a.alerts = crate::alert::Alerts::from_config(crate::alert::Bell::Off, true, true).plain();
        a.alerts.focus(false);
        frame(&mut a, &tx, &kick_live("w1", "amy", "hey me"));
        let out = String::from_utf8(rung(&mut a)).unwrap();
        assert!(out.contains("(1) heatsync"), "{out:?}");
        assert!(out.contains("amy pinged you in #ex_p5"), "{out:?}");
        assert!(out.contains("hey me"), "{out:?}");
    }

    #[test]
    fn a_resubscribes_replayed_kick_backlog_is_not_drawn_twice() {
        let (mut a, tx) = live();
        frame(&mut a, &tx, &kick_live("k1", "a", "one"));
        // the server resends the whole backlog on every join (reconnect, a second tab)
        frame(&mut a, &tx, KICK_BACKFILL);
        assert_eq!(
            texts(&a, KICK_TAB),
            ["one", "two", "one"],
            "k3 is a new line with old words"
        );
        let before = (a.channels[KICK_TAB].seq, a.channels[KICK_TAB].heat);
        for _ in 0..3 {
            frame(&mut a, &tx, KICK_BACKFILL);
        }
        assert_eq!(texts(&a, KICK_TAB).len(), 3);
        assert_eq!(
            (a.channels[KICK_TAB].seq, a.channels[KICK_TAB].heat),
            before,
            "a replay is not news: no heat, no new line"
        );
        // and a live copy of something the replay already drew
        frame(&mut a, &tx, &kick_live("k2", "b", "two"));
        assert_eq!(texts(&a, KICK_TAB).len(), 3);
    }

    #[test]
    fn a_youtube_backlog_replayed_on_every_subscribe_is_drawn_once() {
        let (mut a, tx) = live();
        let batch = r#"{"type":"youtube:chat","videoId":"vid1","replay":true,"messages":[
            {"id":"y1","user":"u","text":"hi"},{"id":"y2","user":"v","text":"yo"}]}"#;
        frame(&mut a, &tx, batch);
        frame(&mut a, &tx, batch); // resubscribe after a reconnect
        let live = r#"{"type":"youtube:chat","videoId":"vid1","messages":[
            {"id":"y2","user":"v","text":"yo"},{"id":"y3","user":"v","text":"yo"}]}"#;
        frame(&mut a, &tx, live);
        assert_eq!(
            texts(&a, YT_TAB),
            ["hi", "yo", "yo"],
            "y3 is a new line with old words"
        );
    }

    #[test]
    fn two_people_saying_the_same_words_are_two_lines() {
        let (mut a, tx) = live();
        frame(&mut a, &tx, &kick_live("m1", "amy", "LUL"));
        frame(&mut a, &tx, &kick_live("m2", "bob", "LUL"));
        frame(&mut a, &tx, &kick_live("m3", "amy", "LUL"));
        assert_eq!(texts(&a, KICK_TAB), ["LUL", "LUL", "LUL"]);
    }

    #[test]
    fn a_replayed_ping_does_not_light_a_tab_that_was_already_read() {
        let (mut a, tx) = live();
        a.me = vec!["me".into()];
        a.me_twitch = vec!["me".into()];
        let ping = r#"{"type":"irc:message","channel":"x_7","message":{"type":"privmsg","id":"p1","username":"amy","content":"hey me"}}"#;
        frame(&mut a, &tx, ping);
        assert_eq!(a.channels[0].unread(), Unread::Ping);
        a.channels[0].mark_seen();
        frame(&mut a, &tx, ping);
        assert_eq!(a.channels[0].unread(), Unread::None);
        assert_eq!(texts(&a, 0).len(), 1);
    }

    #[test]
    fn the_relays_second_usernotice_is_dropped_by_id_but_a_repeat_of_the_words_is_not() {
        let (mut a, tx) = live();
        let gift = |id: &str| {
            format!(
                r##"{{"type":"irc:message","channel":"x_7","message":{{"type":"usernotice","id":"{id}",
                "subType":"submysterygift","username":"g","displayName":"G","systemMessage":"G is gifting 5 Tier 1 Subs."}}}}"##
            )
        };
        frame(&mut a, &tx, &gift("n1"));
        frame(&mut a, &tx, &gift("n1")); // irc + eventsub both broadcast it
        assert_eq!(a.channels[0].messages.len(), 1);
        frame(&mut a, &tx, &gift("n2")); // a second, real gift, same words
        assert_eq!(a.channels[0].messages.len(), 2);
    }

    #[test]
    fn a_channel_open_in_two_tabs_draws_each_line_in_one_of_them_not_both() {
        let (mut a, tx) = live();
        let mut second = heatsync_core::Channel::new("vid1", Platform::Youtube, 50);
        second.extra = vec![(Platform::Kick, "ex_p5".into())];
        a.channels.push(second);
        a.emotes.push(EmoteSet::new().into());
        frame(&mut a, &tx, &kick_live("t1", "a", "once"));
        frame(&mut a, &tx, KICK_BACKFILL);
        let drawn: usize = a
            .channels
            .iter()
            .map(|c| {
                c.messages
                    .iter()
                    .filter(|m| m.id.as_deref() == Some("t1"))
                    .count()
            })
            .sum();
        assert_eq!(
            drawn, 1,
            "routing hands a line to the first tab that has the source"
        );
    }

    fn archived(id: &str, text: &str) -> Message {
        Message {
            platform: Platform::Kick,
            user: "u".into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            id: Some(id.into()),
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    /// the plus mark's art is asked for by the line's sender id, and a history line has none of its own: it takes the
    /// id its sender was heard with in the tab, as the draw does (before, only a live line's art was ever asked for,
    /// so a member's mark on a history line stayed the letter on a picture tier)
    #[test]
    fn a_history_line_asks_for_its_senders_plus_art_as_a_live_line_does() {
        let mut ch = heatsync_core::Channel::new("x_7", Platform::Twitch, 50);
        let mut live = archived("l1", "live");
        live.platform = Platform::Twitch;
        live.user = "bob".into();
        live.uid = Some("42".into());
        ch.names.note(&live);
        let mut hist = archived("h1", "old");
        hist.platform = Platform::Twitch;
        hist.user = "bob".into();
        assert_eq!(hist.uid, None, "the archive carries no sender id");
        let mut paints = crate::paints::Paints::new();
        paints.insert_for_test(
            "42",
            crate::paints::UserLook {
                plus: Some(i64::try_from(crate::clock::now_secs()).unwrap() - 400 * 86_400),
                ..Default::default()
            },
        );
        assert_eq!(sender_uid(&ch, &live), Some("42"));
        assert_eq!(sender_uid(&ch, &hist), Some("42"));
        let want = plus_months_of(&paints, sender_uid(&ch, &live), &live);
        assert_eq!(want, Some(13));
        assert_eq!(plus_months_of(&paints, sender_uid(&ch, &hist), &hist), want);
        // someone never heard in the tab has no id to ask by
        hist.user = "stranger".into();
        assert_eq!(sender_uid(&ch, &hist), None);
    }

    /// the archive's rows carry no sender id, so a history line has no paint, plus mark or badges until its sender is
    /// resolved: the lines draw first, then the ids come (before: none ever did, unless that name spoke live)
    #[test]
    fn a_history_line_gets_its_senders_id_after_it_drew_and_then_the_plus_mark() {
        let (mut a, _tx) = live();
        let tab = 0;
        let mut h1 = archived("h1", "old");
        h1.platform = Platform::Twitch;
        h1.user = "Bob".into();
        h1.extra.ts = 100;
        let mut h2 = archived("h2", "older");
        h2.platform = Platform::Twitch;
        h2.user = "ボブ".into();
        h2.extra.ts = 90;
        let room = a.channels[tab].name.clone();
        let say = |a: &mut App, msgs: Vec<Message>, ids: Vec<(String, String)>| {
            a.hist_tx
                .send(Hist {
                    platform: Platform::Twitch,
                    name: room.clone(),
                    msgs,
                    live: None,
                    failed: false,
                    origins: Vec::new(),
                    ids,
                })
                .unwrap();
            drain_history(a);
        };
        say(&mut a, vec![h2, h1], Vec::new());
        let shown = |a: &App| -> Vec<Option<String>> {
            a.channels[tab]
                .messages
                .iter()
                .filter(|m| m.id.as_deref().is_some_and(|i| i.starts_with('h')))
                .map(|m| m.uid.clone())
                .collect()
        };
        assert_eq!(shown(&a), vec![None, None], "drawn first, no id yet");
        assert_eq!(
            plus_months_of(
                &a.paints,
                sender_uid(&a.channels[tab], &a.channels[tab].messages[0]),
                &a.channels[tab].messages[0]
            ),
            None
        );
        a.paints.insert_for_test(
            "42",
            crate::paints::UserLook {
                plus: Some(i64::try_from(crate::clock::now_secs()).unwrap() - 400 * 86_400),
                ..Default::default()
            },
        );
        say(&mut a, Vec::new(), vec![("bob".into(), "42".into())]);
        let ch = &a.channels[tab];
        let bob = ch
            .messages
            .iter()
            .find(|m| m.id.as_deref() == Some("h1"))
            .unwrap();
        assert_eq!(bob.uid.as_deref(), Some("42"));
        assert_eq!(
            plus_months_of(&a.paints, sender_uid(ch, bob), bob),
            Some(13),
            "the mark is a year and a month on"
        );
        let other = ch
            .messages
            .iter()
            .find(|m| m.id.as_deref() == Some("h2"))
            .unwrap();
        assert_eq!(other.uid, None, "a name not in the answer stays as it was");
    }

    #[test]
    fn a_history_that_could_not_be_asked_says_so_and_adds_nothing() {
        let (mut a, _tx) = live();
        let before = texts(&a, KICK_TAB).len();
        a.hist_tx
            .send(Hist {
                platform: Platform::Kick,
                name: "ex_p5".into(),
                msgs: Vec::new(),
                live: None,
                failed: true,
                origins: Vec::new(),
                ids: Vec::new(),
            })
            .unwrap();
        drain_history(&mut a);
        assert_eq!(texts(&a, KICK_TAB).len(), before);
        let said = a.status.as_deref().unwrap_or_default();
        assert!(said.contains("ex_p5"), "{said:?}");
    }

    #[test]
    fn a_reconnect_asks_each_open_room_once() {
        let (mut a, _tx) = live();
        a.channels[0].extra = vec![(Platform::Kick, "EX_P5".into())];
        let rooms = open_rooms(&a.channels);
        let kick = rooms
            .iter()
            .filter(|r| **r == (Platform::Kick, "ex_p5".to_string()))
            .count();
        assert_eq!(
            kick, 1,
            "ex_p5 is open in two tabs and asked once: {rooms:?}"
        );
        assert!(rooms.contains(&(Platform::Twitch, "x_7".into())));
        assert!(rooms.contains(&(Platform::Youtube, "vid1".into())));
    }

    #[test]
    fn a_tab_opened_later_folds_its_history_by_what_the_server_filed() {
        let (mut a, _tx) = live();
        a.channels[0].extra = vec![(Platform::Kick, "ex_p5".into())];
        a.me.push("zed".into());
        let line = |p: Platform, name: &str, id: &str, ts: u64| {
            let mut m = archived(id, "yo");
            (m.platform, m.user, m.extra.ts) = (p, "zed".into(), ts);
            a.hist_tx
                .send(Hist {
                    platform: p,
                    name: name.into(),
                    msgs: vec![m],
                    live: None,
                    failed: false,
                    origins: vec![
                        ("t1".into(), "s-1".into(), 0, 0),
                        ("k1".into(), "s-1".into(), 0, 0),
                    ],
                    ids: Vec::new(),
                })
                .unwrap();
        };
        line(Platform::Twitch, "x_7", "t1", 1_700_000_000);
        line(Platform::Kick, "ex_p5", "k1", 1_700_000_001);
        drain_history(&mut a);
        let rows = &a.channels[0].messages;
        assert_eq!(rows.len(), 1, "two feeds' history of one send is one row");
        assert_eq!(rows[0].extra.sent.as_ref().map(|s| s.legs.len()), Some(2));
    }

    #[test]
    fn history_and_live_in_either_order_draw_a_message_once() {
        let (mut a, tx) = live();
        // live first, then the history answer that overlaps it
        frame(&mut a, &tx, &kick_live("h2", "u", "two"));
        a.hist_tx
            .send(Hist {
                platform: Platform::Kick,
                name: "ex_p5".into(),
                msgs: vec![archived("h1", "one"), archived("h2", "two")],
                live: None,
                failed: false,
                origins: Vec::new(),
                ids: Vec::new(),
            })
            .unwrap();
        drain_history(&mut a);
        assert_eq!(texts(&a, KICK_TAB), ["one", "two"]);
        // history first, then a late live copy of one of its lines
        frame(&mut a, &tx, &kick_live("h1", "u", "one"));
        assert_eq!(texts(&a, KICK_TAB), ["one", "two"]);
    }

    /// the merged tab's word, whichever of its two rooms' sets landed first.
    fn kekw_after(order: [(Platform, &str); 2]) -> String {
        let mut a = crate::special::tests::app();
        a.channels[0].extra = vec![(Platform::Kick, "ex_p5".into())];
        let set = |prov: &str| {
            EmoteSet::from_list([Emote {
                name: "KEKW".into(),
                url: format!("https://cdn/{prov}/KEKW.webp"),
                provider: prov.into(),
                id: "1".into(),
                animated: false,
                zero_width: false,
                global: false,
                kind: Default::default(),
                season: None,
                pop: 0,
                real: None,
            }])
        };
        for (p, n) in order {
            let s = set(if p == Platform::Twitch { "7tv" } else { "bttv" });
            a.emote_tx.send((p, n.into(), s)).unwrap();
        }
        drain_emotes(&mut a);
        a.emotes[0].get("KEKW").unwrap().url.clone()
    }

    #[test]
    fn a_merged_tab_reads_its_rooms_in_tab_order_not_arrival_order() {
        let first = kekw_after([(Platform::Twitch, "x_7"), (Platform::Kick, "ex_p5")]);
        let second = kekw_after([(Platform::Kick, "ex_p5"), (Platform::Twitch, "x_7")]);
        assert_eq!(first, second);
        assert!(first.contains("7tv"), "the tab's first room wins: {first}");
    }

    /// the room's set exactly as the real routes shape it: 7tv/bttv/ffz rows
    /// from `/api/channel/:c/emotes`, never a kick-provider row (the server
    /// cannot reach kick's emote list), plus the streamer's upload.
    fn route_set() -> EmoteSet {
        let body: heatsync_core::emote::EmoteSetResponse = serde_json::from_str(
            r#"{"emotes":[
                {"name":"catJAM","url":"https://cdn.7tv.app/emote/01ABC/2x.webp","provider":"7tv","id":"01ABC","animated":true},
                {"name":"Pog","url":"https://cdn.betterttv.net/emote/5f/2x.webp","provider":"bttv","id":"5f"}]}"#,
        )
        .unwrap();
        let owner = heatsync_core::emote::owner_list(
            &serde_json::json!({"emotes":[{"name":"Mine","url":"/uploads/e/mine.webp","hash":"abc"}]}),
            "https://heatsync.org",
        );
        EmoteSet::from_list(body.emotes.into_iter().chain(owner))
    }

    #[test]
    fn someone_elses_kick_token_teaches_nothing_and_goes_out_as_the_plain_word() {
        let (mut a, tx) = live();
        a.me_kick.push("me_k".into());
        a.emote_tx
            .send((Platform::Kick, "ex_p5".into(), route_set()))
            .unwrap();
        drain_emotes(&mut a);
        frame(
            &mut a,
            &tx,
            &kick_live("k1", "viewer", "[emote:37226:kekHype] hi"),
        );
        // it is positional: the room's names are exactly what they were
        assert!(a.emotes[KICK_TAB].get("kekHype").is_none());
        assert!(
            a.emotes[KICK_TAB].get("catJAM").is_some() && a.emotes[KICK_TAB].get("Mine").is_some()
        );
        // and the word is sent as typed
        assert_eq!(
            crate::input::kick_text(&a, "ex_p5", "kekHype catJAM Pog"),
            "kekHype catJAM Pog"
        );
    }

    #[test]
    fn a_forged_token_cannot_remap_a_name_or_push_out_my_own() {
        let (mut a, tx) = live();
        a.me_kick.push("me_k".into());
        a.emote_tx
            .send((Platform::Kick, "ex_p5".into(), route_set()))
            .unwrap();
        drain_emotes(&mut a);
        frame(
            &mut a,
            &tx,
            &kick_live("k0", "me_k", "[emote:37226:kekHype] hi"),
        );
        // a chatter names the room's 7tv emote and my own emote, with other ids
        frame(
            &mut a,
            &tx,
            &kick_live("k1", "viewer", "[emote:555:catJAM] [emote:777:kekHype]"),
        );
        assert_eq!(a.emotes[KICK_TAB].get("catJAM").unwrap().provider, "7tv");
        // …and floods the room with more unique tokens than the cap holds
        for i in 0..crate::refresh::LEARN_CAP + 50 {
            frame(
                &mut a,
                &tx,
                &kick_live(
                    &format!("f{i}"),
                    "viewer",
                    &format!("[emote:{}:flood{i}]", 5000 + i),
                ),
            );
        }
        assert_eq!(
            crate::input::kick_text(&a, "ex_p5", "kekHype catJAM"),
            "[emote:37226:kekHype] catJAM"
        );
    }

    #[test]
    fn my_kick_login_follows_the_account_and_does_not_pile_up() {
        let (mut a, _tx) = live();
        let (ntx, nrx) = std::sync::mpsc::channel();
        a.names_rx = nrx;
        ntx.send(vec![
            (Platform::Twitch, "t".into()),
            (Platform::Kick, "old_k".into()),
        ])
        .unwrap();
        drain_hs(&mut a);
        assert_eq!(a.me_kick, ["old_k"]);
        // relinked to another kick account: the old name stops being mine
        ntx.send(vec![
            (Platform::Twitch, "t".into()),
            (Platform::Kick, "new_k".into()),
        ])
        .unwrap();
        drain_hs(&mut a);
        assert_eq!(a.me_kick, ["new_k"]);
        // kick unlinked: nobody on kick is me
        ntx.send(vec![(Platform::Twitch, "t".into())]).unwrap();
        drain_hs(&mut a);
        assert!(a.me_kick.is_empty());
    }

    #[test]
    fn my_own_echoed_kick_token_is_written_as_a_token_in_that_room_only() {
        let (mut a, tx) = live();
        a.me_kick.push("Me_K".into());
        a.emote_tx
            .send((Platform::Kick, "ex_p5".into(), route_set()))
            .unwrap();
        drain_emotes(&mut a);
        // my own line (any case of my login) proves the emote is mine here
        frame(
            &mut a,
            &tx,
            &kick_live("k1", "me_k", "[emote:37226:kekHype] hi"),
        );
        assert_eq!(
            crate::input::kick_text(&a, "ex_p5", "kekHype catJAM Pog"),
            "[emote:37226:kekHype] catJAM Pog"
        );
        let e = a.emotes[KICK_TAB].get("kekHype").expect("mine draws too");
        assert_eq!((e.provider.as_str(), e.id.as_str()), ("kick", "37226"));
        // another room never learned it: plain, and its tab does not draw it
        assert_eq!(crate::input::kick_text(&a, "other", "kekHype"), "kekHype");
        assert!(a.emotes[0].get("kekHype").is_none(), "another room's set");
        // someone else using a different emote in this room does not prove it for me
        frame(
            &mut a,
            &tx,
            &kick_live("k2", "viewer", "[emote:99:subOnly] hi"),
        );
        assert_eq!(
            crate::input::kick_text(&a, "ex_p5", "subOnly kekHype"),
            "subOnly [emote:37226:kekHype]"
        );
        // a refresh of the room's set (a server answer with no kick rows) keeps it
        let t = std::time::Instant::now();
        let k = crate::refresh::key(Platform::Kick, "ex_p5");
        a.refresh.seed(k.clone(), &route_set(), t);
        let tab = crate::emotesync::tab_set(&a.channels[KICK_TAB], &a.refresh, &a.globals);
        assert!(tab.get("kekHype").is_some() && tab.get("catJAM").is_some());
    }

    #[test]
    fn what_the_app_says_about_itself_is_marked_local_and_chat_is_not() {
        let mut a = crate::special::tests::app();
        // heatsync's own words (a confirmation, a refusal)
        a.hs_tx
            .send(crate::hsauth::Note {
                platform: Platform::Twitch,
                channel: "x_7".into(),
                text: "added MeN to slot 12".into(),
                sent: false,
                is_send: false,
                used: Vec::new(),
                logged_out: false,
                undo: None,
                link: false,
                words: String::new(),
            })
            .unwrap();
        drain_hs(&mut a);
        let row = a.channels[0].messages.back().expect("the note row");
        assert_eq!(
            row.note.as_ref().map(|n| n.what.as_str()),
            Some("added MeN to slot 12")
        );
        assert!(
            row.extra.local,
            "a heatsync note is the app talking, not the platform"
        );
        // the sender's feedback (a rejected send) is the app's words too
        let (tx, rx) = channel();
        a.twitch_notes = Some(rx);
        tx.send(crate::twitch::Note {
            channel: Some("x_7".into()),
            text: "slow mode — please wait a moment".into(),
            held: false,
            lock: None,
        })
        .unwrap();
        drain_twitch(&mut a);
        let row = a.channels[0].messages.back().expect("the note row");
        assert!(
            row.extra.local,
            "a twitch sender note is the app talking too"
        );
        // a line that happened on the platform is not
        let (mut a, tx) = live();
        frame(&mut a, &tx, &kick_live("k9", "viewer", "hello"));
        let row = a.channels[KICK_TAB].messages.back().expect("the chat row");
        assert!(!row.extra.local);
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn a_youtube_tab_asks_for_history_only_when_it_is_opened_by_channel_id() {
        assert!(has_history(Platform::Twitch, "x_7"));
        assert!(has_history(Platform::Kick, "x_7"));
        assert!(has_history(Platform::Youtube, "UCexample000000000000004"));
        assert!(!has_history(Platform::Youtube, "46rF9XLm4N0"));
        assert!(!has_history(Platform::Youtube, "@p_7"));
    }
}
