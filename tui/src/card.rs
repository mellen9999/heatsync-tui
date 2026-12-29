//! who is this (desktop: app/card.rs): `c` on the line under the message cursor opens that
//! person's card over the chat: name, badges, how old their account is, how long they have
//! followed this channel, what the archive has seen of them, and their last lines in this tab.
//! the facts come from `POST /api/card` (asked once, anonymous, on a thread); a name that has no
//! heatsync account says so, a failed ask shows a dash and the lines still show. esc / q / c go
//! back to the cursor.

use std::sync::mpsc::{channel, Receiver};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::{iso, Badge, Channel, Message, Platform};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::{json, Value};

use crate::app::{App, InputMode};
use crate::palette;

/// recent lines kept for the card.
const RECENT: usize = 6;

/// what `/api/card` said, as rows of (label, value), the order the desktop shows them in.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Info {
    /// false = no heatsync account behind this name.
    pub(crate) registered: bool,
    /// their heatsync user id, when a real account (the id notes hang off).
    pub(crate) profile_id: Option<String>,
    pub(crate) rows: Vec<(&'static str, String)>,
    /// the channels the profile names, by platform: where their own page is (`followlink`).
    pub(crate) pages: Vec<(Platform, String)>,
}

pub(crate) enum Load {
    Asking,
    Got(Info),
    Failed,
}

/// what a card's thread sends back: the facts, or the pronouns (asked apart, so a slow one never holds the other).
pub(crate) enum Got {
    Info(Option<Info>),
    Pronouns(Option<Box<str>>),
}

pub(crate) struct Card {
    pub(crate) platform: Platform,
    pub(crate) user: String,
    /// the colour their chat line carried and their heatsync id: what the name is drawn from (`name_look`).
    pub(crate) color: Option<String>,
    pub(crate) uid: Option<String>,
    pub(crate) badges: Vec<Badge>,
    /// when their heatsync plus began (unix seconds), while it is active: the card names the mark and how long.
    pub(crate) plus: Option<i64>,
    /// their last lines in this tab, oldest first.
    pub(crate) recent: Vec<String>,
    /// the log link of the line the card was opened from, when it has one.
    pub(crate) link: Option<String>,
    /// the room their line was said in: where a mod key on the card acts (none = this tab's own).
    pub(crate) room: Option<(Platform, String)>,
    pub(crate) load: Load,
    /// your private note on them (`/note`).
    pub(crate) note: Option<String>,
    /// what they set on pronoundb (twitch only), once known.
    pub(crate) pronouns: Option<Box<str>>,
    /// their whole log, while it is open over the card (`h`).
    pub(crate) log: Option<crate::userlog::Log>,
    /// a report of this person that is being put together (`r`).
    pub(crate) report: Option<report::Report>,
    /// the report was asked for from the cursor (`!`) before the card had loaded: it starts when the
    /// answer says whether they have an account to report.
    report_when_loaded: bool,
    /// the mode the card came from, and goes back to.
    back: InputMode,
    rx: Receiver<Got>,
}

fn word(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

/// "4y 3mo", "2mo 5d", "3d", "5h", "just now" — `then` / `now` in unix seconds.
pub(crate) fn ago(now: i64, then: i64) -> String {
    let secs = (now - then).max(0);
    let days = secs / 86_400;
    let (y, rest) = (days / 365, days % 365);
    // the last five days of a year are still eleven months, never a twelfth
    let (mo, d) = ((rest / 30).min(11), rest % 30);
    let n = |v: i64| v.to_string();
    match (y, mo, d) {
        (0, 0, 0) => match secs / 3600 {
            0 => tr("card.ago_now").into(),
            h => trf("card.ago_h", &[("n", &n(h))]),
        },
        (0, 0, d) => trf("card.ago_d", &[("d", &n(d))]),
        (0, mo, d) if mo < 6 && d > 0 => trf("card.ago_mo_d", &[("mo", &n(mo)), ("d", &n(d))]),
        (0, mo, _) => trf("card.ago_mo", &[("mo", &n(mo))]),
        (y, 0, _) => trf("card.ago_y", &[("y", &n(y))]),
        (y, mo, _) => trf("card.ago_y_mo", &[("y", &n(y)), ("mo", &n(mo))]),
    }
}

fn count(n: u64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}m", n as f64 / 1e6),
        n if n >= 10_000 => format!("{}k", n / 1000),
        n if n >= 1000 => format!("{:.1}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

fn num(v: &Value, path: &str) -> u64 {
    v.pointer(path)
        .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0) as u64)))
        .unwrap_or(0)
}

