//! the title on a went-live row, drawn with the streamer's own emotes. a row is a line from that
//! streamer's room (the law: the room is the row's channel, never the tab it sits in), so its words read
//! that room's set and the globals, whichever tab shows the row:
//! - a streamer you have a tab for: that tab's own set (it also holds what twitch lets you use there).
//! - any other twitch or kick streamer: their set is asked of heatsync once, on a thread of its own, kept
//!   for the run, bounded; until it lands the title shows its words, then the row draws again.
//! - a youtube row names no emote set: the globals alone.
//!
//! nothing here runs on a keystroke: the ask is a tick's, the lookup is one map read per drawn row.
//! memory only; a mock feed never calls out.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::emote::EmoteSet;
use heatsync_core::{Message, NoteKind, Platform};

use crate::app::{App, Feed};
use crate::refresh::{key, Key};

/// streamers' sets held at once; the oldest leaves first.
const CAP: usize = 24;
/// names waiting to be asked: past it a row keeps its words and the next tick asks again.
const WAITING: usize = 16;
/// asks out at once: a burst of go-lives costs a trickle, not a wall.
const ASKING: usize = 2;
/// an answer that said nothing (a blip, a streamer with no set) is asked again after this.
const MISS: Duration = Duration::from_secs(120);
/// an ask never answered is made again after this.
const LOST: Duration = Duration::from_secs(60);
/// the newest lines of a tab looked at for a go-live row, each tick.
const RECENT: usize = 40;
/// a go-live row this young is news and asks for its streamer's set; an older one (a long-open tab, a replay)
/// draws what is held and never asks. the site's rule (live-chat.js `_streamTitleHtml`).
const FRESH_SECS: u64 = 600;

enum Held {
    Asked(Instant),
    /// the streamer's set with the globals under it.
    Set(Box<EmoteSet>),
    Missed(Instant),
}

type Answer = (Key, Option<EmoteSet>);

struct Link {
    ask: Sender<Key>,
    answers: Receiver<Answer>,
}

#[derive(Default)]
pub(crate) struct TitleSets {
    held: HashMap<Key, Held>,
    /// the order `held` was filled in, oldest first, for eviction.
    order: VecDeque<Key>,
    want: Vec<Key>,
    /// asks sent and not answered yet.
    asking: usize,
    link: Option<Link>,
    /// no server to ask (no thread): rows keep their words.
    off: bool,
}

/// is this the went-live row of a stream, with a title to read?
pub(crate) fn is_title_row(m: &Message) -> bool {
    !m.text.is_empty()
        && crate::streamrow::is_row(m)
        && m.note.as_ref().map(|n| n.kind) == Some(NoteKind::Live)
}

/// the room a title reads: twitch and kick name a channel with a set; youtube has none.
fn room_of(m: &Message) -> Option<Key> {
    matches!(m.platform, Platform::Twitch | Platform::Kick)
        .then(|| key(m.platform, &m.user))
        .filter(|k| !k.1.is_empty() && k.1.len() <= 64)
}

