//! the went-live / switched / went-offline rows: `c_7 ● went live — Doom · the title`.
//! this file decides who a row names (colour + paint, resolved at draw time so
//! a better source restyles it the moment it lands), how it reads, and the
//! history rows that join the room tabs (the server's last 15 min, and the
//! start of a live twitch stream).

use std::collections::{HashMap, VecDeque};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::proto::{ChatLine, StreamKind};
use heatsync_core::streamev::{echoed, Beat, StreamEvents};
use heatsync_core::{Channel, Extra, Message, Note, NoteKind, Platform, TabKind};
use ratatui::style::{Color, Style};

use crate::app::App;
use crate::followlog::FollowLog;
use crate::paints::{Paints, UserLook};

/// logins remembered from chat (colour + paint id); the oldest go first.
const SEEN_CAP: usize = 2048;
/// the same replayed event, seen twice, lands inside this many seconds.
const DUP_SECS: u64 = 60;
/// a live push and the stream-start row for one go-live land this close.
const START_DUP_SECS: u64 = 300;

#[derive(Default)]
struct Who {
    color: Option<String>,
    uid: Option<String>,
}

/// what chat has told us about a login on a platform this session.
#[derive(Default)]
pub(crate) struct Seen {
    map: HashMap<(Platform, String), Who>,
    order: VecDeque<(Platform, String)>,
}