fn text<'a>(v: &'a Value, path: &str) -> Option<&'a str> {
    v.pointer(path)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn flag(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool) == Some(true)
}

/// the earliest of several iso dates.
fn earliest(v: &Value, paths: &[&str]) -> Option<i64> {
    paths
        .iter()
        .filter_map(|p| text(v, p))
        .filter_map(iso::parse)
        .min()
}

/// `/api/card`'s answer as rows. every part may be missing and then shows nothing; "not
/// following" is only ever said when the server said so. `now` is unix seconds.
pub(crate) fn parse(v: &Value, now: i64) -> Info {
    let mut rows: Vec<(&'static str, String)> = Vec::new();
    let profile = v.get("profile").filter(|p| p.is_object());
    let anonymous = profile.is_some_and(|p| flag(p, "is_anonymous"));
    let real = profile.filter(|_| !anonymous);
    if let Some(p) = real {
        // the oldest account across platforms
        let born = ["/twitch_created_at", "/kick_created_at"]
            .iter()
            .filter_map(|k| text(p, k))
            .filter_map(iso::parse)
            .min();
        if let Some(b) = born {
            rows.push(("age", ago(now, b)));
        }
        match text(p, "/twitch_broadcaster_type") {
            Some("partner") => rows.push(("type", tr("card.type_partner").into())),
            Some("affiliate") => rows.push(("type", tr("card.type_affiliate").into())),
            _ => match text(p, "/role") {
                Some("admin") => rows.push(("type", tr("card.type_admin").into())),
                Some("staff") => rows.push(("type", tr("card.type_staff").into())),
                _ => {}
            },
        }
        for (label, n) in [
            ("heat", num(p, "/stats/user_heat")),
            (
                "posts",
                num(p, "/stats/op_count") + num(p, "/stats/mop_count") + num(p, "/stats/re_count"),
            ),
            (
                "followers",
                [
                    num(p, "/stats/followers"),
                    num(p, "/twitch_followers"),
                    num(p, "/kick_followers"),
                ]
                .into_iter()
                .max()
                .unwrap_or(0),
            ),
            (
                "following",
                [
                    num(p, "/stats/following"),
                    num(p, "/twitch_following_count"),
                    num(p, "/kick_following_count"),
                ]
                .into_iter()
                .max()
                .unwrap_or(0),
            ),
        ] {
            if n > 0 {
                rows.push((label, count(n)));
            }
        }
        if let Some(r) = p.get("relationship").filter(|r| r.is_object()) {
            let follows_you = flag(r, "followsYou") || flag(r, "profileFollowsViewerOnTwitch");
            let you_follow =
                flag(r, "isFollowing") || flag(r, "followsOnTwitch") || flag(r, "followsOnKick");
            let since = |a: &[&str]| {
                earliest(r, a)
                    .map(|t| format!(" {}", ago(now, t)))
                    .unwrap_or_default()
            };
            if follows_you && you_follow {
                let s = since(&["/followsYouSince", "/followedAt"]);
                rows.push(("rel", trf("card.mutual", &[("since", &s)])));
            } else if you_follow {
                let s = since(&[
                    "/followedAt",
                    "/followsOnTwitchSince",
                    "/followsOnKickSince",
                ]);
                rows.push(("you", trf("card.follow", &[("since", &s)])));
            } else if follows_you {
                let s = since(&["/followsYouSince", "/profileFollowsViewerOnTwitchSince"]);
                rows.push(("they", trf("card.follow_you", &[("since", &s)])));
            }
            if flag(r, "subscribesToYou") || flag(r, "profileSubbedToViewerOnTwitch") {
                let s = since(&["/subscribesToYouSince", "/profileTwitchSubSince"]);
                rows.push(("they", trf("card.sub_to_you", &[("since", &s)])));
            }
        }
    }
    // this channel's followage: only a real answer counts
    if let Some(f) = v
        .get("followage")
        .filter(|f| f.is_object() && f.get("degraded").and_then(Value::as_bool) != Some(true))
    {
        match text(f, "/followedAt").and_then(iso::parse) {
            Some(t) => rows.push(("ch_follow", ago(now, t))),
            None => rows.push(("ch_follow", tr("card.no").into())),
        }
    }
    let seen = num(v, "/corpus/messages");
    if seen > 0 {
        let since = text(v, "/corpus/firstDay").and_then(|d| iso::parse(&format!("{d}T00:00:00Z")));
        rows.push((
            "seen",
            match since {
                Some(t) => trf(
                    "card.seen_over",
                    &[("n", &count(seen)), ("ago", &ago(now, t))],
                ),
                None => trf("card.seen", &[("n", &count(seen))]),
            },
        ));
    }
    // the platforms they are on, in the card's order: their own pages, where to follow or subscribe
    let pages: Vec<(Platform, String)> = real
        .map(|p| {
            let id = |k: &str| text(p, &format!("/display_identity/{k}"));
            [
                (
                    Platform::Twitch,
                    id("twitch").or_else(|| text(p, "/twitch_username")),
                ),
                (
                    Platform::Kick,
                    id("kick").or_else(|| text(p, "/kick_username")),
                ),
                (
                    Platform::Youtube,
                    text(p, "/youtube_channel_id")
                        .or_else(|| id("youtube"))
                        .or_else(|| text(p, "/youtube_username")),
                ),
            ]
            .into_iter()
            .filter_map(|(pl, n)| Some((pl, n?.to_string())))
            .filter(|(pl, n)| heatsync_core::followlink::page(*pl, n).is_some())
            .collect()
        })
        .unwrap_or_default();
    Info {
        registered: real.is_some(),
        profile_id: real
            .and_then(|p| text(p, "/id"))
            .filter(|id| heatsync_core::notes::server_id(id))
            .map(str::to_string),
        rows,
        pages,
    }
}

impl Card {
    /// where to follow or subscribe to them: a plain link to their own page on each platform the card
    /// knows them on, the profile's channel first, else the name the card was opened on (a twitch or kick
    /// chatter has a channel there; a youtube chatter's name is not a channel).
    fn follow_pages(&self) -> Vec<(Platform, String)> {
        let known = match &self.load {
            Load::Got(i) => i.pages.as_slice(),
            _ => &[],
        };
        [Platform::Twitch, Platform::Kick, Platform::Youtube]
            .into_iter()
            .filter_map(|p| {
                let name = known.iter().find(|(q, _)| *q == p).map(|(_, n)| n.clone());
                let own = (p == self.platform && p != Platform::Youtube).then(|| self.user.clone());
                let name = name.or(own)?;
                heatsync_core::followlink::page(p, &name).map(|_| (p, name))
            })
            .collect()
    }
}

/// their last lines in this tab (plain chat only), oldest first, at most [`RECENT`].
pub(crate) fn recent(ch: &Channel, platform: Platform, user: &str) -> Vec<String> {
    let mut v: Vec<String> = ch
        .messages
        .iter()
        .rev()
        .filter(|m| m.platform == platform && m.user.eq_ignore_ascii_case(user))
        .filter(|m| m.note.is_none() && m.gone.is_none() && !m.text.is_empty())
        .take(RECENT)
        .map(|m| m.text.clone())
        .collect();
    v.reverse();
    v
}

const MAX_SETS: usize = 3;
const MAX_WORD: usize = 12;

/// heatsync's own proxy for pronoundb: a twitch id never reaches a third party.
fn pronouns_url(uid: u64) -> String {
    format!(
        "{}/api/pronouns?platform=twitch&ids={uid}",
        crate::http::BASE
    )
}

/// `{"pronouns": {"<uid>": ["he", "they"]}, "degraded": false}` → `he/they`. the answer is
/// hostile: only short plain words are kept, at most three. none set, or the proxy could not
/// find out (`degraded` true or missing), shows nothing — never a guess.
pub(crate) fn pronouns_of(v: &Value, uid: u64) -> Option<Box<str>> {
    if v.get("degraded").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    let words: Vec<String> = v
        .get("pronouns")?
        .get(uid.to_string())?
        .as_array()?
        .iter()
        .take(MAX_SETS)
        .filter_map(Value::as_str)
        .filter(|w| (1..=MAX_WORD).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(str::to_ascii_lowercase)
        .collect();
    (!words.is_empty()).then(|| words.join("/").into())
}

/// the card's questions, each on its own thread: twitch also names the channel (followage is per
/// channel) and asks for pronouns by the sender's twitch id.
fn ask(platform: Platform, user: String, room: Option<String>, uid: Option<u64>) -> Receiver<Got> {
    let (tx, rx) = channel();
    // tests never reach the network: the sender is dropped, the answer never comes
    if cfg!(test) {
        return rx;
    }
    if let Some(uid) = uid.filter(|_| platform == Platform::Twitch) {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let v: Option<Value> = crate::http::agent()
                .get(&pronouns_url(uid))
                .call()
                .ok()
                .and_then(|mut r| r.body_mut().read_json().ok());
            let _ = tx.send(Got::Pronouns(v.and_then(|v| pronouns_of(&v, uid))));
        });
    }
    std::thread::spawn(move || {
        let mut body = json!({ "platform": word(platform), "login": user });
        if let Some(c) = room.filter(|_| platform == Platform::Twitch) {
            body["channel"] = json!(c);
        }
        let v: Option<Value> = crate::http::agent()
            .post(&format!("{}/api/card", crate::http::BASE))
            .send_json(&body)
            .ok()
            .and_then(|mut r| r.body_mut().read_json().ok());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let _ = tx.send(Got::Info(v.map(|v| parse(&v, now))));
    });
    rx
}

