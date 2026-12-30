//! went-live and switched-to rows for the channels you follow, with no heatsync account. heatsync's server sends
//! those rows over the socket to a signed-in account only; here the same news is read where it starts, and told
//! to the same code the server's frames go through (`feed::take_line`), so the tabs it lands in, the 2s wait
//! for a first game, the event switches in settings and the drawing are shared, not copied.
//!
//! the channels you have a tab open for are read too (twitch and kick), followed or not: a room's own frames only
//! come when heatsync's server has someone it can ask about that channel, so the tab would sit silent while the
//! channel went live and switched. they ride the same read (live-status names the game of each), told as the same
//! frames, and what the room already said is not said twice (`streamev`: the game each channel was last told).
//!
//! one source at a time, the best this machine has:
//!   a heatsync login            the account's own live list (`/api/cli/live/following`, one call a round): the server's
//!                               frames are the fast way, the list a second way to hear the same news
//!   a twitch login that may     twitch's own list of the live channels it follows (helix, `user:read:follows`):
//!   read follows                went live, switched to, went offline, for every follow
//!   follows kept on this        heatsync's public live-status for those names (no login): went live and went
//!   machine (`localfollow`)     offline, twitch and kick. a newer server names the game each is playing, and the
//!                               went-live row shows it (and a change of it is a "switched to"); an older one names none
//! a twitch login without the follows permission says nothing and falls to the third source: a fresh `login twitch`
//! asks for the permission from the start, and the feed tab's I import still gives it to an older login.
//!
//! about every 90s (every 30s for twitch's own list, which is the only source that hears a go-live without a server
//! to tell it) and once soon after start, one request in flight, on its own thread; the screen only ever
//! reads a channel. a read that fails (429, 5xx, no answer) is waited out for longer each time and changes
//! nothing; the first good read only starts the book (whoever is live already is not news). nothing is written to
//! disk and nothing here prints or logs a token.
//!
//! twitch's own list holds live streams only, so a category set before going live (a switch heatsync's server tells a
//! signed-in account the moment the streamer makes it) is read apart, from every followed channel's own page (Get
//! Followed Channels, then Get Channel Information a hundred at a time), about every 30s.

use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::events::Switch;
use heatsync_core::livedots::askable;
use heatsync_core::localfollows::Follows;
use heatsync_core::streampoll::{self, Change, Games, Live, Tracker, MAX_FOLLOWS};
use heatsync_core::Platform;

use crate::app::{App, Feed};
use crate::grant::{agent, Check, Source};
use crate::{clock, http, picker};

const EVERY: Duration = Duration::from_secs(90);
/// twitch's own list is read this often: a go-live is heard that late at most.
const FAST: Duration = Duration::from_secs(30);
/// every followed channel's category is read this often.
const GAMES: Duration = Duration::from_secs(30);
/// who is followed is read again this often.
const FOLLOWS_AGE: Duration = Duration::from_secs(600);
const SOON: Duration = Duration::from_secs(3);
/// the longest a failing read waits before it tries again.
const CAP: Duration = Duration::from_secs(15 * 60);
/// pages of 100 live follows (twitch lets nobody follow more than 2000, so this is every page there can be).
const PAGES: usize = 25;
const MAX_BODY: u64 = 1 << 20;
/// the most characters of a game kept (the same cap the helix read keeps).
const GAME_MAX: usize = 200;
/// how long twitch's own look at the login (its permissions) is trusted before it is asked again.
const LOOK_AGE: Duration = Duration::from_secs(30 * 60);

type Ask = Arc<dyn Fn(&[String], &[String]) -> Option<http::LiveStatus> + Send + Sync>;

/// where the answers come from. the tests point it at this machine.
#[derive(Clone)]
pub(crate) struct Ends {
    helix: String,
    status: Ask,
    every: Duration,
    /// twitch's own list (None: the same as `every`)
    fast: Duration,
    /// every followed channel's category (None: never read)
    games: Option<Duration>,
    soon: Duration,
    cap: Duration,
}