fn spawn() -> Option<Link> {
    let (ask, asks) = mpsc::channel::<Key>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("titleemotes".into())
        .spawn(move || {
            // ends when the app drops its end
            for k in asks {
                let set = crate::http::emote_set(&k.1, k.0);
                if tell.send((k, set)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

impl TitleSets {
    /// a streamer's go-live row was seen: note their set to ask unless it is held, asked or missed lately.
    fn note(&mut self, k: Key, now: Instant) {
        let due = match self.held.get(&k) {
            Some(Held::Set(_)) => false,
            Some(Held::Asked(at)) => now.duration_since(*at) >= LOST,
            Some(Held::Missed(at)) => now.duration_since(*at) >= MISS,
            None => true,
        };
        if due && !self.off && self.want.len() < WAITING && !self.want.contains(&k) {
            self.want.push(k);
        }
    }

    fn hold(&mut self, k: Key, h: Held) {
        if self.held.insert(k.clone(), h).is_none() {
            self.order.push_back(k);
        }
        while self.held.len() > CAP {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            self.held.remove(&old);
        }
    }

    /// once per tick: ask what is wanted, take what was answered. true = a set landed (rows draw again).
    fn step(&mut self, globals: &EmoteSet, now: Instant) -> bool {
        if self.link.is_none() && !self.want.is_empty() && !self.off {
            self.link = spawn();
            self.off = self.link.is_none();
        }
        let Some(link) = &self.link else {
            self.want.clear();
            return false;
        };
        let got: Vec<Answer> = link.answers.try_iter().collect();
        self.asking = self.asking.saturating_sub(got.len());
        let mut landed = false;
        for (k, set) in got {
            // only an ask still held is answered: an evicted one would grow the store past its cap
            if !matches!(self.held.get(&k), Some(Held::Asked(_))) {
                continue;
            }
            match set {
                Some(mut s) => {
                    s.merge(globals.clone());
                    self.hold(k, Held::Set(Box::new(s)));
                    landed = true;
                }
                None => self.hold(k, Held::Missed(now)),
            }
        }
        let room = ASKING.saturating_sub(self.asking).min(self.want.len());
        for k in self.want.drain(..room).collect::<Vec<_>>() {
            self.hold(k.clone(), Held::Asked(now));
            self.asking += 1;
            if let Some(link) = &self.link {
                if link.ask.send(k).is_err() {
                    // the thread is gone: nothing more is asked
                    self.link = None;
                    self.off = true;
                    self.want.clear();
                }
            }
        }
        landed
    }

    /// the set a streamer's title reads: theirs when it landed, the words while it loads (an empty set: a room
    /// still loading borrows nothing from another), the globals when the ask came back with nothing.
    fn get<'a>(&'a self, k: &Key, globals: &'a EmoteSet) -> &'a EmoteSet {
        match self.held.get(k) {
            Some(Held::Set(s)) => s,
            Some(Held::Missed(_)) => globals,
            _ => EmoteSet::none(),
        }
    }
}

/// the set a row's words read in the tab that shows it. a go-live row's title reads its streamer's room (see
/// the top of this file); every other row reads as `inline::row_set` says.
pub(crate) fn row_set<'a>(app: &'a App, i: usize, m: &Message) -> &'a EmoteSet {
    row_set_of(
        &app.channels,
        &app.emotes,
        &app.title_sets,
        &app.globals,
        i,
        m,
    )
}

/// `row_set` from the parts of the app it reads (the prefetch holds the rest of it mutably).
fn row_set_of<'a>(
    channels: &[heatsync_core::Channel],
    emotes: &'a [heatsync_core::tabsets::TabSets],
    title_sets: &'a TitleSets,
    globals: &'a EmoteSet,
    i: usize,
    m: &Message,
) -> &'a EmoteSet {
    if !is_title_row(m) {
        return crate::inline::row_set(&emotes[i], globals, m);
    }
    let Some(k) = room_of(m) else {
        return globals;
    };
    // a tab of that streamer's own: its set is theirs, with what twitch lets you use there
    if let Some(own) = channels
        .iter()
        .position(|c| c.matches(m.platform, &m.user))
        .and_then(|j| emotes.get(j))
    {
        return own.for_line(m.platform, &m.user);
    }
    title_sets.get(&k, globals)
}

/// is a row news: stamped (0 = unknown, never asks) and heard in the last minutes.
fn fresh(m: &Message, now_secs: u64) -> bool {
    m.extra.ts > 0 && now_secs.saturating_sub(m.extra.ts) < FRESH_SECS
}

/// the streamers whose FRESH go-live rows sit in the newest lines of any tab and have no tab of their own:
/// the sets worth asking for. a row from history or a long-open tab asks nothing.
fn newsworthy(app: &App, now_secs: u64) -> Vec<Key> {
    let mut seen: Vec<Key> = Vec::new();
    for ch in &app.channels {
        for m in ch.messages.iter().rev().take(RECENT) {
            let Some(k) = room_of(m).filter(|_| is_title_row(m) && fresh(m, now_secs)) else {
                continue;
            };
            if !seen.contains(&k) && seen.len() < WAITING {
                seen.push(k);
            }
        }
    }
    seen.retain(|k| !app.channels.iter().any(|c| c.matches(k.0, &k.1)));
    seen
}

/// once per tick, next to the emote sets: note the streamers whose go-live rows are news in the newest lines of
/// any tab, ask the ones due, take the answers, and have the pictures of the titles in view loaded. a mock feed
/// never calls out.
pub(crate) fn pump(app: &mut App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        app.title_sets.want.clear();
        return;
    }
    let now = Instant::now();
    for k in newsworthy(app, crate::clock::now_secs()) {
        app.title_sets.note(k, now);
    }
    app.title_sets.step(&app.globals, now);
    load_pictures(app);
}

