//! the virtual tabs: mentions, feed, whispers. they live in `app.channels`
//! like any tab (so focus, unread colouring and the tab bar need no second
//! code path) but join nothing — core's `Channel::special` has no sources, so
//! no line, part, emote fetch or history call ever reaches them. they pin left
//! of the channel tabs in [`TabKind`] order, and which are open persists.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::emote::{ref_set, EmoteSet};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::proto::{self, ChatLine, SpecialLine};
use heatsync_core::scroll;
use heatsync_core::{Channel, Message, Platform, TabKind, Tag, TagKind};

use crate::app::{App, Feed, InputMode};
use crate::followlog::FollowLog;
use crate::mentions::{self, Mention};
use crate::net::{ChatEvent, Outbound};
use crate::save_state;
use crate::social::Msg;
use crate::talk;
use heatsync_core::social::{Contact, Echo, Row};

/// rows a virtual tab keeps (the ring cap, like a channel's).
const CAP: usize = 500;
/// echoes held for a person not yet known.
const ECHO_HELD: usize = 8;

pub(crate) struct State {
    pub(crate) log: mentions::Log,
    /// whispers with no heatsync account, straight from twitch.
    pub(crate) direct: crate::devwhispers::State,
    /// went-live / switched rows for followed channels with no heatsync account, polled (`devlive`).
    pub(crate) live_rows: crate::devlive::State,
    /// how far back each whispers / dm conversation is read; `None` until the history has loaded.
    pub(crate) pages: Option<Vec<heatsync_core::social::Page>>,
    /// older whispers are being asked for.
    pub(crate) older_busy: bool,
    /// every conversation, newest first (`w` on the whispers tab lists them); `None` until the history has
    /// loaded.
    pub(crate) inbox: Option<Vec<heatsync_core::social::Convo>>,
    /// the list of conversations is open: the row under the cursor.
    pub(crate) convos: Option<usize>,
    /// the cursor of the next page of saved posts (`/saved more`), when the last page said there is one.
    pub(crate) saved_next: Option<String>,
    /// `/sets`: the open list of saved emote sets.
    pub(crate) sets: Option<crate::setlist::SetList>,
    /// the tabs saved on the account, read here (`account_tabs`, `/mytabs`).
    pub(crate) tabs: crate::accounttabs::State,
    /// the mod log tab's actions this run (never persisted).
    pub(crate) modlog: heatsync_core::modlog::Log,
    /// the `follow:colors` map (never persisted).
    pub(crate) follow: FollowLog,
    /// recent mentions + arrival time: a live ping and the server's rule match
    /// for one message must read as one row.
    recent: Vec<(Instant, Mention)>,
    /// a feed read and the view it was asked for: one that lands after the view moved on is dropped.
    feed_tx: Sender<(crate::feedview::View, Option<Vec<SpecialLine>>)>,
    feed_rx: Receiver<(crate::feedview::View, Option<Vec<SpecialLine>>)>,
    /// the feed tab's view (follows by default, or what `/feed hot|new|#tag` and the rest show): `new` takes every
    /// live post, `follows` the ones by people you follow, the others none.
    pub(crate) feed_view: crate::feedview::View,
    /// the read of the view on screen has come back, empty or not: what lets an empty follows say so, not
    /// while its read is still out.
    pub(crate) feed_settled: bool,
    /// the relay socket is signed in with the heatsync login (not HEATSYNC_TOKEN).
    pub(crate) ws_cli: bool,
    /// the relay socket carries a HEATSYNC_TOKEN (a web login): it takes kick and youtube lines with no heatsync
    /// login here. a terminal login's socket never does (the server refuses chat frames on it).
    pub(crate) web_token: bool,
    /// the "log in again" hint has been shown — it speaks once per run.
    pub(crate) hinted: bool,
    /// finished account calls (see `talk`) come back here.
    pub(crate) social_tx: Sender<Msg>,
    pub(crate) social_rx: Receiver<Msg>,
    /// people `/w` and `/dm` can address: your threads, follows, live senders.
    pub(crate) contacts: Vec<Contact>,
    /// your own sends told back before the app knew who they went to (see [`echo`]).
    pub(crate) echo_held: Vec<Echo>,
    /// the heatsync id this run's socket signed in as: a `dm:message` from it is your own, told back.
    pub(crate) my_id: Option<String>,
    /// your own post or dm line a `d` asked to delete: a second `d` on it deletes (see `ownact`).
    pub(crate) delete_ask: Option<String>,
    /// the dm last sent and the id it went under: a send that failed and is sent again as it was keeps
    /// its id, so the server stores one dm however many tries it took.
    pub(crate) dm_send: Option<DmSend>,
    /// the kick name `W` began a dm to (lowercase): `/dm` with that name looks it up on kick, since a
    /// kick handle is not a twitch login.
    pub(crate) dm_kick: Option<String>,
    /// who whispered or dm'd last this run: `/r` answers them.
    pub(crate) last_from: Option<Contact>,
    /// the newest line to reach the whispers tab was a group's: `/r` has no one person to answer.
    pub(crate) group_last: bool,
    /// who `/follow` and `f` followed this run (lowercase name, id): `/unfollow` takes the same
    /// person back by the id it followed, not by looking the name up again.
    pub(crate) followed: Vec<(String, String)>,
    /// the heatsync ids of everyone the account follows, as the account last said (`talk::refresh_follows`):
    /// whose feed posts show inline in the chat tabs while signed in (`inline`).
    pub(crate) follow_ids: std::collections::HashSet<String>,
    /// follows made with no login, kept on this machine until the account can take them.
    pub(crate) local_follows: heatsync_core::localfollows::Follows,
    /// channels followed by name only, for live lines: kept on this machine, never moved to an account (`localwatch`).
    pub(crate) local_watch: heatsync_core::localwatch::Watch,
    /// a twitch follows read is out (`feedimport`): a second press waits for it.
    pub(crate) import_busy: bool,
    /// the last thing that read said it was doing (the page and the code first): a second press shows it again.
    pub(crate) import_said: Option<String>,
    /// the last twitch follows read found nobody on heatsync, and the list is still empty: the empty tab says so
    /// instead of asking for the import again.
    pub(crate) import_none: bool,
    /// the feed tags followed with no login, kept on this machine (`devlists`).
    pub(crate) local_tags: heatsync_core::devicelists::Tags,
    /// the feed posts saved with no login: their ids, kept on this machine (`devlists`).
    pub(crate) local_saved: heatsync_core::devicelists::Saved,
    /// the keys to feed posts made with no login, kept on this machine (`postticket`): whoever holds one can
    /// edit or delete that post.
    pub(crate) post_tickets: heatsync_core::posttickets::Tickets,
    /// channels whose event lines are hidden with no login, kept on this machine (`localhide`).
    pub(crate) local_hidden: crate::localhide::Hidden,
    /// the channels the account hides event lines for (`followEventChannels`), read at start, on a reconnect and
    /// when another device changes it: the room's own frame never passed the server's filter, so it is applied here.
    pub(crate) account_hidden: heatsync_core::followevents::Channels,
    /// how this run talks to heatsync with no login (the lookup and the anonymous post).
    pub(crate) public: std::sync::Arc<dyn crate::hsauth::Transport>,
    /// follows in flight (direction + id or name): a held key or a second try while one is out does
    /// nothing. shared with the thread that clears it.
    pub(crate) follow_busy: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    /// when the last push-driven refetches ran (see [`refetch_due`]).
    pub(crate) account_at: Option<Instant>,
    pub(crate) follows_at: Option<Instant>,
    pub(crate) blocks_at: Option<Instant>,
    pub(crate) settings_at: Option<Instant>,
    pub(crate) catch_at: Option<Instant>,
    /// your emotes changed again while an inventory read was out (see `emotesync::inventory_changed`).
    pub(crate) inv_again: bool,
    /// `ver` of the last inventory answer applied; never set from a push. `None` = unknown (a server that sends none).
    pub(crate) inv_ver: Option<u64>,
    /// a reconnect is waiting this long for `emotes:ver`: an older server never says it, and gets one read instead.
    pub(crate) ver_wait: Option<Instant>,
    /// the account's synced settings this run (see `acctset`).
    pub(crate) acct: crate::acctset::State,
    /// what this run told the account it did (dm threads read, a dm typed, post clicks).
    pub(crate) sync: crate::devsync::State,
}

impl State {
    pub(crate) fn new(ws_cli: bool, web_token: bool) -> State {
        State {
            ws_cli,
            web_token,
            ..State::with_log(mentions::Log::load())
        }
    }

    /// where a feed read lands (the tab's backlog path).
    pub(crate) fn feed_tx(&self) -> Sender<(crate::feedview::View, Option<Vec<SpecialLine>>)> {
        self.feed_tx.clone()
    }

    fn with_log(log: mentions::Log) -> State {
        let (feed_tx, feed_rx) = channel();
        let (social_tx, social_rx) = channel();
        State {
            log,
            direct: Default::default(),
            live_rows: Default::default(),
            pages: None,
            older_busy: false,
            inbox: None,
            convos: None,
            saved_next: None,
            sets: None,
            tabs: Default::default(),
            modlog: Default::default(),
            follow: FollowLog::default(),
            recent: Vec::new(),
            feed_tx,
            feed_rx,
            feed_view: Default::default(),
            feed_settled: false,
            ws_cli: false,
            web_token: false,
            hinted: false,
            social_tx,
            social_rx,
            contacts: Vec::new(),
            echo_held: Vec::new(),
            my_id: None,
            delete_ask: None,
            dm_send: None,
            dm_kick: None,
            last_from: None,
            group_last: false,
            followed: Vec::new(),
            follow_ids: Default::default(),
            local_follows: Default::default(),
            local_watch: Default::default(),
            import_busy: false,
            import_said: None,
            import_none: false,
            local_tags: Default::default(),
            local_saved: Default::default(),
            post_tickets: Default::default(),
            local_hidden: Default::default(),
            account_hidden: Default::default(),
            public: std::sync::Arc::new(crate::hsauth::UreqTransport),
            follow_busy: Default::default(),
            account_at: None,
            follows_at: None,
            blocks_at: None,
            settings_at: None,
            catch_at: None,
            inv_again: false,
            inv_ver: None,
            ver_wait: None,
            acct: Default::default(),
            sync: Default::default(),
        }
    }
}

/// index of the open tab of `kind`.
pub(crate) fn find(app: &App, kind: TabKind) -> Option<usize> {
    app.channels.iter().position(|c| c.kind == kind)
}

/// the tab's line, as the mention log remembers it.
fn mention_msg(m: &Mention) -> Message {
    let mut tags = vec![Tag::platform()];
    if !m.channel.is_empty() {
        tags.push(Tag::new(&format!("[{}]", m.channel), TagKind::Origin));
    }
    let refs = (!m.emotes.is_empty()).then(|| Arc::new(ref_set(&m.emotes)));
    let mut row = row(
        m.platform, &m.user, &m.color, &m.text, tags, 0.0, None, refs,
    );
    // the room it was said in: the tab reads its emotes against that room's set, as the room's own tab does
    row.extra.channel = m.channel.clone();
    row.extra.source_id = m.id.clone().unwrap_or_default();
    row
}