impl Seen {
    /// remember a chatter's colour and paint-space id. a missing one never
    /// erases a known one.
    pub(crate) fn note(
        &mut self,
        platform: Platform,
        login: &str,
        color: Option<&str>,
        uid: Option<&str>,
    ) {
        if login.is_empty() || (color.is_none() && uid.is_none()) {
            return;
        }
        let k = (platform, login.to_lowercase());
        if !self.map.contains_key(&k) {
            self.order.push_back(k.clone());
            while self.order.len() > SEEN_CAP {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
        }
        let w = self.map.entry(k).or_default();
        if let Some(c) = color {
            w.color = Some(c.to_string());
        }
        if let Some(u) = uid {
            w.uid = Some(u.to_string());
        }
    }

    fn get(&self, platform: Platform, login: &str) -> Option<&Who> {
        self.map.get(&(platform, login.to_lowercase()))
    }

    pub(crate) fn color(&self, platform: Platform, login: &str) -> Option<&str> {
        self.get(platform, login)?.color.as_deref()
    }

    pub(crate) fn uid(&self, platform: Platform, login: &str) -> Option<&str> {
        self.get(platform, login)?.uid.as_deref()
    }
}

/// is this one of the three stream rows (not a mentions-tab echo, which has no
/// name, and not a raid / hype / spike)?
pub(crate) fn is_row(m: &Message) -> bool {
    !m.user.is_empty()
        && matches!(
            m.note.as_ref().map(|n| n.kind),
            Some(NoteKind::Live | NoteKind::Offline | NoteKind::Category)
        )
}

/// the row's words after the name, and the colour they wear: a go-live is `● went live — Doom` and a game
/// switch `● switched — Doom`, the dot and the words in green for a go-live and cyan for a switch (red does not
/// read on the olive fill), anything else the plain `◆ went offline`. the stream's title follows a go-live as chat text (layout.rs).
pub(crate) fn parts(n: &Note) -> (String, Style) {
    let s = Style::new();
    match n.kind {
        NoteKind::Live => (format!("● {}", n.what), s.fg(Color::Green)),
        NoteKind::Category => {
            // the server's own text is english; strip it, or the translated verb.
            let verb = tr("streamrow.switched_to");
            let game = n
                .what
                .strip_prefix("switched — ")
                .or_else(|| n.what.strip_prefix(verb).map(str::trim_start))
                .unwrap_or("");
            (
                format!("● {verb} {game}").trim_end().to_string(),
                s.fg(Color::Cyan),
            )
        }
        _ => (format!("◆ {}", n.what), s.fg(Color::White)),
    }
}

/// the name colour, first source that answers: the frame's own, the
/// follow:colors map (twitch logins), what chat showed, the profile lookup.
/// `None` = fall to the tui's unknown-name white.
pub(crate) fn pick_color(
    frame: Option<&str>,
    map: Option<&str>,
    chat: Option<&str>,
    profile: Option<&str>,
) -> Option<String> {
    frame.or(map).or(chat).or(profile).map(str::to_string)
}

/// the look of a row's name at draw time: the paint for the streamer's id (the
/// frame's, else the one chat taught us), and the colour chain above.
pub(crate) fn look(m: &Message, paints: &Paints, follow: &FollowLog, seen: &Seen) -> UserLook {
    let uid = m.uid.as_deref().or_else(|| seen.uid(m.platform, &m.user));
    let prof = paints
        .look_for(uid, &m.user, true)
        .map(|l| l.into_owned())
        .unwrap_or_default();
    let map = (m.platform == Platform::Twitch)
        .then(|| follow.login_color(&m.user))
        .flatten();
    UserLook {
        paint: prof.paint,
        swatch: None,
        stv: prof.stv,
        color: pick_color(
            m.color.as_deref(),
            map,
            seen.color(m.platform, &m.user),
            // a heatsync-picked colour is never a twitch name's (twitch's own is the perk)
            prof.color
                .as_deref()
                .filter(|_| m.platform != Platform::Twitch),
        ),
        // the badges that hang off the same id as the paint, like the desktop app's rows
        badge: prof.badge,
        stv_badge: prof.stv_badge.clone(),
        plus: prof.plus,
        uid: uid.and_then(|u| u.parse().ok()),
    }
}

/// a stream line as a tab message stamped `ts` seconds.
pub(crate) fn message(l: ChatLine, ts: u64) -> Message {
    let beat = beat_of(&l);
    Message {
        platform: l.platform,
        user: l.user,
        text: String::new(),
        color: l.color,
        badges: Vec::new(),
        reply_to: None,
        id: l.id,
        gone: None,
        note: l.note,
        emotes: None,
        tags: Vec::new(),
        extra: Extra {
            ts,
            beat,
            ..Default::default()
        },
        uid: l.uid,
        heat: 0.0,
    }
}

/// the tabs a followed channel's event belongs in: its own, else every room tab.
pub(crate) fn targets(channels: &[Channel], platform: Platform, channel: &str) -> Vec<usize> {
    let own: Vec<usize> = (0..channels.len())
        .filter(|&i| channels[i].matches(platform, channel))
        .collect();
    if !own.is_empty() {
        return own;
    }
    (0..channels.len())
        .filter(|&i| channels[i].kind == TabKind::Channel)
        .collect()
}

/// is `m` already in the tab: same stable id, or the same event a moment apart.
fn already(ch: &Channel, m: &Message) -> bool {
    let kind = m.note.as_ref().map(|n| n.kind);
    ch.messages.iter().any(|e| {
        if m.id.is_some() && e.id == m.id {
            return true;
        }
        if !is_row(e) || e.platform != m.platform || e.user != m.user {
            return false;
        }
        if kind == Some(NoteKind::Live) {
            return e.note.as_ref().map(|n| n.kind) == kind
                && e.extra.ts.abs_diff(m.extra.ts) <= START_DUP_SECS;
        }
        e.note == m.note && e.extra.ts.abs_diff(m.extra.ts) <= DUP_SECS
    }) || told_already(ch, m)
}

/// a switched row for the game the channel was last told to be on (its newest went-live or switched row here) is that
/// row's news again, however far apart the live row and the replay's clocks say they are: one dedupe for both paths
fn told_already(ch: &Channel, m: &Message) -> bool {
    let Some((false, game)) = m.extra.beat.as_ref().map(|(on, g)| (*on, g)) else {
        return false;
    };
    ch.messages
        .iter()
        .rev()
        .find(|e| e.platform == m.platform && e.user == m.user && e.extra.beat.is_some())
        .and_then(|e| e.extra.beat.as_ref())
        .is_some_and(|(_, g)| g == game)
}

/// slot a history row into a tab by its own time. quiet: no heat, no unread, no light.
pub(crate) fn place(ch: &mut Channel, m: Message) -> bool {
    let who = (m.platform, m.user.clone());
    let put = !already(ch, &m) && ch.insert_by_ts(m);
    if put {
        drop_echoes(ch, who.0, &who.1);
    }
    put
}

/// the switched rows of one stream start that only echo its go-live leave the tab (`streamev::echoed`): one
/// line, the went-live one, whichever came first. how many went.
pub(crate) fn drop_echoes(ch: &mut Channel, platform: Platform, user: &str) -> usize {
    let mine: Vec<usize> = (0..ch.messages.len())
        .filter(|&i| {
            let m = &ch.messages[i];
            m.platform == platform && m.user.eq_ignore_ascii_case(user) && m.extra.beat.is_some()
        })
        .collect();
    if mine.len() < 2 {
        return 0;
    }
    let beats: Vec<Beat> = mine
        .iter()
        .filter_map(|&i| {
            let m = &ch.messages[i];
            let (online, game) = m.extra.beat.clone()?;
            Some(Beat {
                at: m.extra.ts,
                online,
                game,
            })
        })
        .collect();
    let gone = echoed(&beats);
    // from the back, so the numbers still to take out stay right
    for &k in gone.iter().rev() {
        ch.remove_line(mine[k]);
    }
    gone.len()
}

/// a stream line's beat, for the row it becomes: went live (true) or switched (false) and the game, lowercase.
pub(crate) fn beat_of(l: &ChatLine) -> Option<(bool, String)> {
    let s = l.stream.as_ref()?;
    match s.kind {
        StreamKind::Online => Some((true, s.game.to_lowercase())),
        StreamKind::Update => Some((false, s.game.to_lowercase())),
        StreamKind::Offline => None,
    }
}

/// `follow:history`: switched / offline rows younger than the replay window
/// join the room tabs at their own times. a went-live is never replayed (the
/// stream-start row covers it).
pub(crate) fn replay(app: &mut App, events: &[(ChatLine, u64)], now_secs: u64) {
    let now_ms = now_secs.saturating_mul(1000);
    // what the channel is on now, as the replay knows it: the newest switch, so a live frame for that game that
    // comes after it is the same news (the oldest first would leave the game the channel left)
    let mut newest: Vec<&(ChatLine, u64)> = events.iter().collect();
    newest.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    for (l, at_ms) in newest {
        if let Some(s) = l.stream.as_ref().filter(|s| s.kind == StreamKind::Update) {
            if app.events.shows(l.extra.event)
                && StreamEvents::replay_keeps(l, Some(now_ms.saturating_sub(*at_ms)))
            {
                app.streams.learn_game(l.platform, &l.channel, &s.game);
            }
        }
    }
    for (l, at_ms) in events {
        let ts = (at_ms / 1000).min(now_secs);
        let m = message(l.clone(), ts);
        if l.stream.is_none()
            || !app.events.shows(l.extra.event)
            || !is_row(&m)
            || !StreamEvents::replay_keeps(l, Some(now_ms.saturating_sub(*at_ms)))
            || crate::eventhide::hides_line(app, l)
        {
            continue;
        }
        if let Some(u) = &l.uid {
            app.paints.want(u);
        }
        for i in targets(&app.channels, l.platform, &l.channel) {
            place(&mut app.channels[i], m.clone());
        }
    }
}

/// the row for the moment a live stream began.
pub(crate) fn went_live(login: &str, start: u64, game: &str) -> Message {
    let login = login.to_lowercase();
    let what = if game.is_empty() {
        tr("streamrow.went_live").to_string()
    } else {
        trf("streamrow.went_live_game", &[("game", game)])
    };
    Message {
        platform: Platform::Twitch,
        user: login.clone(),
        text: String::new(),
        color: None,
        badges: Vec::new(),
        reply_to: None,
        id: Some(format!("went-live:{login}:{start}")),
        gone: None,
        note: Some(Note {
            kind: NoteKind::Live,
            what,
        }),
        emotes: None,
        tags: Vec::new(),
        extra: Extra {
            ts: start,
            beat: Some((true, game.to_lowercase())),
            ..Default::default()
        },
        uid: None,
        heat: 0.0,
    }
}

/// a twitch tab's history just loaded: if the stream is live and the history
/// reaches back to its start, the went-live row goes in at that time. true =
/// inserted. `oldest` is the history's oldest known time (0 = unknown).
pub(crate) fn start_row(
    ch: &mut Channel,
    login: &str,
    oldest: u64,
    start: u64,
    game: &str,
    now: u64,
) -> bool {
    if oldest == 0 || start == 0 || start > now || oldest > start {
        return false;
    }
    place(ch, went_live(login, start, game))
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::events::Switch;
    use heatsync_core::proto::{parse, Event};
    use heatsync_core::Unread;

    fn chat_line(raw: &str) -> ChatLine {
        match parse(raw) {
            Event::Chat(l) => l,
            e => panic!("{e:?}"),
        }
    }

    fn row_of(raw: &str) -> Message {
        message(chat_line(raw), 100)
    }

    /// an app that is away with the title flash on: each alert is one more in `(n) heatsync`.
    fn away() -> App {
        let mut app = crate::special::tests::app();
        app.alerts = crate::alert::Alerts::from_config(crate::alert::Bell::Off, true, true).plain();
        app.alerts.focus(false);
        app
    }

    fn rung(app: &mut App) -> String {
        String::from_utf8(app.alerts.take()).unwrap()
    }

    #[test]
    fn a_followed_channel_going_live_alerts_once_and_going_offline_does_not() {
        let mut app = away();
        let live = r#"{"type":"follow:stream:online","platform":"twitch","channel":"c_7","game":"Doom","title":"speedruns"}"#;
        crate::feed::route(&mut app, chat_line(live), 0);
        let out = rung(&mut app);
        assert!(out.contains("(1) heatsync"), "the title counted: {out:?}");
        assert!(out.contains("c_7 went live"), "{out:?}");
        assert!(out.contains("speedruns"), "{out:?}");
        // the server's re-broadcast of the same go-live is the guards' to drop
        crate::feed::route(&mut app, chat_line(live), 1);
        assert!(rung(&mut app).is_empty(), "one go-live, one alert");
        let off = r#"{"type":"follow:stream:offline","platform":"twitch","channel":"c_7"}"#;
        crate::feed::route(&mut app, chat_line(off), 2);
        assert!(rung(&mut app).is_empty(), "going offline is quiet");
    }

    const RAID: &str =
        r#"{"type":"stream:raid","platform":"twitch","channel":"x_7","target":"b","viewers":5}"#;
    const REDEEM: &str = r#"{"type":"stream:redeem","platform":"twitch","channel":"x_7","user":"u","title":"hydrate","cost":5}"#;
    const KICK_SUB: &str = r#"{"type":"kick-sub-event","channel":"ex_p5","username":"amy","eventType":"new","message":"amy subscribed"}"#;
    const SPIKE: &str =
        r#"{"type":"moment:spike","platform":"twitch","channel":"x_7","rate":50,"baseline":10}"#;
    const HYPE: &str =
        r#"{"type":"stream:hype-start","platform":"twitch","channel":"x_7","level":2}"#;
    const OFFLINE: &str = r#"{"type":"stream:offline","platform":"twitch","channel":"x_7"}"#;
    const ONLINE: &str =
        r#"{"type":"stream:online","platform":"twitch","channel":"x_7","game":"Doom"}"#;
    const SWITCHED: &str =
        r#"{"type":"stream:update","platform":"twitch","channel":"x_7","game":"B","prevGame":"A"}"#;

    fn shown(app: &mut App, raw: &str) -> usize {
        crate::feed::route(app, chat_line(raw), 0).len()
    }

    #[test]
    fn each_event_answers_to_its_own_switch_with_the_shared_defaults() {
        let mut app = crate::special::tests::app();
        // the shared contract ships offline off, the rest on (hype trains and redeems too)
        assert_eq!(
            [OFFLINE, HYPE, REDEEM, RAID, KICK_SUB, SWITCHED, ONLINE].map(|r| shown(&mut app, r)),
            [0, 1, 1, 1, 1, 1, 1]
        );
        // the spike lands in the room tabs itself (see the hot-chat test), so it is counted there
        assert_eq!(shown(&mut app, SPIKE), 0);
        assert_eq!(app.channels[0].messages.len(), 1);
        for (raw, sw) in [
            (OFFLINE, Switch::Offline),
            (HYPE, Switch::Hype),
            (REDEEM, Switch::Redeem),
            (RAID, Switch::Raid),
            (KICK_SUB, Switch::Sub),
        ] {
            // a fresh app each time: the guards' 60s dedupe would hide a repeat
            let mut app = crate::special::tests::app();
            let on = app.events.get(sw);
            app.events.set(sw, !on);
            assert_eq!(shown(&mut app, raw), usize::from(!on), "{sw:?} flipped");
        }
        let mut quiet = crate::special::tests::app();
        quiet.events.set(Switch::Spike, false);
        shown(&mut quiet, SPIKE);
        assert!(quiet.channels[0].messages.is_empty(), "spike off");
    }

    #[test]
    fn a_youtube_event_answers_to_its_own_switch_and_a_plain_line_to_none() {
        let raw = r##"{"type":"youtube:chat","videoId":"v","messages":[
            {"user":"a","text":"a"},
            {"type":"superchat","user":"b","text":"b","amount":"$5.00"},
            {"type":"supersticker","user":"c","text":"c","amount":"$2.00"},
            {"type":"membership","user":"d","text":"d","systemMsg":"Welcome!"},
            {"type":"membership","user":"e","text":"e","systemMsg":"Member for 6 months"},
            {"type":"giftpurchase","user":"f","text":"f","systemMsg":"f gifted 5 memberships"}]}"##;
        let lines = || -> Vec<ChatLine> {
            match parse(raw) {
                Event::Batch(es) => es
                    .into_iter()
                    .map(|e| match e {
                        Event::Chat(l) => l,
                        e => panic!("{e:?}"),
                    })
                    .collect(),
                e => panic!("{e:?}"),
            }
        };
        let drawn = |app: &mut App| -> Vec<String> {
            lines()
                .into_iter()
                .flat_map(|l| crate::feed::route(app, l, 0))
                .map(|l| l.content)
                .collect()
        };
        let mut app = crate::special::tests::app();
        assert_eq!(drawn(&mut app), ["a", "b", "c", "d", "e", "f"], "all on");
        for (sw, gone) in [
            (Switch::YtSuperchat, "b"),
            (Switch::YtSupersticker, "c"),
            (Switch::YtMembership, "d"),
            (Switch::YtMilestone, "e"),
            (Switch::YtGifts, "f"),
        ] {
            let mut app = crate::special::tests::app();
            app.events.set(sw, false);
            let out = drawn(&mut app);
            assert_eq!(out.len(), 5, "{sw:?}: {out:?}");
            assert!(!out.iter().any(|u| u == gone), "{sw:?} holds {gone}");
        }
    }

    /// the mentions tab holds the lines that ping you and nothing else: every kind of news this tab can be told
    /// (a hot-chat callout, a go-live, a switch, an offline, a raid, a redeem, a hype train, a kick sub) goes
    /// to the room tabs and never to it, with the mentions tab focused too
    #[test]
    fn the_mentions_tab_never_gets_news() {
        let follow =
            r#"{"type":"follow:stream:online","platform":"twitch","channel":"c_7","game":"Doom"}"#;
        for focus_mentions in [false, true] {
            let mut app = crate::special::tests::app();
            let m = crate::special::add(&mut app, TabKind::Mentions);
            if focus_mentions {
                app.focus = m;
            }
            for raw in [
                SPIKE, ONLINE, SWITCHED, OFFLINE, RAID, REDEEM, HYPE, KICK_SUB, follow,
            ] {
                let out = crate::feed::route(&mut app, chat_line(raw), 0);
                for l in out {
                    let to = targets(&app.channels, l.platform, &l.channel);
                    assert!(!to.contains(&m), "{raw} is aimed at the mentions tab");
                }
            }
            assert!(
                app.channels[m].messages.is_empty(),
                "the mentions tab holds news: {:?}",
                app.channels[m].messages.len()
            );
            let rooms: usize = (0..app.channels.len())
                .filter(|&i| app.channels[i].kind == TabKind::Channel)
                .map(|i| app.channels[i].messages.len())
                .sum();
            assert!(rooms > 0, "the room tabs did get the hot-chat callout");
        }
    }

    #[test]
    fn a_go_live_that_is_not_drawn_still_swallows_its_switched_to_twin() {
        let mut app = crate::special::tests::app();
        app.events.set(Switch::Online, false);
        assert_eq!(shown(&mut app, ONLINE), 0, "the go-live row is off");
        let twin = r#"{"type":"stream:update","platform":"twitch","channel":"x_7","game":"Doom"}"#;
        assert_eq!(shown(&mut app, twin), 0, "held for its go-live");
        assert!(
            app.streams.tick(10_000).is_empty(),
            "the twin was swallowed with it, not released later"
        );
    }

    #[test]
    fn a_followed_channels_real_game_switch_lands_in_every_room_tab_at_once() {
        let mut app = crate::special::tests::app();
        let raw = r#"{"type":"follow:stream:update","platform":"twitch","channel":"mrlammasc","game":"Diablo II: Resurrected","prevGame":"Just Chatting"}"#;
        crate::feed::take_line(&mut app, chat_line(raw), 0);
        for c in &app.channels {
            let m = c.messages.back().expect("the row is in every room tab");
            let n = m.note.as_ref().unwrap();
            assert_eq!(
                (m.user.as_str(), n.kind, n.what.as_str()),
                (
                    "mrlammasc",
                    NoteKind::Category,
                    "switched — Diablo II: Resurrected"
                )
            );
        }
        // the same switch again inside a minute is one row
        crate::feed::take_line(&mut app, chat_line(raw), 1);
        assert!(app.channels.iter().all(|c| c.messages.len() == 1));
    }

    /// one stream start is one row: kick says it first and draws at once, twitch saying it later adds its mark to
    /// that row in every tab (the first title stays, no second row, no second alert); ten minutes on, the other
    /// platform's telling is a row of its own
    #[test]
    fn a_go_live_told_by_two_platforms_is_one_row_wearing_both_marks_until_ten_minutes_pass() {
        let said = |p: &str, kind: &str, game: &str, title: &str| {
            format!(
                r#"{{"type":"follow:stream:{kind}","platform":"{p}","channel":"peanut","game":"{game}","title":"{title}","prevGame":"Old"}}"#
            )
        };
        let mut app = away();
        crate::feed::route(
            &mut app,
            chat_line(&said("kick", "online", "Chat", "kick title")),
            0,
        );
        assert!(
            rung(&mut app).contains("peanut went live"),
            "the first telling rings"
        );
        let rows = |app: &App| -> Vec<(Platform, Vec<Platform>, String)> {
            app.channels[0]
                .messages
                .iter()
                .map(|m| (m.platform, m.extra.also.clone(), m.text.clone()))
                .collect()
        };
        assert_eq!(rows(&app).len(), 1, "drawn at once");
        crate::feed::route(
            &mut app,
            chat_line(&said("twitch", "online", "Chat", "twitch title")),
            60_000,
        );
        assert!(rung(&mut app).is_empty(), "no second alert");
        let got = rows(&app);
        assert_eq!(got.len(), 1, "no second row");
        assert_eq!(
            (got[0].0, got[0].1.clone()),
            (Platform::Kick, vec![Platform::Twitch])
        );
        assert!(
            got[0].2.contains("kick title"),
            "the first title stays: {:?}",
            got[0].2
        );
        assert!(
            app.channels.iter().all(|c| c
                .messages
                .back()
                .is_some_and(|m| m.extra.also == [Platform::Twitch])),
            "every tab holding the row got the mark"
        );
        // a switch both told is one row; another game is a row of its own
        crate::feed::route(
            &mut app,
            chat_line(&said("kick", "update", "Dune", "")),
            100_000,
        );
        crate::feed::route(
            &mut app,
            chat_line(&said("twitch", "update", "Dune", "")),
            100_500,
        );
        crate::feed::route(
            &mut app,
            chat_line(&said("twitch", "update", "Stonewards", "")),
            101_000,
        );
        let got = rows(&app);
        assert_eq!(
            got.len(),
            3,
            "go-live, one joined switch, one other switch: {got:?}"
        );
        assert_eq!(got[1].1, vec![Platform::Twitch]);
        assert!(got[2].1.is_empty());
        // past the window another platform's telling is its own row
        let mut late = away();
        crate::feed::route(
            &mut late,
            chat_line(&said("kick", "online", "Chat", "t")),
            0,
        );
        crate::feed::route(
            &mut late,
            chat_line(&said("twitch", "online", "Chat", "t")),
            heatsync_core::joinrow::JOIN_MS,
        );
        assert_eq!(late.channels[0].messages.len(), 2);
    }

    /// the stream-row words of every row of tab `i`
    fn row_words(app: &App, i: usize) -> Vec<String> {
        app.channels[i]
            .messages
            .iter()
            .filter(|m| is_row(m))
            .map(|m| m.note.as_ref().unwrap().what.clone())
            .collect()
    }

    /// itsaident 12-31: a stream start told as a go-live and as a switch into the same game is one row, the
    /// go-live's, whichever the app hears first; a real switch later, or into another game, is a row of its own
    #[test]
    fn a_go_live_and_the_switch_into_its_game_are_one_row_either_way_and_a_real_switch_shows() {
        let live = |g: &str| {
            format!(
                r#"{{"type":"stream:online","platform":"twitch","channel":"x_7","game":"{g}"}}"#
            )
        };
        let sw = |g: &str, prev: &str| {
            format!(
                r#"{{"type":"stream:update","platform":"twitch","channel":"x_7","game":"{g}","prevGame":"{prev}"}}"#
            )
        };
        for live_first in [true, false] {
            let mut app = crate::special::tests::app();
            let (a, b) = (live("Just Chatting"), sw("just chatting", "Valorant"));
            let order = if live_first { [&a, &b] } else { [&b, &a] };
            for (n, raw) in order.into_iter().enumerate() {
                crate::feed::take_line(&mut app, chat_line(raw), n as u64);
            }
            assert_eq!(
                row_words(&app, 0),
                ["went live — Just Chatting"],
                "live_first {live_first}"
            );
            // a real switch later is its own row, and so is the switch back to the go-live's game after it
            crate::feed::take_line(
                &mut app,
                chat_line(&sw("Elden Ring", "Just Chatting")),
                20_000,
            );
            crate::feed::take_line(
                &mut app,
                chat_line(&sw("Just Chatting", "Elden Ring")),
                40_000,
            );
            assert_eq!(
                row_words(&app, 0),
                [
                    "went live — Just Chatting",
                    "switched — Elden Ring",
                    "switched — Just Chatting"
                ],
                "live_first {live_first}"
            );
        }
    }

    /// the stream-start row a channel's history gets and the switch the server replays for the same minute are one
    /// row, in either arrival order
    #[test]
    fn a_replayed_switch_at_the_stream_start_is_the_go_lives_echo_either_way_round() {
        let start = NOW - 200;
        let raw = r#"{"type":"follow:stream:update","platform":"twitch","channel":"x_7","game":"Chess","prevGame":"Go"}"#;
        for row_first in [true, false] {
            let mut app = crate::special::tests::app();
            let put = |app: &mut App| {
                app.channels[0].messages.clear();
                place(&mut app.channels[0], went_live("x_7", start, "Chess"));
            };
            let h = hist(&[(raw, (start + 30) * 1000)]);
            if row_first {
                put(&mut app);
                replay(&mut app, &h, NOW);
            } else {
                replay(&mut app, &h, NOW);
                // the history reaches the start, so the row goes in beside what the replay put there
                place(&mut app.channels[0], went_live("x_7", start, "Chess"));
            }
            assert_eq!(
                row_words(&app, 0),
                ["went live — Chess"],
                "row_first {row_first}"
            );
        }
    }

    /// the went-live row and the switched row of one channel draw the same streamer: an id only one frame carried
    /// is the id of both, so the paint and badges match
    #[test]
    fn a_went_live_and_a_switched_row_of_one_channel_read_the_same_streamer_id() {
        let mut app = crate::special::tests::app();
        let live = r#"{"type":"stream:online","platform":"twitch","channel":"x_7","game":"Chess","userId":"41234"}"#;
        let sw = r#"{"type":"stream:update","platform":"twitch","channel":"x_7","game":"Go","prevGame":"Chess"}"#;
        crate::feed::take_line(&mut app, chat_line(live), 0);
        crate::feed::take_line(&mut app, chat_line(sw), 20_000);
        let rows: Vec<&Message> = app.channels[0]
            .messages
            .iter()
            .filter(|m| is_row(m))
            .collect();
        assert_eq!(rows.len(), 2);
        let id = |m: &Message| {
            m.uid
                .clone()
                .or_else(|| app.seen.uid(m.platform, &m.user).map(str::to_string))
        };
        assert_eq!(id(rows[0]).as_deref(), Some("41234"));
        assert_eq!(
            id(rows[1]),
            id(rows[0]),
            "the switch row reads the go-live's id"
        );
    }

    /// venalis, desktop 12-31: a switch drawn live and the same switch replayed from history (a minute or more apart
    /// by the clocks) is one row, whichever comes first; another game's replay is its own row
    #[test]
    fn a_live_switch_and_its_replay_are_one_row_whatever_the_clocks_say() {
        let raw = r#"{"type":"follow:stream:update","platform":"twitch","channel":"x_7","game":"Just Chatting","prevGame":"Valorant"}"#;
        let other = r#"{"type":"follow:stream:update","platform":"twitch","channel":"x_7","game":"Elden Ring","prevGame":"Just Chatting"}"#;
        // live first, the replay three minutes older
        let mut app = crate::special::tests::app();
        crate::feed::take_line(&mut app, chat_line(raw), 0);
        replay(&mut app, &hist(&[(raw, (NOW - 200) * 1000)]), NOW);
        assert_eq!(row_words(&app, 0), ["switched — Just Chatting"]);
        replay(&mut app, &hist(&[(other, (NOW - 100) * 1000)]), NOW);
        assert_eq!(row_words(&app, 0).len(), 2, "another game is its own row");
        // the replay first, then the live frame for the same switch
        let mut app = crate::special::tests::app();
        replay(&mut app, &hist(&[(raw, (NOW - 200) * 1000)]), NOW);
        crate::feed::take_line(&mut app, chat_line(raw), 0);
        assert_eq!(row_words(&app, 0), ["switched — Just Chatting"]);
    }

    #[test]
    fn a_switched_off_event_is_left_out_of_history_too() {
        let mut app = crate::special::tests::app();
        let h = hist(&[(
            r#"{"type":"follow:stream:offline","platform":"twitch","channel":"x_7"}"#,
            (NOW - 5) * 1000,
        )]);
        replay(&mut app, &h, NOW);
        assert!(app.channels.iter().all(|c| c.messages.is_empty()), "off");
        app.events.set(Switch::Offline, true);
        replay(&mut app, &h, NOW);
        assert_eq!(app.channels[0].messages.len(), 1, "on");
    }

    #[test]
    fn the_live_alert_switch_and_a_muted_tab_silence_a_go_live() {
        let mut app = away();
        app.alerts.live = false;
        let live = r#"{"type":"follow:stream:online","platform":"twitch","channel":"c_7"}"#;
        crate::feed::route(&mut app, chat_line(live), 0);
        assert!(rung(&mut app).is_empty(), "switched off");
        app.alerts.live = true;
        // a room with a tab: its own go-live rings, the follow twin does not make it two
        let own = r#"{"type":"stream:online","platform":"twitch","channel":"x_7"}"#;
        let twin = r#"{"type":"follow:stream:online","platform":"twitch","channel":"x_7"}"#;
        crate::feed::route(&mut app, chat_line(twin), 10);
        crate::feed::route(&mut app, chat_line(own), 11);
        let out = rung(&mut app);
        assert_eq!(out.matches("went live").count(), 1, "{out:?}");
        // the same room muted with Q: quiet
        crate::feed::route(
            &mut app,
            chat_line(r#"{"type":"stream:offline","platform":"twitch","channel":"x_7"}"#),
            20,
        );
        app.alerts.quiet.insert("twitch:x_7".into());
        rung(&mut app);
        crate::feed::route(&mut app, chat_line(own), 30);
        assert!(rung(&mut app).is_empty(), "a muted tab stays quiet");
    }

    #[test]
    fn a_go_live_is_green_a_switch_cyan_and_an_offline_white() {
        for (raw, words, hue) in [
            (
                r#"{"type":"stream:online","platform":"twitch","channel":"C","game":"Doom"}"#,
                "● went live — Doom",
                Color::Green,
            ),
            (
                r#"{"type":"stream:online","platform":"twitch","channel":"c"}"#,
                "● went live",
                Color::Green,
            ),
            (
                r#"{"type":"stream:update","platform":"twitch","channel":"c","game":"B","prevGame":"A"}"#,
                "● switched — B",
                Color::Cyan,
            ),
            (
                r#"{"type":"stream:offline","platform":"twitch","channel":"c"}"#,
                "◆ went offline",
                Color::White,
            ),
        ] {
            let m = row_of(raw);
            assert!(is_row(&m));
            let (w, s) = parts(m.note.as_ref().unwrap());
            assert_eq!((w.as_str(), s.fg), (words, Some(hue)), "{raw}");
        }
    }

    #[test]
    fn raids_and_nameless_echoes_are_not_rows() {
        let raid = row_of(
            r#"{"type":"stream:raid","platform":"twitch","channel":"c","target":"t","viewers":3}"#,
        );
        assert!(!is_row(&raid));
        let mut echo = row_of(r#"{"type":"stream:offline","platform":"twitch","channel":"c"}"#);
        echo.user.clear();
        assert!(!is_row(&echo));
    }

    #[test]
    fn name_colour_goes_frame_then_map_then_chat_then_profile() {
        let all = (
            Some("#010101"),
            Some("#020202"),
            Some("#030303"),
            Some("#040404"),
        );
        let got = |f, m, c, p| pick_color(f, m, c, p);
        assert_eq!(got(all.0, all.1, all.2, all.3).as_deref(), all.0);
        assert_eq!(got(None, all.1, all.2, all.3).as_deref(), all.1);
        assert_eq!(got(None, None, all.2, all.3).as_deref(), all.2);
        assert_eq!(got(None, None, None, all.3).as_deref(), all.3);
        assert_eq!(got(None, None, None, None), None);
    }

    #[test]
    fn look_walks_the_chain_and_restyles_when_a_source_lands() {
        let paints = Paints::new();
        let mut follow = FollowLog::default();
        let mut seen = Seen::default();
        let m = row_of(r#"{"type":"stream:offline","platform":"twitch","channel":"c_7"}"#);
        assert_eq!(look(&m, &paints, &follow, &seen).color, None);
        seen.note(Platform::Twitch, "C_7", Some("#030303"), None);
        assert_eq!(
            look(&m, &paints, &follow, &seen).color.as_deref(),
            Some("#030303")
        );
        follow.set_colors(vec![("c_7".into(), "#020202".into())]);
        assert_eq!(
            look(&m, &paints, &follow, &seen).color.as_deref(),
            Some("#020202")
        );
        let framed = row_of(
            r##"{"type":"stream:offline","platform":"twitch","channel":"c_7","color":"#010101"}"##,
        );
        assert_eq!(
            look(&framed, &paints, &follow, &seen).color.as_deref(),
            Some("#010101")
        );
        // the follow map is twitch logins: a kick row never borrows it
        let kick = row_of(r#"{"type":"stream:offline","platform":"kick","channel":"c_7"}"#);
        assert_eq!(look(&kick, &paints, &follow, &seen).color, None);
    }

    /// bobross, greekgodx, itsaident, heller on 12-29: a twitch row's name wears twitch's own chat colour (the follow map's,
    /// or the one looked up), never the steady colour made from the name, and the badges of its id come with the paint
    #[test]
    fn a_twitch_rows_name_wears_the_colour_its_chain_found_and_its_badges_come_with_it() {
        use crate::layout::{layout_message, name_color, EmoteMode, Look};
        use heatsync_core::emote::EmoteSet;
        let mut paints = Paints::new();
        paints.insert_for_test(
            "777",
            UserLook {
                badge: heatsync_core::hsbadge::by_id("ember"),
                stv_badge: Some("https://cdn.7tv.app/badge/x/3x".into()),
                plus: Some(1_700_000_000),
                color: Some("#00ff00".into()),
                ..Default::default()
            },
        );
        let mut follow = FollowLog::default();
        let seen = Seen::default();
        let row = row_of(
            r#"{"type":"stream:online","platform":"twitch","channel":"c_7","userId":"777","game":"Doom"}"#,
        );
        let name_fg = |u: &UserLook| {
            let set = EmoteSet::new();
            let rows = layout_message(
                &row,
                &set,
                EmoteMode::Text,
                80,
                &Look {
                    user: Some(u),
                    ..Look::default()
                },
            );
            rows[0]
                .line
                .spans
                .iter()
                .find(|s| s.content.as_ref() == "c_7")
                .map(|s| s.style.fg)
                .expect("the name is on the row")
        };
        // nothing known: the steady colour; the heatsync-picked green is not a twitch name's
        let bare = look(&row, &paints, &follow, &seen);
        assert_eq!(bare.color, None);
        assert_eq!(
            name_fg(&bare),
            Some(name_color(Platform::Twitch, "c_7", None, None))
        );
        // the badges of the id are there
        assert!(bare.badge.is_some() && bare.stv_badge.is_some() && bare.plus.is_some());
        // twitch's colour lands (the background lookup): the row restyles
        follow.set_colors(vec![("c_7".into(), "#ff8800".into())]);
        let found = look(&row, &paints, &follow, &seen);
        assert_eq!(found.color.as_deref(), Some("#ff8800"));
        let want = name_color(Platform::Twitch, "c_7", Some("#ff8800"), None);
        assert_eq!(name_fg(&found), Some(want));
        assert_ne!(want, name_color(Platform::Twitch, "c_7", None, None));
    }

    #[test]
    fn a_paint_is_found_by_the_frames_id_else_the_one_chat_taught() {
        let mut paints = Paints::new();
        let paint = |hex: &str| UserLook {
            paint: heatsync_core::paint::Paint::from_heatsync(&serde_json::json!({"base": {
                "type": "linear", "angle": 90,
                "stops": [{"color": hex, "pos": 0}, {"color": hex, "pos": 100}]}})),
            ..Default::default()
        };
        paints.insert_for_test("777", paint("#ff0000"));
        paints.insert_for_test("kick_9", paint("#00ff00"));
        let (follow, mut seen) = (FollowLog::default(), Seen::default());
        let framed = row_of(
            r#"{"type":"stream:offline","platform":"twitch","channel":"c_7","userId":"777"}"#,
        );
        assert_eq!(framed.uid.as_deref(), Some("777"));
        assert!(look(&framed, &paints, &follow, &seen).paint.is_some());
        // no id on the frame: nothing, until chat shows the login's id
        let bare = row_of(r#"{"type":"stream:offline","platform":"kick","channel":"c_7"}"#);
        assert!(look(&bare, &paints, &follow, &seen).paint.is_none());
        seen.note(Platform::Kick, "c_7", None, Some("kick_9"));
        assert!(look(&bare, &paints, &follow, &seen).paint.is_some());
        // the same login on twitch is a different streamer
        let tw = row_of(r#"{"type":"stream:offline","platform":"twitch","channel":"c_7"}"#);
        assert!(look(&tw, &paints, &follow, &seen).paint.is_none());
    }

    fn tabs() -> Vec<Channel> {
        vec![
            Channel::special(TabKind::Mentions, 10),
            Channel::new("x_7", Platform::Twitch, 50),
            Channel::new("ex_p5", Platform::Kick, 50),
        ]
    }

    #[test]
    fn a_tabbed_channel_keeps_its_own_row_and_a_stranger_goes_everywhere() {
        let ch = tabs();
        assert_eq!(targets(&ch, Platform::Twitch, "X_7"), [1]);
        assert_eq!(targets(&ch, Platform::Twitch, "c_7"), [1, 2]);
        assert_eq!(
            targets(&ch, Platform::Kick, "x_7"),
            [1, 2],
            "other platform"
        );
    }

    fn hist(raw: &[(&str, u64)]) -> Vec<(ChatLine, u64)> {
        raw.iter().map(|(r, at)| (chat_line(r), *at)).collect()
    }

    const NOW: u64 = 10_000;

    #[test]
    fn history_replays_switched_and_offline_under_15_min_never_online() {
        let mut app = crate::special::tests::app();
        app.events.set(Switch::Offline, true);
        crate::special::add(&mut app, TabKind::Mentions);
        let ev = |ty: &str, extra: &str| {
            format!(
                r##"{{"type":"follow:stream:{ty}","platform":"twitch","channel":"c_7","color":"#ff00aa","userId":"55"{extra}}}"##
            )
        };
        let h = hist(&[
            (&ev("online", r#","game":"Doom""#), (NOW - 60) * 1000),
            (
                &ev("update", r#","game":"B","prevGame":"A""#),
                (NOW - 600) * 1000,
            ),
            (&ev("offline", ""), (NOW - 100) * 1000),
            (
                &ev("update", r#","game":"Old","prevGame":"A""#),
                (NOW - 901) * 1000,
            ),
        ]);
        replay(&mut app, &h, NOW);
        for ch in &app.channels[1..] {
            let got: Vec<_> = ch
                .messages
                .iter()
                .map(|m| {
                    (
                        m.extra.ts,
                        m.note.as_ref().unwrap().what.clone(),
                        m.uid.clone(),
                    )
                })
                .collect();
            assert_eq!(
                got,
                [
                    (
                        NOW - 600,
                        "switched — B".to_string(),
                        Some("55".to_string())
                    ),
                    (
                        NOW - 100,
                        "went offline".to_string(),
                        Some("55".to_string())
                    ),
                ]
            );
            assert_eq!(ch.messages[0].color.as_deref(), Some("#ff00aa"));
            assert_eq!(ch.unread(), Unread::None);
            assert_eq!(ch.heat, 0.0);
        }
        // a reconnect resends it all: nothing doubles
        replay(&mut app, &h, NOW);
        assert_eq!(app.channels[1].messages.len(), 2);
        // and the mentions tab got nothing from here
        assert!(app.channels[0].messages.is_empty());
    }

    #[test]
    fn a_switch_hours_old_in_the_history_never_draws_at_arrival_time() {
        let mut app = crate::special::tests::app();
        let ev = r##"{"type":"follow:stream:update","platform":"kick","channel":"c_7","game":"Just Chatting","prevGame":"IRL"}"##;
        let at = |secs_ago: u64| (NOW - secs_ago) * 1000;
        // the day's last switch, hours old, and one inside the window: only the young one lands, at its own time
        let h = hist(&[(ev, at(9_000)), (ev, at(300))]);
        replay(&mut app, &h, NOW);
        for ch in &app.channels[1..] {
            let got: Vec<u64> = ch.messages.iter().map(|m| m.extra.ts).collect();
            assert_eq!(got, [NOW - 300]);
        }
    }

    #[test]
    fn a_followed_channel_with_a_tab_replays_only_there() {
        let mut app = crate::special::tests::app();
        app.events.set(Switch::Offline, true);
        let h = hist(&[(
            r#"{"type":"follow:stream:offline","platform":"twitch","channel":"x_7"}"#,
            (NOW - 5) * 1000,
        )]);
        replay(&mut app, &h, NOW);
        let lens: Vec<_> = app.channels.iter().map(|c| c.messages.len()).collect();
        assert_eq!(lens, [1, 0]);
    }

    #[test]
    fn a_followed_row_lands_in_every_room_tab_quietly() {
        let mut app = crate::special::tests::app();
        app.events.set(Switch::Offline, true);
        crate::special::add(&mut app, TabKind::Mentions);
        let l = chat_line(
            r##"{"type":"follow:stream:online","platform":"twitch","channel":"c_7","game":"Doom","color":"#ff00aa","userId":"55"}"##,
        );
        let out = crate::feed::route(&mut app, l, 0);
        assert!(out.is_empty());
        assert_eq!(
            app.status, None,
            "the rows are the news, nothing by the box"
        );
        for ch in app.channels.iter().filter(|c| c.kind == TabKind::Channel) {
            assert_eq!(ch.messages.len(), 1, "{}", ch.name);
            let m = &ch.messages[0];
            assert_eq!((m.user.as_str(), m.uid.as_deref()), ("c_7", Some("55")));
            assert_eq!((ch.unread(), ch.heat), (Unread::None, 0.0));
        }
        assert!(
            app.channels[0].messages.is_empty(),
            "never in the mentions tab"
        );
        // a channel with a tab: its follow twin is dropped, the room's own event lands
        let own = chat_line(
            r#"{"type":"stream:offline","platform":"twitch","channel":"x_7","userId":"9"}"#,
        );
        let out = crate::feed::route(&mut app, own, 1);
        assert_eq!(out.len(), 1);
        let twin =
            chat_line(r#"{"type":"follow:stream:offline","platform":"twitch","channel":"x_7"}"#);
        assert!(crate::feed::route(&mut app, twin, 2).is_empty());
        let x_7 = app.channels.iter().position(|c| c.name == "x_7").unwrap();
        assert_eq!(app.channels[x_7].messages.len(), 1);
    }

    const GDQ_FIRST_GAME: &str = r#"{"type":"follow:stream:update","platform":"twitch","channel":"gdq_7","game":"Super Metroid","title":"t","prevGame":"","prevTitle":""}"#;

    fn words(ch: &heatsync_core::Channel) -> Vec<String> {
        ch.messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| format!("{} {}", m.user, n.what)))
            .collect()
    }

    #[test]
    fn a_followed_first_game_switch_waits_for_its_twin_then_lands_in_every_room_tab() {
        let mut app = crate::special::tests::app();
        // the frame as the server sent it for a channel with no tab: no previous game, so it is held
        assert!(crate::feed::route(&mut app, chat_line(GDQ_FIRST_GAME), 1_000).is_empty());
        assert!(app.channels.iter().all(|c| c.messages.is_empty()), "held");
        assert!(!crate::feed::release_held(&mut app, 1_500), "not yet");
        assert!(
            crate::feed::release_held(&mut app, 3_100),
            "its wait ran out"
        );
        for ch in app.channels.iter().filter(|c| c.kind == TabKind::Channel) {
            assert_eq!(words(ch), ["gdq_7 switched — Super Metroid"], "{}", ch.name);
            assert_eq!((ch.unread(), ch.heat), (Unread::None, 0.0));
        }
        assert_eq!(
            app.status, None,
            "the rows are the news, nothing by the box"
        );
        // with the game-switch row off nothing lands, and nothing is left held
        let mut off = crate::special::tests::app();
        off.events.set(Switch::Game, false);
        crate::feed::route(&mut off, chat_line(GDQ_FIRST_GAME), 1_000);
        crate::feed::release_held(&mut off, 3_100);
        assert!(off.channels.iter().all(|c| c.messages.is_empty()));
        // a tab for the channel opened while it waited, with a heatsync login: the server sends the line to every
        // device, the one reading that channel's chat too, and it lands in every room tab
        let open_tab = |app: &mut crate::app::App| {
            crate::feed::route(app, chat_line(GDQ_FIRST_GAME), 1_000);
            app.channels
                .push(heatsync_core::Channel::new("gdq_7", Platform::Twitch, 50));
            app.emotes
                .push(heatsync_core::emote::EmoteSet::new().into());
            crate::feed::release_held(app, 3_100);
        };
        let mut tabbed = crate::special::tests::app();
        tabbed.hs = Some(crate::hsauth::testkit::client(
            &crate::hsauth::testkit::Fake::new(vec![]),
        ));
        open_tab(&mut tabbed);
        for ch in tabbed
            .channels
            .iter()
            .filter(|c| c.kind == TabKind::Channel)
        {
            assert_eq!(words(ch), ["gdq_7 switched — Super Metroid"], "{}", ch.name);
        }
        // with no login the poll's row lands, tab or not
        let mut bare = crate::special::tests::app();
        open_tab(&mut bare);
        assert!(bare
            .channels
            .iter()
            .any(|c| words(c) == ["gdq_7 switched — Super Metroid"]));
    }

    // heatsync sends a followed channel's line to every device, the one reading that channel's chat too: the room's
    // frame and the line are one change, one row in every room tab, whichever comes first; a switch back is news
    #[test]
    fn the_rooms_frame_and_the_follow_line_are_one_row_either_way_round_and_a_switch_back_shows() {
        let room = |g: &str, prev: &str| {
            format!(
                r#"{{"type":"stream:update","platform":"twitch","channel":"x_7","game":"{g}","prevGame":"{prev}"}}"#
            )
        };
        let line =
            |g: &str, prev: &str| room(g, prev).replace("stream:update", "follow:stream:update");
        let rows = |app: &crate::app::App| -> Vec<Vec<String>> {
            app.channels
                .iter()
                .filter(|c| c.kind == TabKind::Channel)
                .map(words)
                .collect()
        };
        for login in [false, true] {
            let mut app = crate::special::tests::app();
            if login {
                app.hs = Some(crate::hsauth::testkit::client(
                    &crate::hsauth::testkit::Fake::new(vec![]),
                ));
            }
            // before the server change: the room's frame alone
            crate::feed::take_line(&mut app, chat_line(&room("B", "A")), 1_000);
            // the room's frame first, then the line
            crate::feed::take_line(&mut app, chat_line(&line("B", "A")), 1_500);
            let one = vec!["x_7 switched — B".to_string()];
            assert_eq!(rows(&app), [one.clone(), one.clone()], "login {login}");
            // the line first, then the room's frame (with no previous game: held, then dropped as said)
            crate::feed::take_line(&mut app, chat_line(&line("C", "B")), 2_000);
            crate::feed::take_line(&mut app, chat_line(&room("C", "")), 2_100);
            crate::feed::release_held(&mut app, 9_000);
            crate::feed::take_line(&mut app, chat_line(&room("C", "B")), 9_500);
            let two = vec![one[0].clone(), "x_7 switched — C".to_string()];
            assert_eq!(rows(&app), [two.clone(), two.clone()], "login {login}");
            // and back to the game it left, inside the minute: news again
            crate::feed::take_line(&mut app, chat_line(&room("B", "C")), 10_000);
            crate::feed::take_line(&mut app, chat_line(&line("B", "C")), 10_100);
            let three = vec![two[0].clone(), two[1].clone(), one[0].clone()];
            assert_eq!(rows(&app), [three.clone(), three], "login {login}");
        }
    }

    const SPIKE_NEAR: &str =
        r#"{"type":"moment:spike","platform":"twitch","channel":"x_7","rate":24,"baseline":2.6}"#;

    #[test]
    fn a_hot_chat_callout_names_its_channel_and_lands_in_every_room_tab_once_per_ten_minutes() {
        let mut app = crate::special::tests::app();
        assert!(crate::feed::route(&mut app, chat_line(SPIKE_NEAR), 1_000).is_empty());
        for ch in app.channels.iter().filter(|c| c.kind == TabKind::Channel) {
            assert_eq!(
                words(ch),
                [" x_7 chat is exploding — 24 msgs/30s (usually ~3)"],
                "{}",
                ch.name
            );
            assert_eq!((ch.unread(), ch.heat), (Unread::None, 0.0));
        }
        // the same channel again inside ten minutes: the server's cooldown, kept
        crate::feed::route(&mut app, chat_line(SPIKE_NEAR), 599_000);
        assert_eq!(app.channels[0].messages.len(), 1);
        crate::feed::route(&mut app, chat_line(SPIKE_NEAR), 601_100);
        assert_eq!(app.channels[0].messages.len(), 2);
        // a channel with no tab: nobody's news
        let mut other = crate::special::tests::app();
        let stranger = SPIKE_NEAR.replace("x_7", "zz_9");
        crate::feed::route(&mut other, chat_line(&stranger), 1_000);
        assert!(other.channels.iter().all(|c| c.messages.is_empty()));
        // the switch off (the account's inlineNotifs moment): nothing, and the slot is not spent
        let mut quiet = crate::special::tests::app();
        quiet.events.set(Switch::Spike, false);
        crate::feed::route(&mut quiet, chat_line(SPIKE_NEAR), 1_000);
        assert!(quiet.channels.iter().all(|c| c.messages.is_empty()));
        quiet.events.set(Switch::Spike, true);
        crate::feed::route(&mut quiet, chat_line(SPIKE_NEAR), 2_000);
        assert_eq!(quiet.channels[0].messages.len(), 1);
    }

    #[test]
    fn chat_teaches_seen_the_colour_and_the_id() {
        let mut app = crate::special::tests::app();
        let chat = chat_line(
            r##"{"type":"irc:message","channel":"x_7","message":{"type":"privmsg","username":"C_7","content":"hi","color":"#123456","userId":"42"}}"##,
        );
        crate::feed::deliver(&mut app, chat, 0);
        assert_eq!(app.seen.color(Platform::Twitch, "c_7"), Some("#123456"));
        assert_eq!(app.seen.uid(Platform::Twitch, "c_7"), Some("42"));
        // a stream row never teaches it anything
        let row = chat_line(
            r##"{"type":"stream:offline","platform":"twitch","channel":"x_7","color":"#ffffff"}"##,
        );
        crate::feed::deliver(&mut app, row, 1);
        assert_eq!(app.seen.color(Platform::Twitch, "x_7"), None);
    }

    #[test]
    fn the_start_row_needs_history_that_reaches_it_and_lands_once() {
        let mut ch = Channel::new("c_7", Platform::Twitch, 50);
        let mut chat = |t: u64| {
            let mut m = went_live("x", 0, "");
            m.note = None;
            m.id = None;
            m.user = "u".into();
            m.text = "hi".into();
            m.extra.ts = t;
            ch.system(m);
        };
        chat(5_000);
        chat(6_000);
        // history starts after the stream did: not reached
        assert!(!start_row(&mut ch, "C_7", 5_000, 4_000, "Doom", NOW));
        // unknown history time / a start in the future: no
        assert!(!start_row(&mut ch, "C_7", 0, 4_000, "Doom", NOW));
        assert!(!start_row(&mut ch, "C_7", 5_000, NOW + 1, "Doom", NOW));
        assert_eq!(ch.messages.len(), 2);
        assert!(start_row(&mut ch, "C_7", 5_000, 5_500, "Doom", NOW));
        assert!(
            !start_row(&mut ch, "C_7", 5_000, 5_500, "Doom", NOW),
            "once"
        );
        let order: Vec<_> = ch.messages.iter().map(|m| m.extra.ts).collect();
        assert_eq!(order, [5_000, 5_500, 6_000]);
        let m = &ch.messages[1];
        assert_eq!(m.id.as_deref(), Some("went-live:c_7:5500"));
        assert_eq!(m.note.as_ref().unwrap().what, "went live — Doom");
        assert_eq!((ch.unread(), ch.heat), (Unread::None, 0.0));
    }

    #[test]
    fn a_live_went_live_row_already_there_blocks_the_start_row() {
        let mut ch = Channel::new("c_7", Platform::Twitch, 50);
        ch.system(went_live("c_7", 5_100, "Doom"));
        let mut other_id = went_live("c_7", 5_100, "Doom");
        other_id.id = None;
        ch.system(other_id);
        assert!(!start_row(&mut ch, "c_7", 4_000, 5_000, "Doom", NOW));
    }

    #[test]
    fn seen_remembers_and_is_bounded() {
        let mut s = Seen::default();
        s.note(Platform::Twitch, "C_7", Some("#111111"), Some("5"));
        s.note(Platform::Twitch, "c_7", None, None);
        s.note(Platform::Twitch, "c_7", Some("#222222"), None);
        assert_eq!(s.color(Platform::Twitch, "C_7"), Some("#222222"));
        assert_eq!(s.uid(Platform::Twitch, "c_7"), Some("5"));
        assert_eq!(s.color(Platform::Kick, "c_7"), None);
        for i in 0..SEEN_CAP + 10 {
            s.note(Platform::Kick, &format!("u{i}"), Some("#333333"), None);
        }
        assert!(s.map.len() <= SEEN_CAP);
    }
}