impl Default for Ends {
    fn default() -> Ends {
        Ends {
            helix: "https://api.twitch.tv/helix".into(),
            status: Arc::new(http::live_status),
            every: EVERY,
            fast: FAST,
            games: Some(GAMES),
            soon: SOON,
            cap: CAP,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Helix,
    Status,
    /// the heatsync account's own live list (`/api/cli/live/following`), and the open tabs the list does not name
    Account,
}

/// a follow kept on this machine, as the live-status ask names it.
#[derive(Clone, Debug, PartialEq)]
struct Dev {
    platform: Platform,
    login: String,
    id: String,
}

/// twitch's look at the login: kept while the token is the same one and the look is young.
#[derive(Clone)]
struct Look {
    token: String,
    client_id: String,
    user_id: String,
    follows: bool,
    /// twitch says the login holds less than the one login asks for: said once a run (`union::older_line`)
    older: bool,
    at: Instant,
}

#[derive(Debug, PartialEq)]
enum Fail {
    /// 429, 5xx, nothing came back: wait longer.
    Down,
    /// twitch turned the token down: look at the login again first.
    Auth,
}

struct Answer {
    kind: Kind,
    lives: Result<Vec<Live>, Fail>,
    look: Option<Look>,
    games: Option<GamesRead>,
}

/// who is followed, as it was last read: None = read it again.
type FollowIds = Option<Vec<String>>;

/// one read of every followed channel's category.
struct GamesRead {
    /// who is followed (what the read asked about), and whether the list was read this round (else it is the one held)
    ids: Vec<String>,
    ids_read: bool,
    channels: Vec<Live>,
    /// every call was answered
    whole: bool,
}

struct Job {
    /// a heatsync login: the live list of the account, the second way to hear what the server's frames say
    account: Option<crate::hsauth::Client>,
    src: Option<Arc<Source>>,
    look: Option<Look>,
    follows: Vec<Dev>,
    /// the channels followed by name only (`localwatch`): asked on their own, whichever source is read
    watch: Vec<Dev>,
    /// every followed channel's category is due: who is followed, as last read
    games: Option<FollowIds>,
    /// the channels open as tabs (twitch and kick), followed or not
    tabs: Vec<Dev>,
    /// who is live now, per platform (names live-status could not check stay as they were)
    before: picker::Live,
    ends: Ends,
}

pub(crate) struct State {
    tracker: Tracker,
    /// the category every followed channel is on, live or not (twitch's own list only)
    games: Games,
    games_at: Option<Instant>,
    follow_ids: Option<(Instant, Vec<String>)>,
    kind: Option<Kind>,
    next: Option<Instant>,
    wait: Duration,
    inflight: bool,
    look: Option<Look>,
    /// the older-login line was said this run
    told_older: bool,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    pub(crate) ends: Ends,
    /// the channels open as tabs at the last read, and whether a login was held: a closed tab's channel leaves the
    /// book quietly (it is not "offline"), and a login coming or going starts a new book
    tabs: HashSet<(Platform, String)>,
    signed: bool,
}

impl Default for State {
    fn default() -> State {
        let (tx, rx) = channel();
        State {
            tracker: Tracker::default(),
            games: Games::default(),
            games_at: None,
            follow_ids: None,
            kind: None,
            next: None,
            wait: EVERY,
            inflight: false,
            look: None,
            told_older: false,
            tx,
            rx,
            ends: Ends::default(),
            tabs: HashSet::new(),
            signed: false,
        }
    }
}

impl State {
    fn reset(&mut self) {
        self.tracker = Tracker::default();
        self.games.reset();
        self.games_at = None;
        self.follow_ids = None;
        self.kind = None;
        self.next = None;
        self.wait = self.ends.every;
    }
}

/// the follows kept here, as names live-status takes: twitch ids are digits, kick's are `kick_<digits>`; any other
/// id (a heatsync account's) names no platform, so it is not asked about.
fn devices(list: &Follows) -> Vec<Dev> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut out: Vec<Dev> = Vec::new();
    for e in list.list() {
        let login = e.name.to_lowercase();
        let (platform, id) = match e.id.strip_prefix("kick_") {
            Some(n) if digits(n) => (Platform::Kick, n),
            Some(_) => continue,
            None if digits(&e.id) => (Platform::Twitch, e.id.as_str()),
            None => continue,
        };
        if askable(platform, &login)
            && !out
                .iter()
                .any(|d| d.platform == platform && d.login == login)
        {
            out.push(Dev {
                platform,
                login,
                id: id.to_string(),
            });
        }
    }
    out
}

/// the channels followed by name only, as live-status takes them (no id: they have none).
fn watched(list: &heatsync_core::localwatch::Watch) -> Vec<Dev> {
    list.list()
        .iter()
        .map(|(platform, login)| Dev {
            platform: *platform,
            login: login.clone(),
            id: String::new(),
        })
        .collect()
}

/// the twitch and kick channels open as tabs, as names live-status takes (no id: a tab knows none).
fn open_tabs(app: &App) -> Vec<Dev> {
    let mut out: Vec<Dev> = Vec::new();
    for c in &app.channels {
        for (platform, name) in c.subs() {
            let login = name.to_lowercase();
            if matches!(platform, Platform::Twitch | Platform::Kick)
                && askable(platform, &login)
                && !out
                    .iter()
                    .any(|d| d.platform == platform && d.login == login)
            {
                out.push(Dev {
                    platform,
                    login,
                    id: String::new(),
                });
            }
        }
    }
    out
}

/// the channels to ask live-status about: the follows kept here, then the open tabs they do not already name.
fn with_tabs(follows: &[Dev], tabs: &[Dev]) -> Vec<Dev> {
    let mut all = follows.to_vec();
    for t in tabs {
        if !all
            .iter()
            .any(|d| d.platform == t.platform && d.login == t.login)
        {
            all.push(t.clone());
        }
    }
    all
}

/// should rows be read at all: a live run, and at least one row kind that shows. with a heatsync login the account's
/// list is read (and the open tabs it does not name); a read of it that fails, or no login, reads this machine's own
/// follows (and the open tabs) instead.
fn wanted(app: &App) -> bool {
    matches!(app.feed, Feed::Live { .. })
        && [Switch::Online, Switch::Game, Switch::Offline]
            .into_iter()
            .any(|s| app.events.get(s))
}

/// once per event-loop wake: take in a finished read, and start the next when it is due. cheap by design: nothing
/// here touches the network on this thread.
pub(crate) fn tick(app: &mut App) {
    tick_at(app, Instant::now())
}

fn tick_at(app: &mut App, at: Instant) {
    while let Ok(ans) = app.special.live_rows.rx.try_recv() {
        app.special.live_rows.inflight = false;
        if wanted(app) {
            land(app, ans, at);
        }
    }
    if !wanted(app) {
        if app.special.live_rows.kind.is_some() || app.special.live_rows.next.is_some() {
            app.special.live_rows.reset();
        }
        return;
    }
    let signed = app.hs.is_some();
    // the device's own sources are always at hand: with a heatsync login the account's list is read first, and only a
    // read that fails (no answer, a login the server turns down) falls to them
    let (src, follows) = (
        app.twitch_src.clone().filter(|s| !s.is_gone()),
        devices(&app.special.local_follows),
    );
    let account = app.hs.clone().filter(|c| !c.device);
    let tabs = open_tabs(app);
    let watch = watched(&app.special.local_watch);
    let st = &mut app.special.live_rows;
    if st.signed != signed {
        st.reset();
        st.signed = signed;
    }
    if st.inflight
        || (account.is_none()
            && src.is_none()
            && follows.is_empty()
            && watch.is_empty()
            && tabs.is_empty())
    {
        return;
    }
    let due = *st.next.get_or_insert(at + st.ends.soon);
    if at < due {
        return;
    }
    st.inflight = true;
    let games = st
        .ends
        .games
        .filter(|gap| {
            st.games_at
                .is_none_or(|t| at.saturating_duration_since(t) >= *gap)
        })
        .map(|_| {
            st.follow_ids
                .as_ref()
                .filter(|(t, _)| at.saturating_duration_since(*t) < FOLLOWS_AGE)
                .map(|(_, ids)| ids.clone())
        });
    let job = Job {
        account,
        src,
        look: st.look.clone(),
        follows,
        watch,
        games,
        tabs,
        before: (
            st.tracker.names(Platform::Twitch),
            st.tracker.names(Platform::Kick),
        ),
        ends: st.ends.clone(),
    };
    let tx = st.tx.clone();
    // the tests never reach past this machine
    std::thread::spawn(move || {
        let _ = tx.send(round(job));
    });
}

/// a finished read: pace the next, and tell what changed.
fn land(app: &mut App, ans: Answer, at: Instant) {
    let st = &mut app.special.live_rows;
    st.look = ans.look;
    let older = st.look.as_ref().is_some_and(|l| l.older);
    if older && !std::mem::replace(&mut st.told_older, true) {
        app.status = Some(crate::union::older_text());
    }
    let st = &mut app.special.live_rows;
    let lives = match ans.lives {
        Ok(l) => l,
        Err(why) => {
            if why == Fail::Auth {
                st.look = None;
            }
            st.wait = (st.wait * 2).min(st.ends.cap);
            st.next = Some(at + st.wait);
            return;
        }
    };
    st.wait = if ans.kind == Kind::Helix {
        st.ends.fast
    } else {
        st.ends.every
    };
    st.next = Some(at + st.wait);
    // a new source starts a new book: a change of source is not news
    if st.kind != Some(ans.kind) {
        st.tracker = Tracker::default();
        st.games.reset();
        st.games_at = None;
        st.kind = Some(ans.kind);
    }
    let games = ans.games;
    // live-status may list a channel before it names its game: absent is unknown, never a switch
    let mut lives = lives;
    let learned = if matches!(ans.kind, Kind::Status | Kind::Account) {
        st.tracker.settle_unknown_games(&mut lives)
    } else {
        Vec::new()
    };
    // a channel whose tab was closed since the last read is not a stream ending: it leaves the book quietly
    let open: HashSet<(Platform, String)> = open_tabs(app)
        .into_iter()
        .chain(watched(&app.special.local_watch))
        .map(|d| (d.platform, d.login))
        .collect();
    let st = &mut app.special.live_rows;
    for (p, login) in st.tabs.difference(&open) {
        if !lives.iter().any(|l| l.platform == *p && l.login == *login) {
            st.tracker.forget(*p, login);
        }
    }
    st.tabs = open;
    // the game each live channel is on, as this read says it: what a frame's stale "previous game" cannot turn into a
    // switch (learned after the changes below are told, so a real switch of this read still shows)
    let held: Vec<(Platform, String, String)> = lives
        .iter()
        .filter(|l| !l.game.is_empty())
        .map(|l| (l.platform, l.login.clone(), l.game.clone()))
        .collect();
    let fed = st.tracker.feed(lives, clock::now_secs());
    app.streams.seed_live(fed.seen);
    fill_went_live(app, &learned);
    let Feed::Live { start, .. } = &app.feed else {
        return;
    };
    let now = start.elapsed().as_millis() as u64;
    // the categories of every followed channel: a switch twitch's list of live streams could not show. the same switch
    // told by the list a moment before is not a second row (`streamev`: the game each channel was last told)
    let mut pages = Vec::new();
    if let Some(g) = games {
        let st = &mut app.special.live_rows;
        st.games_at = Some(at);
        if g.ids_read {
            st.follow_ids = Some((at, g.ids));
        }
        pages = st.games.feed(g.channels, g.whole);
    }
    for c in streampoll::in_order(&fed.changes, pages) {
        // a sign-off the room already said (this run holds the channel not live) is not told again
        if let Change::Offline(l) = &c {
            if !app.streams.is_live(l.platform, &l.login) {
                continue;
            }
        }
        if let Some(l) = streampoll::line(&c) {
            crate::feed::take_line(app, l, now);
        }
    }
    for (p, login, game) in held {
        app.streams.learn_game(p, &login, &game);
    }
}

/// the game of a channel that went live with none known, arrived: its went-live row says it, in place, but only
/// while that row is still the latest line of the tab (anything said since stays where it was said, and nothing
/// new is added).
fn fill_went_live(app: &mut App, learned: &[Live]) {
    for l in learned {
        let bare = Live {
            game: String::new(),
            ..l.clone()
        };
        let (Some(was), Some(now)) = (
            streampoll::line(&Change::Online(bare)),
            streampoll::line(&Change::Online(l.clone())),
        ) else {
            continue;
        };
        let (Some(was), Some(now)) = (was.note.as_ref(), now.note.as_ref()) else {
            continue;
        };
        for ch in app
            .channels
            .iter_mut()
            .filter(|c| c.kind == heatsync_core::TabKind::Channel)
        {
            if let Some(m) = ch.messages.back_mut().filter(|m| {
                m.platform == l.platform
                    && m.user.eq_ignore_ascii_case(&l.login)
                    && m.note.as_ref().is_some_and(|n| n.what == was.what)
            }) {
                if let Some(n) = m.note.as_mut() {
                    n.what = now.what.clone();
                }
            }
        }
    }
}

/// one read, start to finish, on its own thread.
fn round(job: Job) -> Answer {
    let Job {
        account,
        src,
        mut look,
        follows,
        watch,
        games,
        tabs,
        before,
        ends,
    } = job;
    // the names read on their own beside any source: the ones followed by name only, then the open tabs
    let tabs = with_tabs(&watch, &tabs);
    if let Some(c) = &account {
        if let Some(streams) = c.following() {
            return account_round(streams, &tabs, &before, &ends, look);
        }
    }
    if let Some(src) = src {
        let fresh = look
            .as_ref()
            .is_some_and(|l| l.at.elapsed() < LOOK_AGE && l.token == src.creds().1);
        if !fresh {
            look = None;
            match src.look(clock::now_secs() as i64) {
                // the login ended: the next ones use what is left
                None => {}
                Some((
                    token,
                    Check::Valid {
                        client_id,
                        user_id,
                        scopes,
                        ..
                    },
                )) => {
                    look = Some(Look {
                        token,
                        client_id,
                        user_id,
                        follows: heatsync_core::followimport::may_read(&scopes),
                        older: crate::union::lacks(&scopes),
                        at: Instant::now(),
                    })
                }
                Some((_, Check::Down)) => return failed(Kind::Helix, Fail::Down, None),
                Some((token, Check::Invalid)) => {
                    src.refused(&token);
                    return failed(Kind::Helix, Fail::Auth, None);
                }
            }
        }
        if let Some(l) = &look {
            if l.follows && !l.client_id.is_empty() && !l.user_id.is_empty() {
                let mut lives = followed(l, &ends);
                // the open tabs the followed-live list does not name: asked on their own
                if let Ok(live) = &mut lives {
                    let rest: Vec<Dev> = tabs
                        .iter()
                        .filter(|d| {
                            !(d.platform == Platform::Twitch
                                && live
                                    .iter()
                                    .any(|x| x.platform == d.platform && x.login == d.login))
                        })
                        .cloned()
                        .collect();
                    // twitch's list names no kick channel: the kick follows kept on this machine are asked on their own
                    // (the ones followed by name only are already among the tabs, twitch's too: it may not list them)
                    let kick: Vec<Dev> = follows
                        .iter()
                        .filter(|d| d.platform == Platform::Kick)
                        .cloned()
                        .collect();
                    let rest = with_tabs(&rest, &kick);
                    if !rest.is_empty() {
                        match status(&rest, &before, &ends) {
                            Ok(more) => live.extend(more),
                            // half a list reads as channels going offline: the whole read fails and changes nothing
                            Err(why) => return failed(Kind::Helix, why, look),
                        }
                    }
                }
                // twitch's list answered: every followed channel's own category, when it is due
                let games = match (&lives, games) {
                    (Ok(_), Some(held)) => Some(read_games(l, &ends, held)),
                    _ => None,
                };
                return Answer {
                    kind: Kind::Helix,
                    lives,
                    look,
                    games,
                };
            }
        }
    }
    let asked = with_tabs(&follows, &tabs);
    let lives = if asked.is_empty() {
        Ok(Vec::new())
    } else {
        status(&asked, &before, &ends)
    };
    Answer {
        kind: Kind::Status,
        lives,
        look,
        games: None,
    }
}

/// the live list of the heatsync account (twitch and kick rows, the game each names), and the open tabs it does not
/// name asked on their own. the server also sends a frame for each change: one that never arrives is still heard here,
/// and what the room or the frame already said is not said twice (`streamev`: the game each channel was last told).
fn account_round(
    streams: Vec<serde_json::Value>,
    tabs: &[Dev],
    before: &picker::Live,
    ends: &Ends,
    look: Option<Look>,
) -> Answer {
    let mut lives: Vec<Live> = streams.into_iter().filter_map(account_live).collect();
    let rest: Vec<Dev> = tabs
        .iter()
        .filter(|d| {
            !lives
                .iter()
                .any(|x| x.platform == d.platform && x.login == d.login)
        })
        .cloned()
        .collect();
    if !rest.is_empty() {
        match status(&rest, before, ends) {
            Ok(more) => lives.extend(more),
            // half a list reads as channels going offline: the whole read fails and changes nothing
            Err(why) => return failed(Kind::Account, why, look),
        }
    }
    Answer {
        kind: Kind::Account,
        lives: Ok(lives),
        look,
        games: None,
    }
}

/// one stream of the account's live list, as a row: twitch and kick only, a name live-status could ask about
fn account_live(v: serde_json::Value) -> Option<Live> {
    let s: crate::http::LiveStream = serde_json::from_value(v).ok()?;
    let platform = match s.platform.to_lowercase().as_str() {
        "twitch" => Platform::Twitch,
        "kick" => Platform::Kick,
        _ => return None,
    };
    let login = s.username.to_lowercase();
    askable(platform, &login).then(|| Live {
        platform,
        id: String::new(),
        login,
        game: s.category.chars().take(GAME_MAX).collect(),
        title: String::new(),
        started: 0,
    })
}

fn failed(kind: Kind, why: Fail, look: Option<Look>) -> Answer {
    Answer {
        kind,
        lives: Err(why),
        look,
        games: None,
    }
}

/// a helix call as this login makes it: one answer, 200 or nothing (twitch being busy only costs this round's read).
fn helix_get(
    l: &Look,
    ends: &Ends,
    path: &str,
    query: &[(&str, &str)],
) -> Option<serde_json::Value> {
    let mut req = agent()
        .get(format!("{}/{path}", ends.helix))
        .header("Authorization", &format!("Bearer {}", l.token))
        .header("Client-Id", &l.client_id);
    for (k, v) in query {
        req = req.query(k, v);
    }
    let mut r = req.call().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    r.body_mut().with_config().limit(MAX_BODY).read_json().ok()
}

/// every followed channel's own category, live or not: who is followed (`held` is the list as last read, None = read it
/// now), then each channel's page a hundred at a time. a call that fails stops the read short, and what it reached
/// still counts (`whole` says it did not reach everyone).
fn read_games(l: &Look, ends: &Ends, held: FollowIds) -> GamesRead {
    let ids_read = held.is_none();
    let mut ids = held.unwrap_or_default();
    if ids_read {
        let mut after: Option<String> = None;
        while ids.len() < MAX_FOLLOWS {
            let mut q = vec![("user_id", l.user_id.as_str()), ("first", "100")];
            if let Some(a) = &after {
                q.push(("after", a));
            }
            let Some((page, next)) = helix_get(l, ends, "channels/followed", &q)
                .as_ref()
                .and_then(streampoll::follows_page)
            else {
                // the list could not be read (or only part of it): what it reached is used, the rest next time
                break;
            };
            ids.extend(page);
            match next {
                Some(c) => after = Some(c),
                None => break,
            }
        }
        ids.truncate(MAX_FOLLOWS);
    }
    let (mut channels, mut whole) = (Vec::new(), true);
    for chunk in ids.chunks(100) {
        let q: Vec<(&str, &str)> = chunk
            .iter()
            .map(|i| ("broadcaster_id", i.as_str()))
            .collect();
        match helix_get(l, ends, "channels", &q)
            .as_ref()
            .and_then(streampoll::channels)
        {
            Some(rows) => channels.extend(rows),
            None => {
                whole = false;
                break;
            }
        }
    }
    GamesRead {
        ids_read: ids_read && !ids.is_empty(),
        ids,
        channels,
        whole,
    }
}

/// every page of the live channels this login follows. one page that fails fails the read: a half list would
/// read as channels going offline.
fn followed(l: &Look, ends: &Ends) -> Result<Vec<Live>, Fail> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..PAGES {
        let mut req = agent()
            .get(format!("{}/streams/followed", ends.helix))
            .query("user_id", &l.user_id)
            .query("first", "100")
            .header("Authorization", &format!("Bearer {}", l.token))
            .header("Client-Id", &l.client_id);
        if let Some(a) = &after {
            req = req.query("after", a);
        }
        let mut r = req.call().map_err(|_| Fail::Down)?;
        match r.status().as_u16() {
            200 => {}
            401 => return Err(Fail::Auth),
            _ => return Err(Fail::Down),
        }
        let v: serde_json::Value = r
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_json()
            .map_err(|_| Fail::Down)?;
        let (rows, next) = streampoll::page(&v).ok_or(Fail::Down)?;
        out.extend(rows);
        match next {
            Some(c) => after = Some(c),
            None => return Ok(out),
        }
    }
    Ok(out)
}

