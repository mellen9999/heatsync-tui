//! tab's last stop: every emote heatsync knows. the room's emotes, yours and the globals are offered as
//! always; a word pressed tab on is also asked of heatsync's emote search (`core::catalog`), and what it
//! finds joins the END of the walk (or the list), so nothing already walked moves. with nothing here by
//! that name, the first find lands in the box when the answer does.
//!
//! what leaves the machine: the one word tab was pressed on, lowercased, with no login and no name. nothing
//! is asked while a line is typed, in the demo, in a tab that is not a chat room, or with `emote_search=off`.
//! an answer is kept for the run, so a word is asked once.
//!
//! a find stepped onto is the draft's pick for its name (`app.picks`): the line that leaves with it carries
//! it (`input::send`), and a step only passed gives the name back as it found it.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::catalog;
use heatsync_core::complete::word_at;
use heatsync_core::edit;
use heatsync_core::emote::Emote;

use crate::app::{App, Feed, InputMode};

/// answers kept (a word asked again is answered from here).
const KEEP: usize = 32;
/// asks out at once: a held tab key over many words costs a trickle.
const ASKING: usize = 4;
/// an ask never answered is forgotten after this, and its word can be asked again.
const LOST: Duration = Duration::from_secs(20);

/// a word and what the search said: `None` = no answer (the network, a 503), which is not kept.
type Answer = (String, Option<Vec<Emote>>);

struct Link {
    ask: Sender<String>,
    answers: Receiver<Answer>,
    /// a test's end of the wire: the words asked, and where it puts the answers. no test ever calls out.
    #[cfg(test)]
    wire: (Receiver<String>, Sender<Answer>),
}

/// the walk (or list) open now: the word it is for and the finds it offers.
struct Walk {
    q: String,
    typed: String,
    offered: Vec<Emote>,
}

/// a tab that found nothing here and waits for its answer: the line, cursor and tab it was pressed on.
struct Wait {
    q: String,
    text: String,
    cursor: usize,
    focus: usize,
    list: bool,
}

#[derive(Default)]
pub(crate) struct Found {
    /// the `emote_search` setting.
    pub(crate) on: bool,
    link: Option<Link>,
    /// no server to ask (a bad `HEATSYNC_URL`, no thread): tab offers what is here.
    dead: bool,
    kept: VecDeque<(String, Arc<[Emote]>)>,
    asked: Vec<(String, Instant)>,
    walk: Option<Walk>,
    wait: Option<Wait>,
    /// the find the last tab step put in the box, and what its name meant before.
    passed: Option<(String, Option<Emote>)>,
    /// the season's own pictures of names (`holiday_emotes_first`): asked and kept here, read by the offer
    pub(crate) season: crate::seasonask::State,
    /// twitch cheer art by room, asked on a cheer line (`cheers`)
    pub(crate) cheers: crate::cheers::State,
    /// your sub and follower emotes by twitch room (a twitch or heatsync login)
    pub(crate) subs: crate::subemotes::State,
}

/// what a tab press has to go on: the word under the cursor and what the search has for it so far.
pub(crate) struct Ask {
    /// the char index the word starts at, and its length (a leading `:` counts: the pick replaces it).
    pub start: usize,
    pub len: usize,
    /// the word with no leading `:`: what the emotes are matched against.
    pub typed: String,
    /// `None`: this word is not searched for.
    q: Option<String>,
    hits: Arc<[Emote]>,
    /// asked and not answered yet.
    pending: bool,
}

#[cfg(test)]
fn spawn() -> Option<Link> {
    let (ask, asks) = mpsc::channel::<String>();
    let (tell, answers) = mpsc::channel();
    Some(Link {
        ask,
        answers,
        wire: (asks, tell),
    })
}