/// `--mock` never leaves the machine: a made-up card, answered at once.
fn mock_ask(_: Platform, _: String, _: Option<String>, _: Option<u64>) -> Receiver<Got> {
    let (tx, rx) = channel();
    let v = json!({"profile": {
        "twitch_created_at": "2019-03-01T00:00:00Z",
        "twitch_broadcaster_type": "affiliate",
        "stats": {"user_heat": 1200, "followers": 340},
    }});
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let _ = tx.send(Got::Info(Some(parse(&v, now))));
    let _ = tx.send(Got::Pronouns(Some("they/them".into())));
    rx
}

/// how a card's questions are asked: over the network, or for the demo, not at all.
fn asker(app: &App) -> fn(Platform, String, Option<String>, Option<u64>) -> Receiver<Got> {
    if matches!(app.feed, crate::app::Feed::Mock(_)) {
        mock_ask
    } else {
        ask
    }
}

/// `c` in the message cursor: open the card of whoever said the line.
pub(crate) fn open(app: &mut App) {
    let start = asker(app);
    open_with(app, start);
}

/// `!` on a chat line, or its menu's report row: the card of whoever said it opens and goes straight into the
/// card's own report (reason, note, y), the one `r` begins, once the card knows their account.
pub(crate) fn report_person(app: &mut App) {
    let start = asker(app);
    report_person_with(app, start);
}