/// the focused tab's title rows have their emote pictures asked for (a title reads another room's set than the
/// tab's, so the tab's sweep in `feed` never asked for them). a held picture is a no-op.
fn load_pictures(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let (store, fb) = (&mut app.store, &app.fb);
    for m in ch
        .messages
        .iter()
        .rev()
        .take(RECENT)
        .filter(|m| is_title_row(m))
    {
        let set = row_set_of(
            &app.channels,
            &app.emotes,
            &app.title_sets,
            &app.globals,
            app.focus,
            m,
        );
        crate::feed::request_stacks(
            store,
            fb,
            set,
            m.refs(),
            &m.text,
            app.big_lines,
            Default::default(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::Emote;
    use heatsync_core::Note;

    fn emote(name: &str, provider: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("u/{name}"),
            provider: provider.into(),
            id: name.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn row(platform: Platform, user: &str, kind: NoteKind, title: &str) -> Message {
        Message {
            platform,
            user: user.into(),
            text: title.into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: Some(Note {
                kind,
                what: "went live".into(),
            }),
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    fn k(name: &str) -> Key {
        key(Platform::Twitch, name)
    }

    fn app_with(globals: &[&str], tab: &[&str]) -> App {
        let mut a = crate::special::tests::app();
        a.globals = EmoteSet::from_global_list(globals.iter().map(|n| emote(n, "7tv")));
        a.emotes[0] = EmoteSet::from_list(tab.iter().map(|n| emote(n, "7tv"))).into();
        a.focus = 0;
        a
    }

    fn has(set: &EmoteSet, name: &str) -> bool {
        set.get(name).is_some()
    }

    #[test]
    fn only_a_go_live_row_with_a_title_is_a_title_row() {
        let live = row(Platform::Twitch, "zed_x", NoteKind::Live, "pog PogChamp");
        assert!(is_title_row(&live));
        assert!(!is_title_row(&row(
            Platform::Twitch,
            "zed_x",
            NoteKind::Live,
            ""
        )));
        assert!(!is_title_row(&row(
            Platform::Twitch,
            "zed_x",
            NoteKind::Category,
            "pog"
        )));
        assert!(!is_title_row(&row(
            Platform::Twitch,
            "",
            NoteKind::Live,
            "pog"
        )));
    }

    #[test]
    fn a_room_is_a_twitch_or_kick_channel_and_never_youtube() {
        let t = |p, u: &str| room_of(&row(p, u, NoteKind::Live, "x"));
        assert_eq!(t(Platform::Twitch, "Zed_X"), Some(k("zed_x")));
        assert!(t(Platform::Kick, "zed").is_some());
        assert_eq!(t(Platform::Youtube, "UCabc"), None);
        assert_eq!(t(Platform::Twitch, &"a".repeat(65)), None);
    }

    #[test]
    fn a_streamer_is_asked_once_until_the_ask_is_old() {
        let mut t = TitleSets::default();
        let now = Instant::now();
        t.note(k("a"), now);
        t.note(k("a"), now);
        assert_eq!(t.want, vec![k("a")], "one ask in the queue");
        t.want.clear();
        t.hold(k("a"), Held::Asked(now));
        t.note(k("a"), now);
        assert!(t.want.is_empty(), "asked and waiting");
        t.note(k("a"), now + LOST);
        assert_eq!(t.want.len(), 1, "a lost ask is made again");
        t.want.clear();
        t.hold(k("a"), Held::Missed(now));
        t.note(k("a"), now + MISS - Duration::from_secs(1));
        assert!(t.want.is_empty());
        t.note(k("a"), now + MISS);
        assert_eq!(t.want.len(), 1, "a miss is asked again later");
        t.want.clear();
        t.hold(k("a"), Held::Set(Box::new(EmoteSet::new())));
        t.note(k("a"), now + MISS * 100);
        assert!(t.want.is_empty(), "a held set is never asked again");
    }

    #[test]
    fn the_queue_and_the_store_are_bounded() {
        let mut t = TitleSets::default();
        let now = Instant::now();
        for i in 0..100 {
            t.note(k(&format!("s{i}")), now);
        }
        assert_eq!(t.want.len(), WAITING);
        for i in 0..100 {
            t.hold(k(&format!("s{i}")), Held::Set(Box::new(EmoteSet::new())));
        }
        assert_eq!(t.held.len(), CAP);
        assert!(t.held.contains_key(&k("s99")), "the newest stay");
        assert!(!t.held.contains_key(&k("s0")), "the oldest leave");
    }

    #[test]
    fn a_mock_feed_never_asks() {
        let mut a = app_with(&[], &[]);
        a.channels[0]
            .messages
            .push_back(row(Platform::Twitch, "zed_x", NoteKind::Live, "hi"));
        pump(&mut a);
        assert!(a.title_sets.want.is_empty());
        assert!(a.title_sets.held.is_empty());
        assert!(a.title_sets.link.is_none());
    }

    #[test]
    fn a_title_reads_its_streamers_set_and_the_globals_never_the_tab_shown_in() {
        let mut a = app_with(&["Glob"], &["TabOnly"]);
        let live = row(Platform::Twitch, "zed_x", NoteKind::Live, "pog");
        // loading: words, a room borrows nothing from another
        let s = row_set(&a, 0, &live);
        assert!(
            !has(s, "TabOnly") && !has(s, "Glob"),
            "words while it loads"
        );
        // landed: the streamer's own and the globals, not the tab's
        let mut set = EmoteSet::from_list([emote("ZedPog", "7tv")]);
        set.merge(a.globals.clone());
        a.title_sets.hold(k("zed_x"), Held::Set(Box::new(set)));
        let s = row_set(&a, 0, &live);
        assert!(has(s, "ZedPog") && has(s, "Glob"));
        assert!(!has(s, "TabOnly"), "the viewing tab's emote stays a word");
        // missed: the globals
        a.title_sets.hold(k("zed_x"), Held::Missed(Instant::now()));
        let s = row_set(&a, 0, &live);
        assert!(has(s, "Glob") && !has(s, "ZedPog"));
    }

    fn live_app() -> App {
        let mut a = app_with(&[], &[]);
        let (_tx, rx) = std::sync::mpsc::channel();
        a.feed = Feed::Live {
            rx,
            start: Instant::now(),
            connected: true,
        };
        a
    }

    #[test]
    fn only_a_go_live_heard_just_now_asks_a_row_from_history_never_does() {
        let now = 1_000_000u64;
        let mut a = live_app();
        let mut news = row(Platform::Twitch, "newone", NoteKind::Live, "hi");
        news.extra.ts = now - 60;
        let mut old = row(Platform::Twitch, "oldone", NoteKind::Live, "hi");
        old.extra.ts = now - 11 * 60;
        let unstamped = row(Platform::Twitch, "nostamp", NoteKind::Live, "hi");
        for m in [news, old, unstamped] {
            a.channels[0].messages.push_back(m);
        }
        assert_eq!(newsworthy(&a, now), vec![k("newone")]);
    }

    #[test]
    fn a_streamer_with_a_tab_is_never_asked() {
        let now = 1_000_000u64;
        let mut a = live_app();
        let tab = "x_7".to_string();
        let mut m = row(Platform::Twitch, &tab, NoteKind::Live, "hi");
        m.extra.ts = now;
        a.channels[0].messages.push_back(m);
        assert!(newsworthy(&a, now).is_empty());
    }

    #[test]
    fn a_youtube_title_reads_the_globals_and_a_chat_line_reads_as_it_did() {
        let a = app_with(&["Glob"], &["TabOnly"]);
        let yt = row(Platform::Youtube, "UCabc", NoteKind::Live, "pog");
        let s = row_set(&a, 0, &yt);
        assert!(has(s, "Glob") && !has(s, "TabOnly"));
        let mut chat = row(Platform::Twitch, "zed_x", NoteKind::Live, "TabOnly");
        chat.note = None;
        let s = row_set(&a, 0, &chat);
        assert!(has(s, "TabOnly"), "a chat line reads its tab's room");
    }

    /// the stopwatch: what drawing a go-live row's title costs in a busy chat, the room's set held (its emotes
    /// looked up) against loading (words) and against a plain chat line of the same words. ignored by default;
    /// `cargo test --release -p heatsync-tui title_draw_table -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn title_draw_table() {
        use crate::layout::{layout_message, EmoteMode, Look};
        let words = "hello ZedPog Glob0 ZedOwn big stream today Glob1 ZedPog";
        let mut a = app_with(&["Glob0", "Glob1"], &["TabOnly"]);
        let mut set = EmoteSet::from_list(
            (0..990)
                .map(|i| emote(&format!("Po{i:03}Room"), "7tv"))
                .chain([emote("ZedPog", "7tv"), emote("ZedOwn", "7tv")]),
        );
        set.merge(a.globals.clone());
        a.title_sets.hold(k("zed_x"), Held::Set(Box::new(set)));
        let live = row(Platform::Twitch, "zed_x", NoteKind::Live, words);
        let mut chat = live.clone();
        chat.note = None;
        let look = Look::default();
        let mut time = |m: &Message, held: bool| {
            if !held {
                a.title_sets.held.clear();
                a.title_sets.order.clear();
            }
            let mut ms: Vec<f64> = (0..2000)
                .map(|_| {
                    let t0 = Instant::now();
                    let set = row_set(&a, 0, m);
                    let rows = layout_message(m, set, EmoteMode::Text, 120, &look);
                    std::hint::black_box(rows);
                    t0.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            ms.sort_by(|x, y| x.total_cmp(y));
            (ms[ms.len() / 2], ms[ms.len() * 95 / 100])
        };
        let (m1, p1) = time(&chat, true);
        let (m2, p2) = time(&live, true);
        let (m3, p3) = time(&live, false);
        println!("chat line, same words      median {m1:>7.1}  p95 {p1:>7.1} us");
        println!("title row, set held        median {m2:>7.1}  p95 {p2:>7.1} us");
        println!("title row, words (loading) median {m3:>7.1}  p95 {p3:>7.1} us");
    }
}