#[cfg(not(test))]
fn spawn() -> Option<Link> {
    let base = crate::hsauth::base_url().ok()?;
    let (ask, asks) = mpsc::channel::<String>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("emote-search".into())
        .spawn(move || {
            // ends when the app drops its end
            for q in asks {
                let hits = crate::http::emote_search(&base, &q).map(|v| catalog::parse(&v, &q));
                if tell.send((q, hits)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

impl Found {
    pub(crate) fn new(on: bool) -> Found {
        Found {
            on,
            ..Found::default()
        }
    }

    /// this run's twitch login, when it has one: the one that may ask twitch for your emotes.
    pub(crate) fn with_twitch(mut self, twitch: Option<Arc<crate::grant::Source>>) -> Found {
        self.subs = crate::subemotes::State::with_twitch(twitch);
        self
    }

    fn kept(&self, q: &str) -> Option<Arc<[Emote]>> {
        self.kept.iter().find(|k| k.0 == q).map(|k| k.1.clone())
    }

    fn keep(&mut self, q: String, hits: Vec<Emote>) {
        self.kept.retain(|k| k.0 != q);
        self.kept.push_back((q, hits.into()));
        while self.kept.len() > KEEP {
            self.kept.pop_front();
        }
    }

    /// ask for `q` unless it is out already. false = it cannot be asked (now, or at all).
    fn ask(&mut self, q: &str, now: Instant) -> bool {
        self.asked.retain(|a| now.duration_since(a.1) < LOST);
        if self.asked.iter().any(|a| a.0 == q) {
            return true;
        }
        if self.dead || self.asked.len() >= ASKING {
            return false;
        }
        if self.link.is_none() {
            self.link = spawn();
            self.dead = self.link.is_none();
        }
        let sent = self
            .link
            .as_ref()
            .is_some_and(|l| l.ask.send(q.to_string()).is_ok());
        if sent {
            self.asked.push((q.to_string(), now));
        } else {
            // the thread is gone: nothing more is asked
            self.link = None;
            self.dead = true;
        }
        sent
    }

    /// the words asked since the last look (a test's side of the wire).
    #[cfg(test)]
    pub(crate) fn asked_words(&self) -> Vec<String> {
        self.link
            .as_ref()
            .map_or(Vec::new(), |l| l.wire.0.try_iter().collect())
    }

    /// the server answers `q` (`None`: no answer). it lands on the next `pump`.
    #[cfg(test)]
    pub(crate) fn answer(&mut self, q: &str, hits: Option<Vec<Emote>>) {
        if self.link.is_none() {
            self.link = spawn();
        }
        let l = self.link.as_ref().expect("a test link");
        l.wire
            .1
            .send((q.to_string(), hits))
            .expect("the app holds its end");
    }
}

/// may the focused tab's box search at all: the setting is on, the feed is live (the demo never calls
/// out), and the tab is a chat room (a whisper or a post has no room to carry a pick).
fn may_ask(app: &App) -> bool {
    app.found.on
        && matches!(app.feed, Feed::Live { .. })
        && app
            .channels
            .get(app.focus)
            .is_some_and(|c| !c.kind.is_special())
}

/// what the search is asked for a word: the word, or for a word that ends in a `0` the name without it. a
/// name ending in 0 is the overlay of the name without it (the law), and the search holds the base the
/// overlay lands on; its answer to the shorter name holds every name the longer one would (a name that
/// contains `name0` contains `name`).
fn searched(word: &str) -> &str {
    let w = word.strip_prefix(':').unwrap_or(word);
    match w.strip_suffix('0') {
        Some(base) if base.len() >= 2 => base,
        _ => w,
    }
}

/// tab was pressed: the word under the cursor, what the search already said about it, and the ask when it
/// has said nothing yet. `None` = there is no word there.
pub(crate) fn begin(app: &mut App) -> Option<Ask> {
    let (start, word) = word_at(&app.line.text(), app.line.cursor())?;
    let len = word.chars().count();
    let typed = word.strip_prefix(':').unwrap_or(&word).to_string();
    let q = catalog::query(searched(&word)).filter(|_| !word.starts_with('@') && may_ask(app));
    let kept = q.as_deref().and_then(|q| app.found.kept(q));
    let pending = match (&q, &kept) {
        (Some(q), None) => app.found.ask(q, Instant::now()),
        _ => false,
    };
    Some(Ask {
        start,
        len,
        typed,
        q,
        hits: kept.unwrap_or_else(|| Vec::new().into()),
        pending,
    })
}

/// the finds the search adds for `typed` in the focused tab, in the law's order: never a name that
/// already means an emote here, never a blocked picture.
fn adds(app: &App, typed: &str, hits: &[Emote]) -> Vec<Emote> {
    let Some(set) = app.emotes.get(app.focus) else {
        return Vec::new();
    };
    set.found(typed, &app.inventory, app.season(), hits)
        .into_iter()
        .filter_map(|n| hits.iter().find(|h| h.name == n).cloned())
        .collect()
}

/// a word that ends in 0 and means no emote here is the overlay of the name before the 0 (the law); when only
/// the search holds that name, its picture is the draft's pick, so the line carries it and the 0 lays on it
/// (the word is left as typed). nothing a room already means by either name is ever replaced.
fn pick_base(app: &mut App, ask: &Ask) {
    let Some(base) = ask.typed.strip_suffix('0').filter(|b| b.len() >= 2) else {
        return;
    };
    if app
        .emotes
        .get(app.focus)
        .is_none_or(|set| set.get(&ask.typed).is_some())
    {
        return;
    }
    if let Some(e) = adds(app, base, &ask.hits)
        .into_iter()
        .find(|e| e.name == base)
    {
        app.picks.put(e);
    }
}

/// the names `ask` adds to a walk or list that already offers `have`: a name offered there (a chatter
/// of that name) stays what it was.
pub(crate) fn names(app: &mut App, ask: &Ask, have: &[String]) -> Vec<String> {
    pick_base(app, ask);
    let offered: Vec<Emote> = adds(app, &ask.typed, &ask.hits)
        .into_iter()
        .filter(|e| !have.contains(&e.name))
        .collect();
    let names = offered.iter().map(|e| e.name.clone()).collect();
    app.found.passed = None;
    app.found.wait = None;
    app.found.walk = ask.q.clone().map(|q| Walk {
        q,
        typed: ask.typed.clone(),
        offered,
    });
    names
}

/// the tab press opened nothing (no emote here, no find yet): when its answer lands and the line is
/// still as it was, the press is made again. `list` = it was the list's press.
pub(crate) fn wait(app: &mut App, ask: &Ask, list: bool) {
    let Some(q) = ask.q.clone().filter(|_| ask.pending) else {
        return;
    };
    app.found.wait = Some(Wait {
        q,
        text: app.line.text(),
        cursor: app.line.cursor(),
        focus: app.focus,
        list,
    });
}

/// `name` was just put in the box by a tab step or the list's enter: a find is this draft's pick for its
/// name, and the find the step before it put there gives its name back.
///
/// `alt` is the season's picture of that name when the row stepped onto is one: it is picked the same way
/// (the line carries it, so heatsync users see it and everyone else sees the room's own).
pub(crate) fn stepped(app: &mut App, name: &str, alt: Option<Emote>) {
    if let Some((n, was)) = app.found.passed.take() {
        app.picks.restore(&n, was);
    }
    let hit = alt.or_else(|| {
        app.found
            .walk
            .as_ref()
            .and_then(|w| w.offered.iter().find(|e| e.name == name))
            .cloned()
    });
    if let Some(e) = hit {
        app.found.passed = Some((name.to_string(), app.picks.put(e)));
    }
}

/// the walk is over (a key that is not tab, a pick taken from the list): what is in the box stays picked.
pub(crate) fn end_walk(app: &mut App) {
    app.found.walk = None;
    app.found.wait = None;
    app.found.passed = None;
}

/// once per tick: take what was answered. the finds join the walk or list open on that word; a press
/// that waited for them is made again.
pub(crate) fn pump(app: &mut App) {
    let got: Vec<Answer> = match &app.found.link {
        Some(l) => l.answers.try_iter().collect(),
        None => return,
    };
    for (q, hits) in got {
        app.found.asked.retain(|a| a.0 != q);
        let waited = app.found.wait.take_if(|w| w.q == q);
        let Some(hits) = hits else {
            continue;
        };
        app.found.keep(q.clone(), hits);
        let open = app.completion.is_some()
            || app
                .tab_pick
                .as_ref()
                .is_some_and(|p| !p.emote_names().is_empty());
        if open && app.found.walk.as_ref().is_some_and(|w| w.q == q) {
            join(app);
        } else if let Some(w) = waited {
            let same = app.mode == InputMode::Insert
                && app.line.mode() == edit::Mode::Insert
                && app.focus == w.focus
                && app.line.cursor() == w.cursor
                && app.line.text() == w.text
                && app.completion.is_none()
                && app.tab_pick.is_none();
            if same {
                crate::input::tab_again(app, w.list);
            }
        }
    }
}

/// candidates ahead of the one in the line whose pictures load before the tab that shows them.
const AHEAD: usize = 5;

/// the finds the next tabs of the open walk will put in the box, as a set and the words that name them: what
/// the loader is asked for now, so each tab finds its picture drawn. the room's own emotes are loaded already
/// (it is the finds only that no one asked the loader for), and nothing is fetched for a list or a text tier.
pub(crate) fn ahead(app: &App) -> Option<(heatsync_core::emote::EmoteSet, String)> {
    let walk = app.found.walk.as_ref()?;
    let c = app.completion.as_ref()?;
    let from = c.at().map_or(0, |i| i + 1);
    let next = c.items().get(from..)?.iter().take(AHEAD);
    let finds: Vec<Emote> = next
        .filter_map(|n| walk.offered.iter().find(|e| &e.name == n).cloned())
        .collect();
    if finds.is_empty() {
        return None;
    }
    let text = finds
        .iter()
        .map(|e| e.name.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Some((heatsync_core::emote::EmoteSet::from_list(finds), text))
}

/// the answer for the open walk's word landed: its finds go on the end of the walk or the list.
fn join(app: &mut App) {
    let Some((q, typed)) = app
        .found
        .walk
        .as_ref()
        .map(|w| (w.q.clone(), w.typed.clone()))
    else {
        return;
    };
    let Some(hits) = app.found.kept(&q) else {
        return;
    };
    let have: Vec<String> = match (&app.completion, &app.tab_pick) {
        (Some(c), _) => c.items().to_vec(),
        (None, Some(p)) => p.emote_names().to_vec(),
        (None, None) => return,
    };
    let new: Vec<Emote> = adds(app, &typed, &hits)
        .into_iter()
        .filter(|e| !have.contains(&e.name))
        .collect();
    let names = new.iter().map(|e| e.name.clone());
    match (&mut app.completion, &mut app.tab_pick) {
        (Some(c), _) => c.append(names),
        (None, Some(p)) => p.append(names),
        (None, None) => {}
    }
    if let Some(w) = &mut app.found.walk {
        w.offered.extend(new);
    }
}

/// a sent line's picks that are not yours yet join your emotes, as the site and the desktop app do. with a
/// heatsync login: the same call as `/emote add`, off the drawing thread, its words the tab's note, and the
/// line never waits for it. with none: they join this machine's list (a pick you send becomes yours, signed
/// out too), and the picks travel on the line's ticket as well.
pub(crate) fn keep_picks(app: &mut App, sent: &[Emote]) {
    let Some(c) = crate::inventory::client(app) else {
        if matches!(app.feed, Feed::Live { .. }) {
            if let Some(said) = crate::liststore::keep_picks(app, sent) {
                app.status = Some(said);
            }
        }
        return;
    };
    let Some((platform, name)) = app
        .channels
        .get(app.focus)
        .map(|ch| (ch.platform, ch.name.clone()))
    else {
        return;
    };
    for e in sent {
        if app.inventory.iter().any(|i| i.name == e.name) {
            continue;
        }
        let (c2, e, op) = (
            c.clone(),
            e.clone(),
            heatsync_core::slash::EmoteOp::Add(e.name.clone()),
        );
        crate::hsauth::spawn_emote(&c, app.hs_tx.clone(), platform, name.clone(), move || {
            crate::inventory::run(&c2, &op, Some(&e))
        });
    }
}