pub(crate) fn report_person_with(
    app: &mut App,
    start: impl FnOnce(Platform, String, Option<String>, Option<u64>) -> Receiver<Got>,
) {
    // the demo calls nothing out: say so before a card opens just to say it (a report needs no login)
    if !crate::talk::live(app) {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    open_with(app, start);
    if let Some(c) = app.card.as_mut() {
        c.report_when_loaded = true;
    }
}

/// `/user <name>`: the card of a person by name, on this tab's platform (what a line of theirs says
/// about their badges and id is used when this tab has one).
pub(crate) fn open_named(app: &mut App, name: &str) {
    let platform = app
        .channels
        .get(app.focus)
        .map(|ch| ch.subs().next().map_or(ch.platform, |(p, _)| p));
    if let Some(p) = platform {
        open_named_on(app, p, name);
    }
}

/// the card of a person on a given platform (a click on a name in a merged tab knows theirs).
pub(crate) fn open_named_on(app: &mut App, platform: Platform, name: &str) {
    let start = asker(app);
    open_named_with(app, platform, name, start);
}

pub(crate) fn open_named_with(
    app: &mut App,
    platform: Platform,
    name: &str,
    start: impl FnOnce(Platform, String, Option<String>, Option<u64>) -> Receiver<Got>,
) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let name = name.trim().trim_start_matches('@');
    let seen = ch
        .messages
        .iter()
        .rev()
        .find(|m| m.platform == platform && m.user.eq_ignore_ascii_case(name));
    let user = seen.map_or_else(|| name.to_string(), |m| m.user.clone());
    let room = ch
        .subs()
        .find(|(p, _)| *p == platform)
        .map(|(_, n)| n.to_string());
    // pronoundb knows twitch ids only, and nothing is asked when the account's pronouns switch is off
    let uid = seen
        .and_then(|m| m.uid.as_deref())
        .and_then(|u| u.parse::<u64>().ok())
        .filter(|_| platform == Platform::Twitch && app.show.pronouns);
    let card = Card {
        link: None,
        room: ch
            .subs()
            .find(|(p, _)| *p == platform)
            .map(|(p, n)| (p, n.to_string())),
        platform,
        color: seen.and_then(|m| m.color.clone()),
        uid: seen.and_then(|m| m.uid.clone()),
        badges: seen.map(|m| m.badges.clone()).unwrap_or_default(),
        plus: seen.and_then(|m| plus_of(app, m)),
        recent: recent(ch, platform, &user),
        load: Load::Asking,
        note: Some(app.notes.text(platform, &user).to_string()).filter(|t| !t.is_empty()),
        pronouns: None,
        log: None,
        report: None,
        report_when_loaded: false,
        back: app.mode,
        rx: start(platform, user.clone(), room, uid),
        user,
    };
    app.card = Some(card);
    app.mode = InputMode::Card;
    app.status = None;
}