/// the mentions tab's rows: the lines that pinged you, in the order they came. nothing else lands here (a
/// followed channel's went-live and switched-to rows stay in chat).
fn mention_rows(s: &State) -> Vec<Message> {
    s.log.rows().map(mention_msg).collect()
}

/// refill the open mentions tab from scratch — history, not news.
fn rebuild(app: &mut App) {
    if let Some(i) = find(app, TabKind::Mentions) {
        let mut ch = Channel::special(TabKind::Mentions, CAP);
        for m in mention_rows(&app.special) {
            ch.deliver(m);
        }
        ch.mark_seen();
        app.channels[i] = ch;
        app.emotes[i] = crate::emotesync::tab_set(&app.channels[i], &app.refresh, &app.globals);
        // the new tab counts its lines from the start again: a message cursor parked on the old one
        // points at nothing, so it goes to the newest line (or the mode ends when there is none)
        if app.focus == i && app.mode == InputMode::Cursor {
            let ch = &app.channels[i];
            match ch.messages.len().checked_sub(1) {
                Some(last) => app.cursor = scroll::abs_of(ch.seq, ch.messages.len(), last),
                None => app.mode = InputMode::Normal,
            }
        }
    }
}

/// `follow:history`: the server's replay of the last day of followed-channel events. they join the chat
/// tabs (`streamrow::replay`); the mentions tab never holds them.
pub(crate) fn follow_history(app: &mut App, events: Vec<(ChatLine, u64)>) {
    crate::streamrow::replay(app, &events, crate::clock::now_secs());
}