/// which of the follows kept here are live, by heatsync's public live-status (twenty a call, one call at a time;
/// a name it could not check stays as it was).
fn status(follows: &[Dev], before: &picker::Live, ends: &Ends) -> Result<Vec<Live>, Fail> {
    let names = |p: Platform| -> Vec<String> {
        follows
            .iter()
            .filter(|d| d.platform == p)
            .map(|d| d.login.clone())
            .collect()
    };
    let ask = &ends.status;
    // the games a call names, kept as the calls go by (the live check itself only wants who is live)
    let games = std::cell::RefCell::new(std::collections::HashMap::new());
    let (live, _) = picker::live_batched(
        &names(Platform::Twitch),
        &names(Platform::Kick),
        before,
        |t, k| {
            let st = ask(t, k);
            if let Some(st) = &st {
                let mut g = games.borrow_mut();
                g.extend(
                    st.games
                        .iter()
                        .map(|(l, v)| ((Platform::Twitch, l.clone()), v.clone())),
                );
                g.extend(
                    st.kick_games
                        .iter()
                        .map(|(l, v)| ((Platform::Kick, l.clone()), v.clone())),
                );
            }
            st
        },
    );
    let games = games.into_inner();
    let live = live.ok_or(Fail::Down)?;
    let mut out = Vec::new();
    for (platform, named) in [(Platform::Twitch, live.0), (Platform::Kick, live.1)] {
        for login in named {
            if let Some(d) = follows
                .iter()
                .find(|d| d.platform == platform && d.login == login)
            {
                let game = games
                    .get(&(platform, login.clone()))
                    .map(|g| g.chars().take(GAME_MAX).collect())
                    .unwrap_or_default();
                out.push(Live {
                    platform,
                    id: d.id.clone(),
                    login,
                    game,
                    title: String::new(),
                    started: 0,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "devlive_tests.rs"]
mod tests;