pub(crate) fn open_with(
    app: &mut App,
    start: impl FnOnce(Platform, String, Option<String>, Option<u64>) -> Receiver<Got>,
) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let Some(m) = crate::input::cursor_line(app) else {
        return;
    };
    if m.user.is_empty() {
        return;
    }
    let room = ch
        .subs()
        .find(|(p, _)| *p == m.platform)
        .map(|(_, n)| n.to_string());
    let (platform, user) = (m.platform, m.user.clone());
    let link = crate::copyto::line_link(app);
    // pronoundb knows twitch ids only, and nothing is asked when the account's pronouns switch is off
    let uid = m
        .uid
        .as_deref()
        .and_then(|u| u.parse::<u64>().ok())
        .filter(|_| m.platform == Platform::Twitch && app.show.pronouns);
    let card = Card {
        link,
        room: crate::input::row_room(ch, m),
        platform,
        color: m.color.clone(),
        uid: m.uid.clone(),
        badges: m.badges.clone(),
        plus: plus_of(app, m),
        recent: recent(ch, platform, &user),
        load: Load::Asking,
        note: Some(app.notes.text(platform, &user).to_string()).filter(|t| !t.is_empty()),
        pronouns: None,
        log: None,
        report: None,
        report_when_loaded: false,
        back: app.mode,
        rx: start(platform, user.clone(), room, uid),
        user,
    };
    app.card = Some(card);
    app.mode = InputMode::Card;
    app.status = None;
}

/// merge a finished ask.
pub(crate) fn pump(app: &mut App) {
    let mut answered = false;
    let pronouns = app.show.pronouns;
    if let Some(c) = &mut app.card {
        while let Ok(got) = c.rx.try_recv() {
            match got {
                Got::Info(i) => {
                    c.load = i.map_or(Load::Failed, Load::Got);
                    answered = true;
                }
                Got::Pronouns(p) => c.pronouns = p.filter(|_| pronouns),
            }
        }
    }
    if let Some(l) = app.card.as_mut().and_then(|c| c.log.as_mut()) {
        l.pump();
    }
    // a report asked for from the cursor begins now that the card knows who they are
    if answered
        && app
            .card
            .as_mut()
            .is_some_and(|c| std::mem::take(&mut c.report_when_loaded))
    {
        report::start(app);
    }
    // a person with a heatsync account has a note on the account too: ask for it
    if let Some(c) = app.card.as_ref().filter(|_| answered) {
        crate::notes::card_answered(app, c.platform, &c.user);
    }
}