/// `follow:colors`: the colour map a stream row's name falls back on.
pub(crate) fn follow_colors(app: &mut App, colors: Vec<(String, String)>) {
    app.special.follow.set_colors(colors);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn row(
    platform: Platform,
    user: &str,
    color: &Option<String>,
    text: &str,
    tags: Vec<Tag>,
    heat: f64,
    id: Option<String>,
    emotes: Option<Arc<EmoteSet>>,
) -> Message {
    Message {
        platform,
        user: user.to_string(),
        text: text.to_string(),
        color: color.clone(),
        badges: Vec::new(),
        reply_to: None,
        id,
        gone: None,
        note: None,
        emotes,
        tags,
        extra: Default::default(),
        uid: None,
        heat,
    }
}

fn special_msg(s: SpecialLine) -> Message {
    let l = s.line;
    let refs = (!l.emotes.is_empty()).then(|| Arc::new(ref_set(&l.emotes)));
    let mut m = row(
        l.platform, &l.user, &l.color, &l.content, s.tags, s.heat, l.id, refs,
    );
    m.extra.quote = l.extra.quote;
    m.extra.author = l.extra.author;
    m.extra.dm_thread = l.extra.dm_thread;
    m
}

/// make sure the tab exists (pinned in order) and return its index. fills it
/// from what we already know — the mention log — and starts the feed.
pub(crate) fn add(app: &mut App, kind: TabKind) -> usize {
    if let Some(i) = find(app, kind) {
        return i;
    }
    let at = app
        .channels
        .iter()
        .take_while(|c| c.kind.is_special() && c.kind < kind)
        .count();
    let mut ch = Channel::special(kind, CAP);
    if kind == TabKind::Mentions {
        for m in mention_rows(&app.special) {
            ch.deliver(m);
        }
        ch.mark_seen(); // history isn't news
    }
    if kind == TabKind::ModLog {
        for m in crate::modtab::rows(&app.special.modlog) {
            ch.deliver(m);
        }
        ch.mark_seen();
    }
    app.emotes.insert(
        at,
        crate::emotesync::tab_set(&ch, &app.refresh, &app.globals),
    );
    app.channels.insert(at, ch);
    if app.focus >= at && app.channels.len() > 1 {
        app.focus += 1; // keep the same tab focused
    }
    if app.manage_cursor >= at {
        app.manage_cursor += 1;
    }
    match kind {
        TabKind::Feed => {
            app.special.feed_view = crate::feedview::home(app);
            app.special.feed_settled = false;
            start_feed(app)
        }
        TabKind::Whispers => talk::load_history(app),
        TabKind::Mentions => talk::load_hits(app),
        TabKind::ModLog | TabKind::Channel | TabKind::Replay => {}
    }
    at
}

/// open (or focus) a virtual tab.
pub(crate) fn open(app: &mut App, kind: TabKind) {
    let i = add(app, kind);
    app.focus = i;
    save_state(app);
}

/// a virtual tab is being closed: stop whatever feeds it.
pub(crate) fn on_close(app: &App, idx: usize) {
    if app.channels.get(idx).map(|c| c.kind) == Some(TabKind::Feed) {
        if let Some(out) = &app.out {
            let _ = out.send(Outbound::Feed(false));
        }
    }
}

/// join the site feed and load its latest rows. mock mode has no network.
fn start_feed(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    if let Some(out) = &app.out {
        let _ = out.send(Outbound::Feed(true));
    }
    crate::feedview::load(app, app.special.feed_view.clone());
}

/// startup: the tabs the config says are open, plus their feed / history.
pub(crate) fn restore(app: &mut App, kinds: &[TabKind]) {
    for &k in kinds {
        add(app, k);
    }
}

/// the initial feed load landed: chronological rows go in behind whatever
/// live rows already arrived.
pub(crate) fn drain_backlog(app: &mut App) {
    while let Ok((view, rows)) = app.special.feed_rx.try_recv() {
        let Some(i) = find(app, TabKind::Feed) else {
            continue;
        };
        if view != app.special.feed_view {
            continue;
        }
        app.special.feed_settled = true;
        // a search says what it found, or that it could not ask; the other views just fill in
        let mentioned = matches!(view, crate::feedview::View::Mentioned(_));
        let (none, failed) = if mentioned {
            ("feedview.mentioned_none", "feedview.no_profile")
        } else {
            ("feedview.search_none", "feedview.search_failed")
        };
        let rows = match rows {
            Some(r) if r.is_empty() && view.says_empty() => {
                app.status = Some(tr(none).into());
                continue;
            }
            Some(r) => r,
            None if view.says_empty() => {
                app.status = Some(tr(failed).into());
                continue;
            }
            None => continue,
        };
        let ch = &mut app.channels[i];
        let fresh: Vec<Message> = rows
            .into_iter()
            .map(special_msg)
            .filter(|m| !ch.messages.iter().any(|e| e.id.is_some() && e.id == m.id))
            .collect();
        // oldest first, in front of the live tail (history is not unread)
        ch.prepend(fresh);
    }
}

/// how long two reports of one message count as the same mention.
const DUP_WINDOW: Duration = Duration::from_secs(10);

/// same message? an id match when both sides have one, else same channel +
/// user with one text the other's prefix / substring (snippets are cut short).
fn same_mention(a: &Mention, b: &Mention) -> bool {
    if let (Some(x), Some(y)) = (&a.id, &b.id) {
        return x == y;
    }
    let (t, u) = (a.text.trim(), b.text.trim());
    a.channel.eq_ignore_ascii_case(&b.channel)
        && a.user.eq_ignore_ascii_case(&b.user)
        && !t.is_empty()
        && !u.is_empty()
        && (t.contains(u) || u.contains(t))
}

/// a mention landed (a live ping, or a server rule match): always remembered,
/// and shown + flagged when the tab is open. a repeat report is dropped.
pub(crate) fn mention(app: &mut App, m: Mention, live: bool) {
    // a server rule match too: someone you blocked or put on no-pings never lands here, rings, or notifies
    if silenced(app, &m) {
        return;
    }
    let now = Instant::now();
    app.special
        .recent
        .retain(|(t, _)| now.duration_since(*t) < DUP_WINDOW);
    if app.special.recent.iter().any(|(_, r)| same_mention(r, &m)) {
        return;
    }
    app.special.recent.push((now, m.clone()));
    if let Some(i) = find(app, TabKind::Mentions) {
        let ch = &mut app.channels[i];
        ch.deliver(mention_msg(&m));
        if app.focus != i {
            ch.ping();
        } else {
            ch.mark_seen();
        }
        // a ping from a room not seen here yet brings that room's emotes with it
        app.emotes[i] = crate::emotesync::tab_set(&app.channels[i], &app.refresh, &app.globals);
    }
    // a muted tab still lights its row and lands the line in the list: only the noise stays out
    if live && !crate::quiet::tab_quiet(app, m.platform, &m.channel) {
        app.alerts.ping(
            crate::alert::Kind::Ping {
                user: &m.user,
                channel: &m.channel,
                text: &m.text,
            },
            now,
        );
    }
    app.special.log.push(m);
}

/// a channel went live (a followed one, or a room that is open): the same bell, title flash and
/// notification a ping asks for, unless `live_alert` is off or every tab holding the room is muted.
/// the stream-event guards ran first, so a re-broadcast never gets here twice. the notification
/// carries the stream's own title.
pub(crate) fn went_live(app: &mut App, l: &ChatLine) {
    let online = l
        .stream
        .as_ref()
        .is_some_and(|s| s.kind == heatsync_core::proto::StreamKind::Online);
    if !online || crate::quiet::tab_quiet(app, l.platform, &l.channel) {
        return;
    }
    app.alerts.ping(
        crate::alert::Kind::Live {
            channel: &l.channel,
            title: &l.content,
        },
        Instant::now(),
    );
}

/// may this person not ping you (blocked, or on the no-pings list)?
fn silenced(app: &App, m: &Mention) -> bool {
    app.people
        .quiet_pings(m.platform, &heatsync_core::people::key(&m.user))
}

/// least gap between two refetches the same push may cause — a hostile or
/// buggy server can't turn a push flood into a request flood.
pub(crate) const REFETCH_GAP: Duration = Duration::from_secs(5);

/// true (and stamps `slot`) when a refetch is allowed now.
pub(crate) fn refetch_due(slot: &mut Option<Instant>) -> bool {
    let now = Instant::now();
    if slot.is_some_and(|t| now.duration_since(t) < REFETCH_GAP) {
        return false;
    }
    *slot = Some(now);
    true
}

/// `account:changed`: ask who I am again off-thread; new names join `app.me`
/// (see `feed::drain_hs`), so mention pings follow a newly linked platform.
pub(crate) fn account_changed(app: &mut App) {
    if !matches!(app.feed, Feed::Live { .. }) || !refetch_due(&mut app.special.account_at) {
        return;
    }
    let Some(c) = app.hs.clone() else { return };
    // a different account may be signed in now: its emotes are read again at once
    crate::liststore::account_gone(app);
    app.inv_due = Instant::now();
    let tx = app.names_tx.clone();
    std::thread::spawn(move || {
        if let Ok(v) = c.me() {
            let _ = tx.send(crate::hsauth::my_names(&v));
        }
    });
}

/// `user-warned`: a moderator warned this account. the reason goes on the status line.
pub(crate) fn warned(app: &mut App, reason: &str) {
    app.status = Some(trf("special.warned", &[("reason", reason)]));
}

/// `site-settings:patch`: when it names a setting the terminal has an equal of, the account's settings are
/// read again, and only what the account moved is taken in.
pub(crate) fn settings_patched(app: &mut App, keys: &[String]) {
    let ours = keys.iter().any(|k| crate::acctset::reads_site_key(k));
    if ours && refetch_due(&mut app.special.settings_at) {
        crate::mutesync::pull_settings(app);
    }
}

/// a dm on its way, or that failed: the line as typed, the id its send went under, and whether it failed.
pub(crate) struct DmSend {
    pub(crate) draft: String,
    pub(crate) id: String,
    pub(crate) failed: bool,
}

/// the heatsync socket came back after a drop: what the account pushed while it was down went to nobody, so
/// the lists the terminal keeps of it are read again (additively, as at start), and the emotes.
pub(crate) fn account_catch_up(app: &mut App) {
    if app.hs.is_none() || !refetch_due(&mut app.special.catch_at) {
        return;
    }
    crate::mutesync::repull(app);
    crate::blocks::pull(app);
    talk::refresh_follows(app);
    crate::emotesync::wait_for_ver(app);
}

/// the socket's answer to `authenticate`. a login without the `account`
/// permission is refused and stays anonymous: say so once, in plain words.
pub(crate) fn auth(app: &mut App, ok: bool) {
    app.special.direct.socket = ok;
    app.special.direct.refused = !ok && app.special.ws_cli;
    if ok {
        app.status = Some(tr("special.authenticated").into());
    } else if !app.special.ws_cli {
        app.status = Some(tr("special.auth_failed").into());
    } else if !app.special.hinted {
        app.special.hinted = true;
        app.status = Some(tr("special.relogin").into());
    }
}

/// the server closed the socket to say the login is over, and the socket is reading as a guest now:
/// stop using the dead login, and say why in plain words, once.
pub(crate) fn login_ended(app: &mut App, why: crate::net::Ended) {
    use crate::net::Ended;
    app.hs = None;
    app.special.direct.socket = false;
    crate::liststore::account_gone(app);
    let was_cli = std::mem::replace(&mut app.special.ws_cli, false);
    app.special.web_token = false;
    app.status = Some(
        match why {
            Ended::Suspended => tr("special.suspended"),
            Ended::Session if was_cli => tr("special.login_ended"),
            Ended::Session => tr("special.auth_failed"),
        }
        .into(),
    );
}

/// route the events virtual tabs care about.
pub(crate) fn event(app: &mut App, ev: ChatEvent) {
    match ev {
        ChatEvent::Special(s) => match s.tab {
            // the server fires a rule match once, as the line is ingested live
            // (the site's mention evaluator, called from the live path of its chat archiver
            // only; its backfill entry deliberately never evaluates rules, and the push goes
            // out once). a subscribe or reconnect never re-sends one,
            // so a match is live. a repeat of the same line inside DUP_WINDOW is dropped below.
            TabKind::Mentions => mention(
                app,
                Mention {
                    platform: s.line.platform,
                    channel: s.line.channel,
                    user: s.line.user,
                    color: s.line.color,
                    text: s.line.content,
                    id: s.line.id,
                    at: crate::clock::now_secs() as i64,
                    emotes: s.line.emotes,
                },
                true,
            ),
            // the log is built here from the removals themselves, never sent
            TabKind::ModLog | TabKind::Replay => {}
            // only the live posts the view on screen takes (every one in new, a followed author's in follows)
            TabKind::Feed if !crate::feedview::takes(app, &s.line) => {}
            TabKind::Feed | TabKind::Whispers => {
                let tab = s.tab;
                let Some(i) = find(app, tab) else { return };
                // already here: a feed row from the backlog, a dm the history or its other frame told
                if s.line.id.is_some() && app.channels[i].messages.iter().any(|m| m.id == s.line.id)
                {
                    return;
                }
                if let Some(p) = s.peer.clone() {
                    app.special.last_from = Some(p.clone());
                    app.special.group_last = false;
                    crate::convos::heard(app, &p, &s.line.content, true);
                    talk::learn(app, p);
                }
                let msg = special_msg(s);
                match tab {
                    TabKind::Whispers => crate::inline::dm(app, i, &msg),
                    // the live feed only (the view check above): a post you follow is news in every chat
                    _ => crate::inline::feed(app, &msg),
                }
                let ch = &mut app.channels[i];
                ch.deliver(msg);
                if tab == TabKind::Whispers {
                    app.alerts.ping(crate::alert::Kind::Whisper, Instant::now());
                }
                let ch = &mut app.channels[i];
                if tab == TabKind::Whispers && app.focus != i {
                    ch.ping();
                }
                if app.focus == i {
                    ch.mark_seen();
                }
            }
            TabKind::Channel => {}
        },
        ChatEvent::Echo(e) => echo(app, e),
        // a dm in a thread, by what the frame says the thread is. a group's line is the group's, never a
        // person's private line; a thread of two names the other member, so your own line (said on the
        // site, where no `dm:sent` is told) is yours to that person. a frame that says neither (an older
        // server) is the sender's line to you, and yours is skipped rather than guessed.
        ChatEvent::DmMessage { from, place, line } => {
            let mine = app.special.my_id.as_deref() == Some(from.as_str());
            // somebody else's line in a thread: when the whispers tab is in front it is read
            if !mine {
                match &place {
                    proto::DmPlace::Group { thread, .. } => {
                        crate::devsync::dm_landed(app, None, thread.clone())
                    }
                    proto::DmPlace::Direct { thread, .. } => {
                        crate::devsync::dm_landed(app, Some(&from), thread.clone())
                    }
                    proto::DmPlace::Unknown => {}
                }
            }
            match place {
                proto::DmPlace::Group { thread, .. } => {
                    let mut line = line;
                    line.line.extra.dm_thread = thread.unwrap_or_default();
                    group_line(app, line, mine)
                }
                proto::DmPlace::Direct { to: Some(to), .. } if mine => {
                    let id = line.line.id.as_deref().unwrap_or_default();
                    echo(
                        app,
                        Echo {
                            dm: true,
                            to,
                            id: id.strip_prefix('d').unwrap_or(id).to_string(),
                            at: 0,
                            content: line.line.content,
                            emotes: line.line.emotes,
                        },
                    );
                }
                _ if mine => {}
                _ => event(app, ChatEvent::Special(line)),
            }
        }
        // your own typing is told back to you too: only somebody else's is shown
        ChatEvent::DmTyping(id) => {
            if app.special.my_id.as_deref() != Some(id.as_str()) {
                let name = app
                    .special
                    .contacts
                    .iter()
                    .find(|c| c.dm && c.id == id)
                    .map(|c| c.name.clone());
                crate::devsync::heard_typing(app, name);
            }
        }
        ChatEvent::DmGone(id) => {
            if let Some(i) = find(app, TabKind::Whispers) {
                for m in app.channels[i]
                    .messages
                    .iter_mut()
                    .filter(|m| m.id.as_deref() == Some(id.as_str()))
                {
                    m.gone = Some(tr("proto.deleted").into());
                }
            }
        }
        ChatEvent::FeedHeat { id, heat } => {
            if let Some(i) = find(app, TabKind::Feed) {
                if let Some(m) = app.channels[i]
                    .messages
                    .iter_mut()
                    .find(|m| m.id.as_deref() == Some(id.as_str()))
                {
                    m.heat = heat;
                }
            }
        }
        ChatEvent::FeedEdit { id, text, emotes } => {
            if let Some(i) = find(app, TabKind::Feed) {
                let refs = (!emotes.is_empty()).then(|| Arc::new(ref_set(&emotes)));
                for m in app.channels[i]
                    .messages
                    .iter_mut()
                    .filter(|m| m.id.as_deref() == Some(id.as_str()))
                {
                    m.text = text.clone();
                    m.emotes = refs.clone();
                }
            }
        }
        ChatEvent::FeedHidden { id } => feed_gone(app, &id, tr("special.hidden")),
        ChatEvent::FeedDeleted { id } => feed_gone(app, &id, tr("proto.deleted")),
        _ => {}
    }
}

/// a feed row is gone (hidden or deleted): it stays in place, struck, with the word for why.
fn feed_gone(app: &mut App, id: &str, why: &str) {
    if let Some(i) = find(app, TabKind::Feed) {
        for m in app.channels[i]
            .messages
            .iter_mut()
            .filter(|m| m.id.as_deref() == Some(id))
        {
            m.gone = Some(why.into());
        }
    }
}

/// your own whisper or dm, told back by the server (said on the site or another device, or here). drawn
/// once, and only where the tab is open and the person is one this app already knows (the frame names them by
/// id alone, and a made-up name is worse than none): a stranger is held for the moment the app learns who they
/// are (a send made here learns them as its answer comes back, often after the echo), else left to the
/// history read. no toast, no bell and no unread mark: you said it.
/// a line in a group dm thread: drawn in the whispers tab under the group's tag, rung like a whisper when
/// someone else said it. it teaches no contact and is nobody's `/r`: that is said when asked.
fn group_line(app: &mut App, mut s: SpecialLine, mine: bool) {
    let Some(i) = find(app, TabKind::Whispers) else {
        return;
    };
    if s.line.id.is_some() && app.channels[i].messages.iter().any(|m| m.id == s.line.id) {
        return;
    }
    if mine {
        s.line.user = tr("social.you").into();
    }
    let msg = special_msg(s);
    if !mine {
        crate::inline::dm(app, i, &msg);
    }
    let ch = &mut app.channels[i];
    if mine {
        ch.deliver_own(msg);
        return;
    }
    ch.deliver(msg);
    app.special.group_last = true;
    app.alerts.ping(crate::alert::Kind::Whisper, Instant::now());
    let ch = &mut app.channels[i];
    if app.focus != i {
        ch.ping();
    } else {
        ch.mark_seen();
    }
}

fn echo(app: &mut App, e: Echo) {
    if find(app, TabKind::Whispers).is_none() {
        return;
    }
    let known = app
        .special
        .contacts
        .iter()
        .find(|c| c.dm == e.dm && c.id == e.to)
        .cloned();
    match known {
        Some(c) => echo_draw(app, &c, &e),
        None => {
            let held = &mut app.special.echo_held;
            if held.len() == ECHO_HELD {
                held.remove(0);
            }
            held.push(e);
        }
    }
}

/// a person was learned: the echoes held for them draw now.
pub(crate) fn echo_learned(app: &mut App, c: &Contact) {
    let (now, rest): (Vec<Echo>, Vec<Echo>) = std::mem::take(&mut app.special.echo_held)
        .into_iter()
        .partition(|e| e.dm == c.dm && e.to == c.id);
    app.special.echo_held = rest;
    for e in now {
        echo_draw(app, c, &e);
    }
}

fn echo_draw(app: &mut App, c: &Contact, e: &Echo) {
    let Some(i) = find(app, TabKind::Whispers) else {
        return;
    };
    let msg = special_msg(e.row(c).line);
    let ch = &mut app.channels[i];
    if msg.id.is_some() && ch.messages.iter().any(|m| m.id == msg.id) {
        return; // one stored row is one line
    }
    ch.deliver_own(msg);
    crate::convos::heard(app, c, &e.content, false);
}

/// Enter on the mentions or mod log tab: jump to the room the newest row came from.
pub(crate) fn enter(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let kind = ch.kind;
    if !matches!(kind, TabKind::Mentions | TabKind::ModLog) {
        return;
    }
    let Some(m) = ch.messages.back().cloned() else {
        let key = if kind == TabKind::ModLog {
            "special.no_modlog"
        } else {
            "special.no_mentions"
        };
        app.status = Some(tr(key).into());
        return;
    };
    if kind == TabKind::Mentions && m.note.is_none() {
        crate::modtab::jump_to_line(app, &m);
    } else {
        crate::modtab::jump(app, &m);
    }
}

/// text composed on a virtual tab. the feed takes posts (a reply when `r`
/// picked a row); whispers want `/w` or `/dm` (they need a name); mentions
/// are read-only. true = the line went and the composer clears.
pub(crate) fn send(app: &mut App, kind: TabKind, text: &str, reply: Option<String>) -> bool {
    match kind {
        TabKind::Feed => return talk::post(app, text, reply),
        // one conversation open (from `w`): the line goes to them
        TabKind::Whispers => match app.search.with.clone() {
            Some(c) => return talk::direct(app, c.dm, &c.login, text),
            None => app.status = Some(tr("special.say_who").into()),
        },
        TabKind::Replay => app.status = Some(tr("replay.reading").into()),
        _ => app.status = Some(trf("special.read_only", &[("tab", kind.name())])),
    }
    false
}

/// the whispers / dms history landed: oldest first, in front of whatever live
/// rows already arrived, skipping any the live feed already showed.
pub(crate) fn backfill_whispers(app: &mut App, rows: Vec<Row>) {
    let Some(i) = find(app, TabKind::Whispers) else {
        return;
    };
    let ch = &mut app.channels[i];
    let same = |a: &Message, b: &Message| {
        (a.id.is_some() && a.id == b.id)
            || (a.user == b.user && a.text == b.text && a.tags.first() == b.tags.first())
    };
    let fresh: Vec<Message> = rows
        .into_iter()
        .map(|r| special_msg(r.line))
        .filter(|m| !ch.messages.iter().any(|e| same(e, m)))
        .collect();
    ch.prepend(fresh);
}

/// the server's rule hits landed: any the local log doesn't already hold are
/// merged in by time (history, not news — nothing flashes) and the tab is
/// rebuilt from the log so they sit where they happened.
pub(crate) fn backfill_mentions(app: &mut App, hits: Vec<Mention>) {
    let mut fresh: Vec<Mention> = Vec::new();
    for m in hits {
        if silenced(app, &m) {
            continue;
        }
        let held = app
            .special
            .log
            .rows()
            .chain(fresh.iter())
            .any(|r| same_mention(r, &m));
        if !held {
            fresh.push(m);
        }
    }
    if fresh.is_empty() {
        return;
    }
    app.special.log.merge(fresh);
    rebuild(app);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::InputMode;
    use crate::{hsauth, picker};
    use heatsync_core::proto::{self, Event};
    use heatsync_core::room::RoomModes;
    use heatsync_core::streamev::StreamEvents;
    use heatsync_core::{edit, mock};

    /// an app with two real tabs, a mock feed and an in-memory mention log —
    /// nothing touches the network or ~/.config.
    pub(crate) fn app() -> App {
        let (hs_tx, hs_notes) = channel::<hsauth::Note>();
        let (emote_tx, emote_rx) = channel();
        let (hist_tx, hist_rx) = channel();
        let (pick_tx, pick_rx) = channel();
        App {
            channels: vec![
                Channel::new("x_7", Platform::Twitch, 50),
                Channel::new("ex_p5", Platform::Kick, 50),
            ],
            emotes: vec![EmoteSet::new().into(), EmoteSet::new().into()],
            globals: EmoteSet::new(),
            focus: 0,
            paused: false,
            yt_pace: Default::default(),
            feed: Feed::Mock(mock::Driver::new()),
            store: None,
            fb: None,
            mode: InputMode::Normal,
            input: String::new(),
            line: edit::Line::default(),
            drafts: Default::default(),
            status: None,
            said: Default::default(),
            out: None,
            twitch_tx: None,
            twitch_src: None,
            kick_src: None,
            twitch_notes: None,
            kick_tx: None,
            kick_notes: None,
            logins: None,
            hs: None,
            hs_tx,
            hs_notes,
            tab_pos: crate::config::TabPos::Top,
            manage_cursor: 0,
            completion: None,
            tab_list: false,
            live_heat: false,
            chatlog: Default::default(),
            holiday_first: false,
            marks: Default::default(),
            collapse_timeouts: true,
            event_light: true,
            inline: Default::default(),
            stamp_seconds: false,
            share_emotes: true,
            confirm_ban: true,
            ban_reasons: Vec::new(),
            show: Default::default(),
            crowd: Default::default(),
            modwatch: Default::default(),
            locks: Default::default(),
            ban_ask: None,
            nuke_ask: None,
            pin_ask: None,
            note_typed: Default::default(),
            lock_ask: None,
            found: crate::found::Found::new(true),
            emote_warm: crate::emotewarm::EmoteWarm::default(),
            picks: Default::default(),
            month: crate::clock::month_now,
            alerts: crate::alert::Alerts::default().plain(),
            tab_pick: None,
            me: Vec::new(),
            me_twitch: Vec::new(),
            me_kick: Vec::new(),
            me_yt: Vec::new(),
            names_rx: channel().1,
            names_tx: channel().0,
            usage: Default::default(),
            inventory: Vec::new(),
            inv_account: Vec::new(),
            device: Default::default(),
            suggest_mine: true,
            inv_rx: channel().1,
            inv_tx: channel().0,
            inv_due: std::time::Instant::now(),
            inv_busy: false,
            usage_tx: channel().0,
            stamps: false,
            twelve: false,
            big_lines: false,
            badges: crate::badgepics::BadgePics::new(true),
            zebra: false,
            tab_counter: Default::default(),
            colon_order: Default::default(),
            emoji_small: false,
            filters: Default::default(),
            people: Default::default(),
            notes: Default::default(),
            usercmds: Default::default(),
            rules: Default::default(),
            sync: crate::mutesync::pipe(),
            personal: Default::default(),
            tickets: Default::default(),
            title_sets: Default::default(),
            livepicks: Default::default(),
            livegifs: Default::default(),
            fev: Default::default(),
            streams: StreamEvents::new(),
            joins: Default::default(),
            events: Default::default(),
            rooms: RoomModes::new(),
            seen: Default::default(),
            paints: crate::paints::Paints::new(),
            heat: crate::userheat::UserHeat::new(),
            hidden_paints: Default::default(),
            acct_paints: Default::default(),
            previews: crate::preview::Previews::new(false),
            pin_tx: channel().0,
            pin_rx: channel().1,
            linked: Default::default(),
            preds: Default::default(),
            live_tabs: Default::default(),
            open_tx: channel().0,
            open_rx: channel().1,
            update: Default::default(),
            cursor: 0,
            count: 0,
            range: None,
            reply: None,
            view_h: std::cell::Cell::new(0),
            chat_body: Default::default(),
            hits: Default::default(),
            hints: false,
            mouse: false,
            mouse_pref: true,
            page_fit: Default::default(),
            settings: Default::default(),
            tour: Default::default(),
            search: Default::default(),
            thread: None,
            card: None,
            archive: None,
            emote_tx,
            emote_rx,
            hist_tx,
            hist_rx,
            picker: None,
            emote_list: crate::emotelist::State::new(),
            shelf: crate::shelf::State::default(),
            emote_menu: None,
            panel: Default::default(),
            refresh: crate::refresh::State::new(),
            pick_cache: picker::Cache(None),
            pick_tx,
            pick_rx,
            pick_inflight: false,
            special: State::with_log(mentions::Log::open(None)),
            vods: Default::default(),
            solo: None,
            unlinked: Default::default(),
        }
    }

    fn kinds(app: &App) -> Vec<TabKind> {
        app.channels.iter().map(|c| c.kind).collect()
    }

    fn ev(raw: &str) -> ChatEvent {
        match proto::parse(raw) {
            Event::Special(s) => ChatEvent::Special(s),
            Event::Echo(e) => ChatEvent::Echo(e),
            Event::DmMessage { from, place, line } => ChatEvent::DmMessage { from, place, line },
            Event::DmGone(id) => ChatEvent::DmGone(id),
            Event::DmTyping(id) => ChatEvent::DmTyping(id),
            Event::FeedHeat { id, heat } => ChatEvent::FeedHeat { id, heat },
            Event::FeedHidden { id } => ChatEvent::FeedHidden { id },
            Event::FeedDeleted { id } => ChatEvent::FeedDeleted { id },
            Event::FeedEdit { id, text, emotes } => ChatEvent::FeedEdit { id, text, emotes },
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn an_updated_row_moves_its_text_and_its_heat_and_nothing_else() {
        let mut a = app();
        let i = add(&mut a, TabKind::Feed);
        for id in ["a1", "b2"] {
            let raw = format!(
                r#"{{"type":"new-message","base36_id":"{id}","content":"old","username":"u","is_op":true,"heat":1}}"#
            );
            event(&mut a, ev(&raw));
        }
        let evs = |raw: &str| match proto::parse(raw) {
            Event::Batch(es) => es,
            e => vec![e],
        };
        let push = |a: &mut App, raw: &str| {
            for e in evs(raw) {
                let ce = match e {
                    Event::FeedHeat { id, heat } => ChatEvent::FeedHeat { id, heat },
                    Event::FeedEdit { id, text, emotes } => {
                        ChatEvent::FeedEdit { id, text, emotes }
                    }
                    e => panic!("{e:?}"),
                };
                event(a, ce);
            }
        };
        let row = |a: &App, id: &str| {
            let m = a.channels[i]
                .messages
                .iter()
                .find(|m| m.id.as_deref() == Some(id))
                .unwrap();
            (m.text.clone(), m.heat)
        };
        // the whole row came: its text and its heat, on the one row it names
        push(
            &mut a,
            r#"{"type":"message-updated","data":{"base36_id":"b2","content":"new","heat":42,"reply_count":9}}"#,
        );
        assert_eq!(
            (row(&a, "a1"), row(&a, "b2")),
            (("old".into(), 1.0), ("new".into(), 42.0))
        );
        // numbers alone (no text) still move the heat; a text alone leaves it
        push(
            &mut a,
            r#"{"type":"message-updated","base36_id":"a1","heat":7}"#,
        );
        push(
            &mut a,
            r#"{"type":"message-updated","base36_id":"b2","content":"newer"}"#,
        );
        assert_eq!(
            (row(&a, "a1"), row(&a, "b2")),
            (("old".into(), 7.0), ("newer".into(), 42.0))
        );
        // junk heat and no id change nothing
        for raw in [
            r#"{"type":"message-updated","base36_id":"a1","heat":-5}"#,
            r#"{"type":"message-updated","base36_id":"a1","heat":"hot"}"#,
            r#"{"type":"message-updated","heat":9}"#,
        ] {
            assert_eq!(proto::parse(raw), Event::Ignore, "{raw}");
        }
    }

    #[test]
    fn an_edit_push_rewrites_the_matching_feed_row_only() {
        let mut a = app();
        let i = add(&mut a, TabKind::Feed);
        for id in ["a1", "b2"] {
            let raw = format!(
                r#"{{"type":"new-message","base36_id":"{id}","content":"old","username":"u","is_op":true}}"#
            );
            event(&mut a, ev(&raw));
        }
        event(
            &mut a,
            ev(
                r##"{"type":"message-edited","message_id":"b2","content":"new Pog",
                "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp"}}}"##,
            ),
        );
        let m = &a.channels[i].messages;
        assert_eq!((m[0].text.as_str(), m[0].emotes.is_some()), ("old", false));
        assert_eq!(
            (m[1].text.as_str(), m[1].emotes.is_some()),
            ("new Pog", true)
        );
        // a later edit without refs drops them; an unknown id changes nothing
        event(
            &mut a,
            ev(r#"{"type":"message-updated","base36_id":"b2","content":"plain"}"#),
        );
        event(
            &mut a,
            ev(r#"{"type":"message-edited","message_id":"zz","content":"ghost"}"#),
        );
        let m = &a.channels[i].messages;
        assert_eq!(
            (m[1].text.as_str(), m[1].emotes.is_some()),
            ("plain", false)
        );
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn refetches_are_rate_limited() {
        let mut slot = None;
        assert!(refetch_due(&mut slot));
        assert!(!refetch_due(&mut slot), "a push flood is one request");
        slot = Some(Instant::now() - REFETCH_GAP - Duration::from_millis(1));
        assert!(refetch_due(&mut slot));
    }

    #[test]
    fn account_changed_refetches_my_names_once() {
        use crate::hsauth::testkit::{client as fake_client, Fake};
        let f = Fake::new(vec![Ok((
            200,
            serde_json::json!({"twitch": {"login": "newme"}, "kick": {"linked": false}}),
        ))]);
        let mut a = app();
        let (tx, rx) = channel();
        a.names_tx = tx;
        a.hs = Some(fake_client(&f));
        // the demo never calls out
        account_changed(&mut a);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        account_changed(&mut a);
        account_changed(&mut a); // inside the gap: no second call
        let names = rx.recv_timeout(Duration::from_secs(2)).expect("names");
        assert_eq!(names, vec![(Platform::Twitch, "newme".to_string())]);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    // a mod's warning reaches the status line with its reason
    #[test]
    fn a_mods_warning_is_said_with_its_reason() {
        let mut a = app();
        a.status = None;
        warned(&mut a, "be nice");
        assert_eq!(a.status.as_deref(), Some("a mod warned you: be nice"));
    }

    fn drained_until(a: &mut App, done: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while !done(a) {
            crate::mutesync::drain(a);
            assert!(t.elapsed() < Duration::from_secs(5), "never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // a site setting the terminal has an equal of is read again and only what the account moved is taken in;
    // a patch of anything else reads nothing; a burst is one read
    #[test]
    fn a_site_setting_with_an_equal_here_is_read_again_and_a_local_toggle_stays() {
        use crate::hsauth::testkit::{client as fake_client, Fake};
        let said = || {
            Ok((
                200,
                serde_json::json!({"settings": {"alternatingLines": true}}),
            ))
        };
        let f = Fake::new(vec![said(), said()]);
        let mut a = app();
        a.hs = Some(fake_client(&f));
        a.zebra = false;
        settings_patched(&mut a, &["showNamePaints".to_string()]);
        std::thread::sleep(Duration::from_millis(40));
        assert!(
            f.seen.lock().unwrap().is_empty(),
            "no equal here: nothing read"
        );
        settings_patched(&mut a, &["alternatingLines".to_string()]);
        for _ in 0..5 {
            settings_patched(&mut a, &["alternatingLines".to_string()]);
        }
        drained_until(&mut a, |a| a.zebra);
        assert_eq!(f.seen.lock().unwrap().len(), 1, "a burst is one read");
        // toggled here since: the account still says the same, so the toggle stands
        a.zebra = false;
        a.special.settings_at = None;
        settings_patched(&mut a, &["alternatingLines".to_string()]);
        let t = Instant::now();
        while f.seen.lock().unwrap().len() < 2 {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(60));
        crate::mutesync::drain(&mut a);
        assert!(!a.zebra, "the account did not change its word");
    }

    // the socket came back after a drop: the account's lists are read again, the emotes wait for the version, and a
    // flapping socket does not turn that into a request storm
    #[test]
    fn a_comeback_reads_the_account_again_once_per_gap() {
        use crate::hsauth::testkit::{client as fake_client, Fake};
        let f = Fake::new((0..24).map(|_| Ok((200, serde_json::json!({})))).collect());
        let mut a = app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(fake_client(&f));
        a.inv_due = Instant::now() + Duration::from_secs(300);
        account_catch_up(&mut a);
        // the emotes wait for the server's `emotes:ver` (or its fallback read after the wait), not a read per comeback
        assert!(
            a.special.ver_wait.is_some(),
            "your emotes wait for the version"
        );
        assert!(a.inv_due > Instant::now(), "and no read is asked meanwhile");
        let want = [
            "/api/cli/mutes",
            "/api/cli/blocks",
            "/api/cli/ping-ignores",
            "/api/cli/settings",
            "/api/cli/emote-blocks",
            "/api/cli/following",
        ];
        let paths = |f: &std::sync::Arc<Fake>| -> Vec<String> {
            f.seen.lock().unwrap().iter().map(|s| s.1.clone()).collect()
        };
        let t = Instant::now();
        while !want
            .iter()
            .all(|w| paths(&f).iter().any(|p| p.ends_with(w)))
        {
            assert!(
                t.elapsed() < Duration::from_secs(5),
                "a list was never read: {:?}",
                paths(&f)
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(60));
        let n = paths(&f).len();
        account_catch_up(&mut a);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(paths(&f).len(), n, "a flap inside the gap reads nothing");
        // no login: nothing at all
        a.hs = None;
        a.special.catch_at = None;
        account_catch_up(&mut a);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(paths(&f).len(), n);
    }

    fn mention_of(chan: &str, user: &str) -> Mention {
        Mention {
            platform: Platform::Twitch,
            channel: chan.into(),
            user: user.into(),
            color: None,
            text: "hey me".into(),
            id: None,
            at: 0,
            emotes: Vec::new(),
        }
    }

    #[test]
    fn mention_rows_carry_platform_and_origin_tags() {
        let m = mention_msg(&Mention {
            platform: Platform::Kick,
            channel: "x_7".into(),
            user: "bob".into(),
            color: None,
            text: "hey".into(),
            id: None,
            at: 0,
            emotes: Vec::new(),
        });
        assert_eq!(m.tags[0].kind, TagKind::Platform);
        assert_eq!(m.tags[1], Tag::new("[x_7]", TagKind::Origin));
        assert_eq!(m.platform, Platform::Kick);
    }

    #[test]
    fn tabs_pin_left_in_kind_order_and_focus_follows_the_same_tab() {
        let mut a = app();
        a.focus = 1; // ex_p5
        open(&mut a, TabKind::Whispers);
        assert_eq!(a.focus, 0, "opening focuses the new tab");
        a.focus = 1; // x_7, right after whispers
        add(&mut a, TabKind::Mentions);
        assert_eq!(
            kinds(&a),
            vec![
                TabKind::Whispers,
                TabKind::Mentions,
                TabKind::Channel,
                TabKind::Channel
            ]
        );
        assert_eq!(a.channels[a.focus].name, "x_7", "focus kept its tab");
        add(&mut a, TabKind::Feed);
        assert_eq!(
            kinds(&a)[..3],
            [TabKind::Feed, TabKind::Whispers, TabKind::Mentions]
        );
        assert_eq!(a.channels[a.focus].name, "x_7");
        assert_eq!(a.emotes.len(), a.channels.len(), "emote sets stay aligned");
    }

    // the row reads `feed  whispers  tab1  tab2`: the feed is the leftmost tab, whichever opened first
    #[test]
    fn the_feed_pins_first_left_of_whispers_and_the_channels() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        add(&mut a, TabKind::Feed);
        assert_eq!(
            kinds(&a),
            vec![
                TabKind::Feed,
                TabKind::Whispers,
                TabKind::Channel,
                TabKind::Channel
            ]
        );
        assert_eq!(a.channels[2].name, "x_7");
        // and the saved set restores into the same row
        let mut b = app();
        restore(&mut b, &[TabKind::Feed, TabKind::Whispers]);
        assert_eq!(kinds(&b)[..2], [TabKind::Feed, TabKind::Whispers]);
    }

    // `x` on the feed is the person's word: the save says so and the next start does not bring it back
    #[test]
    fn a_closed_feed_stays_closed_through_the_save_and_the_next_start() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut a = app();
        let mut cfg = crate::config::parse("");
        cfg.seed_feed();
        restore(&mut a, &cfg.special);
        a.focus = find(&a, TabKind::Feed).expect("the feed is open");
        assert!(crate::persisted(&a).special.contains(&TabKind::Feed));
        crate::input::handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        );
        assert!(find(&a, TabKind::Feed).is_none(), "x closed it");
        let saved = crate::persisted(&a);
        assert!(saved.special.is_empty() && saved.feed_seeded);
        let mut next = crate::config::parse(&crate::config::render(&saved));
        next.seed_feed();
        assert!(!next.special.contains(&TabKind::Feed));
        let mut b = app();
        restore(&mut b, &next.special);
        assert!(find(&b, TabKind::Feed).is_none());
    }

    // the mentions tab is there from the first run, left of whispers and the rooms, and lands a ping from any room
    #[test]
    fn a_fresh_start_opens_mentions_and_a_ping_from_any_room_lands_in_it_with_its_room() {
        let mut a = app();
        let mut cfg = crate::config::parse("");
        cfg.seed_feed();
        cfg.seed_mentions();
        restore(&mut a, &cfg.special);
        assert_eq!(
            kinds(&a),
            vec![
                TabKind::Feed,
                TabKind::Mentions,
                TabKind::Channel,
                TabKind::Channel
            ]
        );
        a.focus = find(&a, TabKind::Channel).unwrap_or(2);
        let mut m = mention_of("ex_p5", "bob");
        m.platform = Platform::Kick;
        mention(&mut a, m, true);
        let i = find(&a, TabKind::Mentions).expect("mentions is open");
        assert_eq!(a.channels[i].messages.len(), 1);
        assert_eq!(a.channels[i].unread(), heatsync_core::Unread::Ping);
        let line = &a.channels[i].messages[0];
        assert_eq!(line.tags[1], Tag::new("[ex_p5]", TagKind::Origin));
        assert_eq!(line.platform, Platform::Kick);
    }

    // `x` on mentions is the person's word: the save says so and the next start does not bring it back
    #[test]
    fn a_closed_mentions_tab_stays_closed_through_the_save_and_the_next_start() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut a = app();
        let mut cfg = crate::config::parse("");
        cfg.seed_mentions();
        restore(&mut a, &cfg.special);
        a.focus = find(&a, TabKind::Mentions).expect("mentions is open");
        crate::input::handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        );
        assert!(find(&a, TabKind::Mentions).is_none(), "x closed it");
        let saved = crate::persisted(&a);
        assert!(!saved.special.contains(&TabKind::Mentions) && saved.mentions_seeded);
        let mut next = crate::config::parse(&crate::config::render(&saved));
        next.seed_mentions();
        assert!(!next.special.contains(&TabKind::Mentions));
    }

    // the whispers tab is there from the first run, between the feed and mentions, as in the desktop app
    #[test]
    fn a_fresh_start_opens_whispers_between_the_feed_and_mentions() {
        let mut a = app();
        let mut cfg = crate::config::parse("");
        cfg.seed_feed();
        cfg.seed_mentions();
        cfg.seed_whispers();
        restore(&mut a, &cfg.special);
        assert_eq!(
            kinds(&a),
            vec![
                TabKind::Feed,
                TabKind::Whispers,
                TabKind::Mentions,
                TabKind::Channel,
                TabKind::Channel
            ]
        );
    }

    // `x` on whispers is the person's word: the save says so and the next start does not bring it back
    #[test]
    fn a_closed_whispers_tab_stays_closed_through_the_save_and_the_next_start() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut a = app();
        let mut cfg = crate::config::parse("");
        cfg.seed_whispers();
        restore(&mut a, &cfg.special);
        a.focus = find(&a, TabKind::Whispers).expect("whispers is open");
        crate::input::handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        );
        assert!(find(&a, TabKind::Whispers).is_none(), "x closed it");
        let saved = crate::persisted(&a);
        assert!(!saved.special.contains(&TabKind::Whispers) && saved.whispers_seeded);
        let mut next = crate::config::parse(&crate::config::render(&saved));
        next.seed_whispers();
        assert!(!next.special.contains(&TabKind::Whispers));
    }

    // signed out, the open whispers tab says what fills it and the command that starts it, not a blank
    #[test]
    fn an_empty_whispers_tab_with_no_login_says_what_fills_it() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        let say = crate::convos::signed_out(&a).expect("the line");
        assert!(
            say.contains("whispers") && say.contains("heatsync-tui login"),
            "{say}"
        );
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 10)).unwrap();
        t.draw(|f| crate::draw::ui(f, &a)).unwrap();
        let b = t.backend().buffer();
        let all: String = (0..10)
            .flat_map(|y| (0..100).map(move |x| (x, y)))
            .map(|(x, y)| b[(x, y)].symbol())
            .collect();
        assert!(all.contains(say), "drawn on the tab");
        // not on another tab
        a.focus = a.channels.len() - 1;
        assert_eq!(crate::convos::signed_out(&a), None);
    }

    #[test]
    fn opening_twice_focuses_the_existing_tab() {
        let mut a = app();
        open(&mut a, TabKind::Feed);
        a.focus = 2;
        open(&mut a, TabKind::Feed);
        assert_eq!(a.channels.len(), 3);
        assert_eq!(a.focus, 0);
    }

    #[test]
    fn mentions_are_logged_even_with_the_tab_closed_and_flag_it_when_open() {
        let mut a = app();
        mention(&mut a, mention_of("x_7", "bob"), true);
        assert_eq!(a.special.log.rows().count(), 1);
        // opening replays the log without marking it unread
        open(&mut a, TabKind::Mentions);
        assert_eq!(a.channels[0].messages.len(), 1);
        assert_eq!(a.channels[0].unread(), heatsync_core::Unread::None);
        // a new one while another tab is focused pings the tab
        a.focus = 1;
        mention(&mut a, mention_of("ex_p5", "al"), true);
        assert_eq!(a.channels[0].messages.len(), 2);
        assert_eq!(a.channels[0].unread(), heatsync_core::Unread::Ping);
        assert_eq!(a.special.log.rows().count(), 2);
    }

    #[test]
    fn a_ping_and_its_rule_match_are_one_row() {
        let mut a = app();
        open(&mut a, TabKind::Mentions);
        // live ping (has the id), then the server's match with a cut snippet
        let mut live = mention_of("x_7", "Bob");
        live.text = "hey me_own look at this".into();
        live.id = Some("m1".into());
        mention(&mut a, live, true);
        let mut rule = mention_of("x_7", "bob");
        rule.text = "hey me_own look".into();
        mention(&mut a, rule.clone(), true);
        assert_eq!(a.channels[0].messages.len(), 1, "snippet dedupe");
        assert_eq!(a.special.log.rows().count(), 1);
        // same id wins even when the text differs
        let mut other = mention_of("ex_p5", "al");
        other.id = Some("m1".into());
        mention(&mut a, other, true);
        assert_eq!(a.channels[0].messages.len(), 1);
        // a different message from the same user is a new row
        let mut next = mention_of("x_7", "bob");
        next.text = "totally different".into();
        mention(&mut a, next, true);
        assert_eq!(a.channels[0].messages.len(), 2);
        // outside the window the same text counts again
        a.special.recent.clear();
        mention(&mut a, rule, true);
        assert_eq!(a.channels[0].messages.len(), 3);
    }

    pub(crate) fn follow_ev(chan: &str, what: &str, at_ms: u64) -> (ChatLine, u64) {
        let raw = format!(
            r##"{{"type":"follow:history","events":[{{"type":"follow:stream:online","platform":"twitch","channel":"{chan}","game":"{what}","color":"#ff0000","time":{at_ms}}}]}}"##
        );
        match proto::parse(&raw) {
            Event::FollowHistory(mut h) => h.remove(0),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn the_mentions_tab_holds_only_pings_never_a_went_live_row_from_any_source() {
        use heatsync_core::proto::ChatLine;
        let mut a = app();
        add(&mut a, TabKind::Mentions);
        let m = find(&a, TabKind::Mentions).unwrap();
        mention(&mut a, mention_of("x_7", "al"), false);
        assert_eq!(a.channels[m].messages.len(), 1);
        let room = a
            .channels
            .iter()
            .position(|c| c.kind == TabKind::Channel)
            .unwrap();
        let rows = |a: &App, i: usize| {
            a.channels[i]
                .messages
                .iter()
                .filter(|m| crate::streamrow::is_row(m))
                .count()
        };
        let line = |chan: &str, follow: bool| -> ChatLine {
            let (mut l, _) = follow_ev(chan, "Doom", 1_000);
            l.stream.as_mut().unwrap().follow = follow;
            l
        };
        a.focus = room;
        // a followed channel's frame (the server's, or the device poller's: both go through take_line)
        crate::feed::take_line(&mut a, line("c_7", true), 1);
        // a joined room's own frame
        let mut own = line("x_7", false);
        own.id = Some("own".into());
        crate::feed::take_line(&mut a, own, 2);
        // the server's replay of the last day
        follow_history(&mut a, vec![follow_ev("c_7", "Halo", 98_000_000)]);
        // the rows are inline in chat, as before
        assert_eq!(rows(&a, room), 2, "{:?}", a.channels[room].messages.len());
        // and the mentions tab is still only the ping, also after it is rebuilt from the log
        assert_eq!(a.channels[m].messages.len(), 1);
        assert_eq!(
            a.channels[m].unread(),
            heatsync_core::Unread::Ping,
            "lit by the ping only"
        );
        rebuild(&mut a);
        assert_eq!(a.channels[m].messages.len(), 1);
        assert!(a.channels[m].messages.iter().all(|x| x.note.is_none()));
    }

    #[test]
    fn a_rebuilt_mentions_tab_leaves_the_message_cursor_on_a_real_line() {
        let mut a = app();
        let mut m = Mention {
            platform: Platform::Twitch,
            channel: "x_7".into(),
            user: "u".into(),
            color: None,
            text: "one @me".into(),
            id: None,
            at: 1_000,
            emotes: Vec::new(),
        };
        a.special.log.push(m.clone());
        m.at = 2_000;
        m.text = "two @me".into();
        a.special.log.push(m);
        add(&mut a, TabKind::Mentions);
        let i = find(&a, TabKind::Mentions).unwrap();
        a.focus = i;
        a.mode = InputMode::Cursor;
        a.cursor = 9_999; // parked on a line of the tab as it was before
        rebuild(&mut a);
        let ch = &a.channels[i];
        assert_eq!(a.mode, InputMode::Cursor);
        let at = scroll::index_of(ch.seq, ch.messages.len(), a.cursor);
        assert_eq!(at, Some(ch.messages.len() - 1), "on the newest line");
    }

    #[test]
    fn enter_jumps_to_the_newest_mentions_source_tab() {
        let mut a = app();
        open(&mut a, TabKind::Mentions);
        enter(&mut a);
        assert_eq!(a.status.as_deref(), Some("no mentions yet"));
        mention(&mut a, mention_of("ex_p5", "bob"), true); // twitch/ex_p5 isn't open
        a.focus = 0;
        enter(&mut a);
        assert_eq!(a.focus, 0);
        assert_eq!(a.status.as_deref(), Some("not open: ex_p5"));
        mention(&mut a, mention_of("x_7", "al"), true);
        enter(&mut a);
        assert_eq!(a.channels[a.focus].name, "x_7");
        // Enter elsewhere does nothing
        let at = a.focus;
        enter(&mut a);
        assert_eq!(a.focus, at);
    }

    #[test]
    fn a_server_rule_match_from_a_noping_or_blocked_person_is_dropped_everywhere() {
        let mut a = app();
        open(&mut a, TabKind::Mentions);
        a.people.noping("twitch:amy");
        a.people.block("twitch:troll");
        a.alerts.bell = crate::alert::Bell::Always;
        for who in ["amy", "troll"] {
            let raw = format!(
                r##"{{"type":"mention:rule-match","ruleId":1,"pattern":"p","channel":"x_7",
            "platform":"twitch","username":"{who}","snippet":"yo","url":"u"}}"##
            );
            event(&mut a, ev(&raw));
        }
        assert_eq!(a.channels[0].messages.len(), 0, "no row in the tab");
        assert_eq!(a.special.log.rows().count(), 0, "none kept");
        assert!(a.alerts.take().is_empty(), "no bell");
        // a history fill leaves them out too, and keeps everyone else
        backfill_mentions(
            &mut a,
            vec![mention_of("x_7", "amy"), mention_of("x_7", "bob")],
        );
        assert_eq!(
            a.special
                .log
                .rows()
                .map(|m| m.user.as_str())
                .collect::<Vec<_>>(),
            ["bob"]
        );
    }

    #[test]
    fn a_muted_tab_lights_its_row_and_lands_the_mention_but_rings_nothing() {
        let mut a = app();
        open(&mut a, TabKind::Mentions);
        a.alerts.bell = crate::alert::Bell::Always;
        a.alerts.quiet.insert("twitch:x_7".into());
        mention(&mut a, mention_of("x_7", "bob"), true);
        assert_eq!(a.special.log.rows().count(), 1, "kept");
        assert!(a
            .channels
            .iter()
            .any(|c| c.kind == TabKind::Mentions && !c.messages.is_empty()));
        assert!(a.alerts.take().is_empty(), "no bell, flash or notification");
        // the tab loud again: the next one rings
        a.alerts.quiet.clear();
        let mut other = mention_of("x_7", "amy");
        other.text = "something else".into();
        mention(&mut a, other, true);
        assert!(a.alerts.take().contains(&0x07));
    }

    #[test]
    fn server_rule_matches_become_mentions() {
        let mut a = app();
        open(&mut a, TabKind::Mentions);
        event(
            &mut a,
            ev(
                r##"{"type":"mention:rule-match","ruleId":1,"pattern":"p","channel":"x_7",
            "platform":"twitch","username":"bob","snippet":"yo","url":"u"}"##,
            ),
        );
        assert_eq!(a.channels[0].messages.len(), 1);
        assert_eq!(a.special.log.rows().count(), 1);
    }

    #[test]
    fn feed_rows_update_in_place_and_dedupe() {
        let mut a = app();
        open(&mut a, TabKind::Feed);
        let row = r##"{"type":"new-message","base36_id":"0a","content":"hi","username":"u","heat":3,"is_op":true}"##;
        event(&mut a, ev(row));
        event(&mut a, ev(row)); // same id twice → one row
        assert_eq!(a.channels[0].messages.len(), 1);
        assert_eq!(a.channels[0].messages[0].heat, 3.0);
        event(
            &mut a,
            ev(r#"{"type":"heat:updated","messageId":"0a","newHeat":88}"#),
        );
        assert_eq!(a.channels[0].messages[0].heat, 88.0);
        event(&mut a, ev(r#"{"type":"message:hidden","id":"0a"}"#));
        assert_eq!(a.channels[0].messages[0].gone.as_deref(), Some("hidden"));
        // a post its author (or the site) deleted is struck where it stood
        let other = r##"{"type":"new-message","base36_id":"0b","content":"oops","username":"u"}"##;
        event(&mut a, ev(other));
        event(
            &mut a,
            ev(r#"{"type":"message-deleted","message_id":"0b"}"#),
        );
        assert_eq!(a.channels[0].messages[1].gone.as_deref(), Some("deleted"));
        // the author rides to the row: what tells your own post
        let mine = r##"{"type":"new-message","base36_id":"0c","content":"mine","username":"me","user_id":"u_me"}"##;
        event(&mut a, ev(mine));
        assert_eq!(a.channels[0].messages[2].extra.author, "u_me");
        // heat / hidden for an unknown row are no-ops
        event(
            &mut a,
            ev(r#"{"type":"heat:updated","messageId":"zz","newHeat":1}"#),
        );
    }

    #[test]
    fn rows_for_a_closed_tab_are_dropped() {
        let mut a = app();
        event(
            &mut a,
            ev(r#"{"type":"new-message","base36_id":"0a","content":"hi","username":"u"}"#),
        );
        event(
            &mut a,
            ev(r#"{"type":"whisper:new","from_display_name":"B","content":"x"}"#),
        );
        assert_eq!(a.channels.len(), 2);
    }

    fn who(id: &str, login: &str, dm: bool) -> Contact {
        Contact {
            name: login.into(),
            login: login.into(),
            id: id.into(),
            dm,
        }
    }

    fn said(a: &App, text: &str) -> Vec<Message> {
        a.channels[0]
            .messages
            .iter()
            .filter(|m| m.text == text)
            .cloned()
            .collect()
    }

    // a dm said from the site's dm page is told as `dm:message` alone; the older route tells that frame and
    // `dm:new` for one message, and the history read tells it a third time: one stored message is one line
    #[test]
    fn a_dm_from_the_site_page_shows_once_however_many_frames_tell_it() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.focus = 1;
        a.special.my_id = Some("u_me".into());
        let thread = r#"{"type":"dm:message","threadId":"4","message":{"id":"51","sender_id":"u_12",
            "content":"from the site","sender_username":"cat","sender_display_name":"Cat"}}"#;
        let old = r#"{"type":"dm:new","id":"51","from_user_id":"u_12","from_display_name":"Cat","content":"from the site"}"#;
        event(&mut a, ev(thread));
        event(&mut a, ev(old));
        event(&mut a, ev(thread));
        assert_eq!(said(&a, "from the site").len(), 1);
        assert!(a
            .special
            .last_from
            .as_ref()
            .is_some_and(|c| c.id == "u_12" && c.dm));
        assert_eq!(a.channels[0].unread(), heatsync_core::Unread::Ping);
        // the history read that lands after is not a second line either
        let Event::Special(line) = proto::parse(old) else {
            panic!("a dm row")
        };
        let row = Row { at: 1, line };
        backfill_whispers(&mut a, vec![row]);
        assert_eq!(said(&a, "from the site").len(), 1);
    }

    // a message that is yours (sent from another device, told to every socket of yours) names no one it went
    // to: it is not drawn as if it came from you to yourself
    #[test]
    fn a_thread_message_of_your_own_is_not_drawn_as_theirs() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.special.my_id = Some("u_me".into());
        event(
            &mut a,
            ev(
                r#"{"type":"dm:message","threadId":"4","message":{"id":"52","sender_id":"u_me",
            "content":"mine","sender_username":"me"}}"#,
            ),
        );
        assert!(said(&a, "mine").is_empty());
    }

    // your own message in a thread of two, said on the site (where no `dm:sent` is told), names the other
    // member: it is your line to that person, once, quietly. nobody guessed: an unknown person waits
    #[test]
    fn your_own_site_dm_names_its_person_and_draws_as_your_line() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.focus = 1;
        a.special.my_id = Some("u_me".into());
        talk::learn(&mut a, who("u_7", "cat", true));
        let mine = |to: &str| {
            format!(
                r#"{{"type":"dm:message","threadId":"4","message":{{"id":"60","sender_id":"u_me",
            "content":"from my laptop","sender_username":"me","is_group":false,"to_user_id":"{to}"}}}}"#
            )
        };
        event(&mut a, ev(&mine("u_7")));
        event(&mut a, ev(&mine("u_7")));
        let rows = said(&a, "from my laptop");
        assert_eq!(rows.len(), 1, "once, however often it is told");
        assert_eq!(rows[0].user, "you");
        assert!(rows[0].tags[0].text.contains("cat"), "{:?}", rows[0].tags);
        assert_eq!(
            a.channels[0].unread(),
            heatsync_core::Unread::None,
            "no mark for your own"
        );
        // to a person we do not know yet: held until learned, never drawn to someone else
        event(
            &mut a,
            ev(&mine("u_99")
                .replace("\"60\"", "\"61\"")
                .replace("laptop", "tablet")),
        );
        assert!(said(&a, "from my tablet").is_empty());
        talk::learn(&mut a, who("u_99", "dog", true));
        let rows = said(&a, "from my tablet");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].tags[0].text.contains("dog"));
    }

    // a group's line is drawn under the group's tag, teaches no contact, rings like a whisper, and is nobody's
    // `/r`: asking says why
    #[test]
    fn a_group_message_is_the_groups_never_a_personal_dm_and_slash_r_says_so() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.focus = 1;
        a.special.my_id = Some("u_me".into());
        let group = |id: &str, from: &str, text: &str| {
            format!(
                r#"{{"type":"dm:message","threadId":"8","message":{{"id":"{id}","sender_id":"{from}",
            "content":"{text}","sender_username":"cat","sender_display_name":"Cat","is_group":true,
            "thread_name":"the crew","to_user_id":null}}}}"#
            )
        };
        event(&mut a, ev(&group("70", "u_12", "hello all")));
        event(&mut a, ev(&group("70", "u_12", "hello all")));
        let rows = said(&a, "hello all");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tags[0].kind, TagKind::Group);
        assert!(rows[0].tags[0].text.contains("the crew"));
        // the line knows its thread: r on it answers the group
        assert_eq!(rows[0].extra.dm_thread, "8");
        assert_eq!(
            crate::input::group_prefill(&rows[0]).as_deref(),
            Some("/group #8 ")
        );
        assert!(
            a.special.contacts.is_empty(),
            "the sender is not made a dm contact"
        );
        assert!(a.special.last_from.is_none());
        assert_eq!(a.channels[0].unread(), heatsync_core::Unread::Ping);
        assert!(!talk::reply(&mut a, "ok"), "nothing is sent");
        assert!(a.status.as_deref().unwrap().contains("group"));
        // your own line in the group: yours, in the group's tag
        event(&mut a, ev(&group("71", "u_me", "me too")));
        let rows = said(&a, "me too");
        assert_eq!(
            (rows[0].user.as_str(), rows[0].tags[0].kind),
            ("you", TagKind::Group)
        );
        // a person's dm after it is answerable again
        event(
            &mut a,
            ev(
                r#"{"type":"dm:message","threadId":"4","message":{"id":"72","sender_id":"u_12",
            "content":"psst","sender_username":"cat","is_group":false,"to_user_id":"u_me"}}"#,
            ),
        );
        assert!(a.special.last_from.is_some());
        assert!(!a.special.group_last);
    }

    // a frame that names no thread kind (an older server) behaves as before: a message from someone else is
    // their dm to you, yours is skipped
    #[test]
    fn a_thread_message_with_no_thread_fields_behaves_as_it_always_did() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.special.my_id = Some("u_me".into());
        event(
            &mut a,
            ev(
                r#"{"type":"dm:message","threadId":"4","message":{"id":"80","sender_id":"u_12",
            "content":"theirs","sender_username":"cat"}}"#,
            ),
        );
        event(
            &mut a,
            ev(
                r#"{"type":"dm:message","threadId":"4","message":{"id":"81","sender_id":"u_me",
            "content":"mine","sender_username":"me"}}"#,
            ),
        );
        assert_eq!(said(&a, "theirs")[0].tags[0].kind, TagKind::Dm);
        assert!(said(&a, "mine").is_empty());
    }

    // a dm deleted by either person leaves a mark where the line was, on every row that told it
    #[test]
    fn a_deleted_dm_is_struck_in_the_whispers_tab() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.special.my_id = Some("u_me".into());
        for (id, text) in [("51", "keep"), ("52", "gone")] {
            let raw = format!(
                r#"{{"type":"dm:message","threadId":"4","message":{{"id":"{id}","sender_id":"u_12",
                "content":"{text}","sender_username":"cat"}}}}"#
            );
            event(&mut a, ev(&raw));
        }
        event(
            &mut a,
            ev(r#"{"type":"dm:message-deleted","threadId":"4","messageId":"52"}"#),
        );
        assert_eq!(said(&a, "keep")[0].gone, None);
        assert_eq!(said(&a, "gone")[0].gone.as_deref(), Some("deleted"));
    }

    // a whisper or dm of yours, told back by the server (from the site, another device, or this one), is a line
    // in the whispers tab: yours, tagged with who it went to, once however often it is told, with no bell and
    // no unread mark
    #[test]
    fn a_send_of_yours_draws_once_in_the_whispers_tab_quietly() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.focus = 1;
        a.alerts =
            crate::alert::Alerts::from_config(crate::alert::Bell::Always, false, false).plain();
        talk::learn(&mut a, who("42", "bob", false));
        talk::learn(&mut a, who("u_7", "cat", true));
        let w = r#"{"type":"whisper:sent","id":91,"to_twitch_id":"42","content":"from my phone"}"#;
        event(&mut a, ev(w));
        let rows = said(&a, "from my phone");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].user, tr("social.you"));
        assert_eq!(rows[0].tags[0].text, "[whisper ► bob]");
        assert_eq!(rows[0].tags[0].kind, TagKind::Whisper);
        assert_eq!(
            a.channels[0].unread(),
            heatsync_core::Unread::None,
            "no badge for what you said"
        );
        assert!(a.alerts.take().is_empty(), "no bell");
        event(&mut a, ev(w));
        assert_eq!(
            said(&a, "from my phone").len(),
            1,
            "the same row told again is the same line"
        );
        let again =
            r#"{"type":"whisper:sent","id":92,"to_twitch_id":"42","content":"from my phone"}"#;
        event(&mut a, ev(again));
        assert_eq!(
            said(&a, "from my phone").len(),
            2,
            "the same words said twice are two lines"
        );
        event(
            &mut a,
            ev(r#"{"type":"dm:sent","id":"5","to_user_id":"u_7","content":"yo cat"}"#),
        );
        let dm = said(&a, "yo cat");
        assert_eq!((dm.len(), dm[0].tags[0].text.as_str()), (1, "[DM ► cat]"));
        assert_eq!(dm[0].tags[0].kind, TagKind::Dm);
        // the same digits on the other wire are someone else
        event(
            &mut a,
            ev(r#"{"type":"dm:sent","id":"6","to_user_id":"42","content":"wrong wire"}"#),
        );
        assert!(said(&a, "wrong wire").is_empty());
    }

    // a send made here is told back before the answer that teaches this app who it went to: the echo waits for
    // that and draws then, once. a stranger nobody teaches is left to the history read, under no made-up name.
    // no whispers tab, nothing drawn and nothing held
    #[test]
    fn an_echo_for_somebody_not_known_yet_waits_to_learn_them() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        let first = r#"{"type":"whisper:sent","id":1,"to_twitch_id":"77","content":"first hello"}"#;
        event(&mut a, ev(first));
        assert!(
            said(&a, "first hello").is_empty(),
            "nobody known: no made-up name"
        );
        talk::learn(&mut a, who("77", "newbie", false));
        let rows = said(&a, "first hello");
        assert_eq!(
            (rows.len(), rows[0].tags[0].text.as_str()),
            (1, "[whisper ► newbie]")
        );
        talk::learn(&mut a, who("77", "newbie", false));
        assert_eq!(
            said(&a, "first hello").len(),
            1,
            "learned again: not drawn again"
        );
        for n in 0..12 {
            let raw = format!(
                r#"{{"type":"whisper:sent","id":{},"to_twitch_id":"9","content":"s{n}"}}"#,
                100 + n
            );
            event(&mut a, ev(&raw));
        }
        assert_eq!(
            a.special.echo_held.len(),
            8,
            "strangers are held a few, not for ever"
        );
        let mut b = app();
        talk::learn(&mut b, who("42", "bob", false));
        event(
            &mut b,
            ev(r#"{"type":"whisper:sent","id":3,"to_twitch_id":"42","content":"x"}"#),
        );
        assert!(
            b.special.echo_held.is_empty(),
            "no tab: left to the history read"
        );
        assert_eq!(b.channels.len(), 2);
    }

    #[test]
    fn whispers_ping_the_tab_when_unfocused() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.focus = 1;
        event(
            &mut a,
            ev(r#"{"type":"dm:new","from_display_name":"B","content":"x"}"#),
        );
        assert_eq!(a.channels[0].messages[0].tags[0].kind, TagKind::Dm);
        assert_eq!(a.channels[0].unread(), heatsync_core::Unread::Ping);
    }

    #[test]
    fn a_rule_match_rings_and_a_repeat_of_the_same_line_rings_once() {
        let mut a = app();
        a.alerts =
            crate::alert::Alerts::from_config(crate::alert::Bell::Always, false, false).plain();
        let hit = r##"{"type":"mention:rule-match","ruleId":1,"pattern":"p","channel":"x_7",
            "platform":"twitch","username":"bob","snippet":"hey look"}"##;
        event(&mut a, ev(hit));
        assert_eq!(a.alerts.take(), [7]);
        event(&mut a, ev(hit));
        assert!(
            a.alerts.take().is_empty(),
            "the same line again: no second bell"
        );
    }

    #[test]
    fn a_whisper_always_lands_as_a_row_in_the_chat_on_screen() {
        let w = |text: &str| {
            ev(&format!(
                r#"{{"type":"whisper:new","from_display_name":"Bob","content":"{text}"}}"#
            ))
        };
        let in_chat = |a: &App, text: &str| -> Vec<Message> {
            a.channels[1]
                .messages
                .iter()
                .filter(|m| m.text == text)
                .cloned()
                .collect()
        };
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.focus = 1;
        event(&mut a, w("hi there"));
        let rows = in_chat(&a, "hi there");
        assert_eq!(rows.len(), 1, "one row in the chat on screen");
        assert_eq!(
            rows[0].tags[0].text, "",
            "no tag word: the row draws `name ► you` itself"
        );
        assert_eq!(
            rows[0].tags[0].kind,
            TagKind::Whisper,
            "r on it answers in private"
        );
        assert_eq!(rows[0].id, None, "no room action can reach it");
        assert_eq!(
            a.channels[1].unread(),
            heatsync_core::Unread::None,
            "not news there"
        );
        assert_eq!(
            said(&a, "hi there").len(),
            1,
            "the whispers tab has it as ever"
        );
        assert!(a.channels[2].messages.is_empty(), "only the chat on screen");
        // someone muted gets no row; nor does the whispers tab itself in front
        a.people.mute("bob", None);
        event(&mut a, w("from a muted one"));
        assert!(in_chat(&a, "from a muted one").is_empty());
        a.focus = 0;
        event(&mut a, w("read where it is"));
        assert!(in_chat(&a, "read where it is").is_empty());
        assert_eq!(said(&a, "read where it is").len(), 1);
    }

    #[test]
    fn a_whisper_rings_but_raises_no_desktop_notification() {
        let mut a = app();
        open(&mut a, TabKind::Whispers);
        a.alerts =
            crate::alert::Alerts::from_config(crate::alert::Bell::Always, false, true).plain();
        a.alerts.focus(false);
        event(
            &mut a,
            ev(r#"{"type":"whisper:new","from_display_name":"Bob","content":"secret plan"}"#),
        );
        let out = String::from_utf8(a.alerts.take()).unwrap();
        assert!(out.starts_with('\u{7}'), "{out:?}");
        assert!(!out.contains("whisper"), "{out:?}");
        assert!(!out.contains("secret"), "{out:?}");
        assert!(!out.contains("\u{1b}]"), "no popup: {out:?}");
    }

    #[test]
    fn backlog_lands_behind_live_rows_without_unread() {
        let mut a = app();
        open(&mut a, TabKind::Feed);
        event(
            &mut a,
            ev(r#"{"type":"new-message","base36_id":"03","content":"live","username":"u"}"#),
        );
        let row = |id: &str| {
            proto::feed_row(
                &serde_json::from_str(&format!(
                    r#"{{"base36_id":"{id}","content":"old {id}","username":"u"}}"#
                ))
                .unwrap(),
            )
            .unwrap()
        };
        // oldest first, overlapping the live row's id
        a.special
            .feed_tx
            .send((
                crate::feedview::View::New,
                Some(vec![row("01"), row("02"), row("03")]),
            ))
            .unwrap();
        drain_backlog(&mut a);
        let ids: Vec<_> = a.channels[0]
            .messages
            .iter()
            .map(|m| m.id.clone().unwrap())
            .collect();
        assert_eq!(ids, vec!["01", "02", "03"]);
        assert_eq!(a.channels[0].messages[2].text, "live");
    }

    #[test]
    fn virtual_tabs_say_what_they_take() {
        let mut a = app();
        assert!(!send(&mut a, TabKind::Mentions, "hi", None));
        assert_eq!(
            a.status.as_deref(),
            Some("mentions is read-only — open a channel to chat")
        );
        // whispers need a name: the hint says how
        assert!(!send(&mut a, TabKind::Whispers, "hi", None));
        assert!(a.status.as_deref().unwrap().contains("/w <user>"));
        // the feed takes posts — without a login it says how to get one
        assert!(!send(&mut a, TabKind::Feed, "hi", None));
        assert!(a.status.as_deref().unwrap().contains("heatsync-tui login"));
    }

    #[test]
    fn a_login_the_server_ended_stops_being_used_and_says_why() {
        use crate::net::Ended;
        let mut a = app();
        a.special.ws_cli = true;
        login_ended(&mut a, Ended::Session);
        assert!(a.hs.is_none() && !a.special.ws_cli);
        assert!(a.status.as_deref().unwrap().contains("heatsync-tui login"));
        login_ended(&mut a, Ended::Suspended);
        assert!(a.status.as_deref().unwrap().contains("suspended"));
        // a token from the environment has no `login` to run again
        login_ended(&mut a, Ended::Session);
        assert!(a.status.as_deref().unwrap().contains("HEATSYNC_TOKEN"));
    }

    #[test]
    fn a_refused_login_hints_once_and_a_bad_env_token_keeps_its_old_words() {
        let mut a = app();
        a.special.ws_cli = true;
        auth(&mut a, false);
        assert!(a.status.as_deref().unwrap().contains("heatsync-tui login"));
        a.status = None;
        auth(&mut a, false); // every reconnect fails again: stay quiet
        assert_eq!(a.status, None);
        a.special.ws_cli = false;
        auth(&mut a, false);
        assert!(a.status.as_deref().unwrap().contains("HEATSYNC_TOKEN"));
    }
}