/// keys while the card is up.
pub(crate) fn key(app: &mut App, k: crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    if crate::input::ban_reason_key(app, k.code) {
        return;
    }
    if k.code != KeyCode::Char('X') {
        crate::input::withdraw_ban(app);
    }
    // a report is being put together: its keys, until it is sent or stopped
    if app.card.as_ref().is_some_and(|c| c.report.is_some()) {
        report::key(app, k);
        return;
    }
    // their log is open over the card: its keys, until it says go back
    if let Some(c) = app.card.as_mut().filter(|c| c.log.is_some()) {
        if c.log.as_mut().is_some_and(|l| l.key(k)) {
            c.log = None;
        }
        return;
    }
    match k.code {
        KeyCode::Char('h') => {
            let start: crate::userlog::Start = if matches!(app.feed, crate::app::Feed::Mock(_)) {
                crate::userlog::mock_ask
            } else {
                crate::userlog::ask
            };
            if let Some(c) = &mut app.card {
                c.log = Some(crate::userlog::Log::open(c.platform, &c.user, start));
            }
        }
        KeyCode::Esc | KeyCode::Char('q' | 'c') => {
            app.mode = app.card.take().map_or(InputMode::Cursor, |c| c.back);
        }
        KeyCode::Char('r') => report::start(app),
        KeyCode::Char('y') => crate::copyto::put_card_name(app),
        KeyCode::Char('l') => crate::copyto::put_card_link(app),
        KeyCode::Char('C') => crate::panel::card_clip(app),
        KeyCode::Char('s') => {
            let page = app
                .card
                .as_ref()
                .and_then(|c| crate::copyto::chatter_page(c.platform, &c.user));
            match page {
                Some(url) => crate::input::open_link(app, &url),
                None => app.status = Some(tr("card.no_stats").into()),
            }
        }
        code => {
            // the same keys as on the line: mute, block, whisper, timeout, ban
            let Some(c) = &app.card else { return };
            let who = crate::input::Who {
                platform: c.platform,
                user: c.user.clone(),
                room: c.room.clone(),
            };
            crate::input::person_key(app, code, &who);
        }
    }
}

fn label(key: &str) -> &'static str {
    match key {
        "age" => tr("card.row_age"),
        "type" => tr("card.row_type"),
        "heat" => tr("card.row_heat"),
        "posts" => tr("card.row_posts"),
        "followers" => tr("card.row_followers"),
        "following" => tr("card.row_following"),
        "rel" => tr("card.row_rel"),
        "you" => tr("card.row_you"),
        "they" => tr("card.row_they"),
        "ch_follow" => tr("card.row_ch_follow"),
        "seen" => tr("card.row_seen"),
        "note" => tr("card.row_note"),
        _ => "",
    }
}

/// when this line's sender began their heatsync plus, if the look held for them says it is active.
fn plus_of(app: &App, m: &Message) -> Option<i64> {
    app.paints
        .look_for(m.uid.as_deref(), &m.user, m.color.is_some())?
        .plus
}

/// the card's plus line: the mark in its step's colour, the name, and how long they have been subbed.
fn plus_line(since: i64, now: i64) -> Line<'static> {
    let months = heatsync_core::plustenure::months(since, now);
    Line::from(vec![
        Span::raw(" "),
        Span::styled("H", palette::plus_mark(months)),
        Span::styled(format!(" heatsync plus {}", ago(now, since)), palette::TEXT),
    ])
}

/// their look as a chat row draws it: the paint and picked colour heatsync holds, minus a paint that is
/// hidden here or 7tv's with 7tv off (the one rule of the rows, `paintoff::unpainted`).
pub(crate) fn name_look<'a>(
    app: &'a App,
    c: &Card,
) -> Option<std::borrow::Cow<'a, crate::paints::UserLook>> {
    let look = app
        .paints
        .look_for(c.uid.as_deref(), &c.user, c.color.is_some());
    let hide = crate::paintoff::is_hidden(app, c.uid.as_deref());
    crate::paintoff::unpainted(look, hide, !app.show.seventv)
}

/// what a failed ask shows in place of the facts.
const FAILED: &str = "—";

/// a fact's value: the follow / sub rows and a staff type in their tone (the ext's sheet tones), every other
/// value (ages, dates, counts, the pending line) white like the ext's card, a failed ask red.
fn value_style(k: &str, v: &str) -> Style {
    match k {
        "rel" => palette::WARN,
        "you" => Style::new().fg(Color::Cyan),
        "they" => Style::new().fg(Color::Magenta),
        "type" if v == tr("card.type_partner") || v == tr("card.type_admin") => {
            Style::new().fg(Color::Magenta)
        }
        "type" => palette::WARN,
        "" if v == FAILED => palette::OVER,
        _ => palette::TEXT,
    }
}

/// the card as lines, `width` columns wide; `look` is the person's name look (`name_look`).
pub(crate) fn lines(
    c: &Card,
    width: u16,
    look: Option<&crate::paints::UserLook>,
) -> Vec<Line<'static>> {
    let w = usize::from(width).saturating_sub(2).max(8);
    // the name as a chat row draws it: their colour, or their paint across it (one rule, `layout::name_parts`)
    let colour = crate::layout::name_color(c.platform, &c.user, c.color.as_deref(), look);
    let paint = look.and_then(|l| l.paint.as_ref());
    let mut head = vec![Span::raw(" ")];
    head.extend(
        crate::layout::name_parts(&c.user, colour, paint, false)
            .into_iter()
            .map(|(mut sp, _)| {
                sp.style = sp.style.add_modifier(Modifier::UNDERLINED);
                sp
            }),
    );
    head.push(Span::styled(
        format!("  {}", word(c.platform)),
        palette::platform(c.platform).add_modifier(Modifier::BOLD),
    ));
    if let Some(p) = c.pronouns.as_deref() {
        head.push(Span::styled(format!("  {p}"), palette::TEXT));
    }
    let mut out = vec![Line::from(head)];
    if !c.badges.is_empty() {
        let mut s = vec![Span::raw(" ")];
        s.extend(c.badges.iter().map(|&b| crate::layout::badge_span(b)));
        out.push(Line::from(s));
    }
    if let Some(since) = c.plus {
        out.push(plus_line(since, crate::clock::now_secs() as i64));
    }
    out.push(Line::raw(""));
    let mut fact = |k: &str, v: String| {
        out.push(Line::from(vec![
            Span::styled(format!(" {:<11}", label(k)), palette::TEXT),
            Span::styled(v.clone(), value_style(k, &v)),
        ]));
    };
    match &c.load {
        Load::Asking => fact("", tr("card.looking_up").into()),
        Load::Failed => fact("", FAILED.into()),
        Load::Got(i) => {
            if !i.registered {
                fact("", tr("card.not_registered").into());
            }
            for (k, v) in &i.rows {
                fact(k, v.clone());
            }
        }
    }
    if let Some(n) = &c.note {
        let cut: String = n.chars().take(w.saturating_sub(12)).collect();
        let more = if cut.chars().count() < n.chars().count() {
            "…"
        } else {
            ""
        };
        out.push(Line::from(vec![
            Span::styled(format!(" {:<11}", label("note")), palette::TEXT),
            Span::styled(format!("{cut}{more}"), palette::TEXT),
        ]));
    }
    for (p, name) in c.follow_pages() {
        let Some(url) = heatsync_core::followlink::page(p, &name) else {
            continue;
        };
        out.push(Line::from(vec![
            Span::styled(
                format!(" {}: ", heatsync_core::followlink::label(p)),
                palette::TEXT,
            ),
            Span::styled(
                url,
                crate::linkstyle::style(Style::new(), false, crate::zebra::console_now()),
            ),
        ]));
    }
    if c.report.is_some() {
        let at = 1.min(out.len());
        out.splice(at..at, report::lines(c, w));
    }
    if !c.recent.is_empty() {
        out.push(Line::raw(""));
        out.push(Line::styled(
            format!(" {}", tr("card.recent")),
            palette::TEXT,
        ));
        for t in &c.recent {
            let t: String = t.chars().take(w).collect();
            out.push(Line::from(vec![
                Span::raw(" "),
                Span::styled(t, palette::TEXT),
            ]));
        }
    }
    out
}

mod report;

#[cfg(test)]
mod tests;
