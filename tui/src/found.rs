//! tab's last stop: every emote heatsync knows. the room's emotes, yours and the globals are offered as
//! always; a word pressed tab on is also asked of heatsync's emote search (`core::catalog`), and what it
//! finds joins the END of the walk (or the list), so nothing already walked moves. with nothing here by
//! that name, the first find lands in the box when the answer does.
//!
//! what leaves the machine: the one word tab was pressed on, or the word you pause on while typing (a rest
//! of a quarter second with the caret on it, so tab is instant), lowercased, with no login and no name. a
//! word you keep typing is never sent (a request not started yet is dropped), and nothing is asked in the
//! demo, in a tab that is not a chat room, with `emote_search=off`, or while typing with
//! `search_while_typing=off`. an answer is kept for the run, so a word is asked once, and a longer word is
//! cut from a shorter word's whole answer instead of asked. the first finds of an answer have their pictures
//! loading before tab (`tabwarm`).
//!
//! the `:word` list asks the same search the way the desktop app's does: three letters on, never in the
//! emoji-only list, a rest of 100ms (not the quarter second of a bare word), what is held already joins the
//! list at the key and an answer joins its END when it lands, so the row under the pick never moves. a word
//! that nothing here holds opens its list when the answer lands; a list closed with esc stays closed.
//!
//! a find stepped onto is the draft's pick for its name (`app.picks`): the line that leaves with it carries
//! it (`input::send`), and a step only passed gives the name back as it found it.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use heatsync_core::catalog;
use heatsync_core::complete::{colon_word, word_at, ColonOrder};
use heatsync_core::edit;
use heatsync_core::emote::Emote;

use crate::app::{App, Feed, InputMode};

/// answers kept (a word asked again is answered from here).
const KEEP: usize = 32;
/// asks out at once: a held tab key over many words costs a trickle.
const ASKING: usize = 4;
/// the rest in typing before the word under the caret is asked.
const REST: Duration = Duration::from_millis(250);
/// the `:` list's own rest (the desktop app's, and the site's list's): shorter, so its finds join while the
/// list is still being looked at.
const REST_COLON: Duration = Duration::from_millis(100);
/// the fewest letters of a `:word` that are asked while typing (two stay off the network, as on the site).
const COLON_MIN: usize = 3;
/// an ask never answered is forgotten after this, and its word can be asked again.
const LOST: Duration = Duration::from_secs(20);

/// a word and what the search said: `None` = no answer (the network, a 503), which is not kept. the flag is
/// whether it is the whole answer (`catalog::whole`), which a longer word may be cut from.
type Answer = (String, Option<(Vec<Emote>, bool)>, bool);

/// a rest in typing that asks the word under the caret
struct Link {
    ask: Sender<String>,
    answers: Receiver<Answer>,
    /// words typed past before their ask started: the thread skips them (and answers `None`, flagged).
    dropped: Arc<Mutex<HashSet<String>>>,
    /// a test's end of the wire: the words asked, and where it puts the answers. no test ever calls out.
    #[cfg(test)]
    wire: (Receiver<String>, Sender<Answer>),
}

/// the answer a skipped ask gives: no hits, and the flag that says it was never made.
fn skipped(q: String) -> Answer {
    (q, None, true)
}

/// the walk (or list) open now: the word it is for and the finds it offers.
struct Walk {
    q: String,
    typed: String,
    offered: Vec<Emote>,
}

/// a test's open walk: the word it is for and the finds it offers
#[cfg(test)]
pub(crate) fn test_walk(app: &mut App, word: &str, offered: Vec<Emote>) {
    app.found.walk = Some(Walk {
        q: word.into(),
        typed: word.into(),
        offered,
    });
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
    kept: VecDeque<(String, Arc<[Emote]>, bool)>,
    asked: Vec<(String, Instant)>,
    /// the `search_while_typing` setting.
    pub(crate) typing: bool,
    /// when the rest in typing is over and the word under the caret is asked.
    warm_due: Option<Instant>,
    /// words asked by a rest in typing that no tab has joined: dropped if typed past before they start.
    warmed: Vec<String>,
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
    /// the word is the `:` list's, not a tab's.
    colon: bool,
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
        dropped: Arc::default(),
        wire: (asks, tell),
    })
}

#[cfg(not(test))]
fn spawn() -> Option<Link> {
    let base = crate::hsauth::base_url().ok()?;
    let (ask, asks) = mpsc::channel::<String>();
    let (tell, answers) = mpsc::channel();
    let dropped: Arc<Mutex<HashSet<String>>> = Arc::default();
    let skip = dropped.clone();
    std::thread::Builder::new()
        .name("emote-search".into())
        .spawn(move || {
            // ends when the app drops its end
            for q in asks {
                let gone = skip.lock().is_ok_and(|mut d| d.remove(&q));
                let said = if gone {
                    skipped(q)
                } else {
                    let v = crate::http::emote_search(&base, &q);
                    let hits = v
                        .as_ref()
                        .map(|v| (catalog::parse(v, &q), catalog::whole(v, &q)));
                    (q, hits, false)
                };
                if tell.send(said).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link {
        ask,
        answers,
        dropped,
    })
}

impl Found {
    pub(crate) fn new(on: bool) -> Found {
        Found {
            on,
            typing: true,
            ..Found::default()
        }
    }

    /// this run's twitch login, when it has one: the one that may ask twitch for your emotes.
    pub(crate) fn with_twitch(mut self, twitch: Option<Arc<crate::grant::Source>>) -> Found {
        self.subs = crate::subemotes::State::with_twitch(twitch);
        self
    }

    /// what is known of `q`: its own answer, or the cut of the longest shorter word's whole answer.
    fn kept(&self, q: &str) -> Option<Arc<[Emote]>> {
        if let Some(k) = self.kept.iter().find(|k| k.0 == q) {
            return Some(k.1.clone());
        }
        let near = (catalog::MIN_NAME..q.len())
            .rev()
            .filter(|n| q.is_char_boundary(*n))
            .find_map(|n| self.kept.iter().find(|k| k.2 && k.0 == q[..n]))?;
        let cut: Vec<Emote> = near
            .1
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().contains(q))
            .cloned()
            .collect();
        Some(cut.into())
    }

    fn keep(&mut self, q: String, hits: Vec<Emote>, whole: bool) {
        self.kept.retain(|k| k.0 != q);
        self.kept.push_back((q, hits.into(), whole));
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

    /// a tab wants `q`: its ask is no longer one a rest made, so typing on never drops it.
    fn adopt(&mut self, q: &str) {
        self.warmed.retain(|w| w != q);
        if let Some(l) = &self.link {
            if let Ok(mut d) = l.dropped.lock() {
                d.remove(q);
            }
        }
    }

    /// is something on its way that the loop should look closer for: an ask young enough to be answered (not
    /// one the network never answered), or a rest in typing about to ask?
    pub(crate) fn asking(&self) -> bool {
        let now = Instant::now();
        self.warm_due.is_some()
            || self
                .asked
                .iter()
                .any(|a| now.duration_since(a.1) < Duration::from_secs(3))
    }

    /// drop the asks a rest made for words other than `keep` that have not started: typed past.
    fn drop_stale(&mut self, keep: Option<&str>) {
        let Some(l) = &self.link else { return };
        let Ok(mut d) = l.dropped.lock() else { return };
        for w in &self.warmed {
            if Some(w.as_str()) != keep && self.asked.iter().any(|a| &a.0 == w) {
                d.insert(w.clone());
            }
        }
        drop(d);
        self.warmed.retain(|w| Some(w.as_str()) == keep);
    }

    /// has the search's thread been started (nothing is asked, and nothing spawned, from a key).
    #[cfg(test)]
    pub(crate) fn linked(&self) -> bool {
        self.link.is_some()
    }

    /// is an answer held for `q` (its own, or cut from a shorter whole one).
    #[cfg(test)]
    pub(crate) fn holds(&self, q: &str) -> bool {
        self.kept(q).is_some()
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
        self.answer_whole(q, hits, false);
    }

    /// the same, saying whether it is the whole answer for `q`.
    #[cfg(test)]
    pub(crate) fn answer_whole(&mut self, q: &str, hits: Option<Vec<Emote>>, whole: bool) {
        if self.link.is_none() {
            self.link = spawn();
        }
        let l = self.link.as_ref().expect("a test link");
        l.wire
            .1
            .send((q.to_string(), hits.map(|h| (h, whole)), false))
            .expect("the app holds its end");
    }

    /// a slow server, for the clock tests: each word asked is answered `late` after it was asked, by `rows`
    /// (the finds for it, and whether that is the whole answer). its one thread answers them in turn, as the
    /// real one does.
    #[cfg(test)]
    pub(crate) fn serve_late(&mut self, late: Duration, rows: fn(&str) -> (Vec<Emote>, bool)) {
        let (ask, asks) = mpsc::channel::<String>();
        let (tell, answers) = mpsc::channel();
        std::thread::spawn(move || {
            for q in asks {
                std::thread::sleep(late);
                let (hits, whole) = rows(&q);
                if tell.send((q, Some((hits, whole)), false)).is_err() {
                    break;
                }
            }
        });
        self.link = Some(Link {
            ask,
            answers,
            dropped: Arc::default(),
            wire: (mpsc::channel().1, mpsc::channel().0),
        });
    }

    /// the thread skipped the ask for `q` (typed past before it started).
    #[cfg(test)]
    pub(crate) fn answer_skipped(&mut self, q: &str) {
        if self.link.is_none() {
            self.link = spawn();
        }
        let l = self.link.as_ref().expect("a test link");
        l.wire
            .1
            .send(skipped(q.to_string()))
            .expect("the app holds its end");
    }

    /// the words the thread was told to skip (a test's side of the wire).
    #[cfg(test)]
    pub(crate) fn skipped_words(&self) -> Vec<String> {
        self.link
            .as_ref()
            .and_then(|l| l.dropped.lock().ok().map(|d| d.iter().cloned().collect()))
            .unwrap_or_default()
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

/// the word a rest in typing asks: the one under the caret, when the box is being typed in, no walk is
/// open on it, and tab would search it. `None` = nothing is asked.
fn warm_word(app: &App) -> Option<String> {
    if !app.found.typing
        || !may_ask(app)
        || app.mode != InputMode::Insert
        || app.line.mode() != edit::Mode::Insert
        || app.completion.is_some()
        || app.tab_pick.as_ref().is_some_and(|p| !p.is_colon())
    {
        return None;
    }
    let text = app.line.text();
    // the `:` list's word, the colon left out: three letters on, and never for the emoji-only list
    if let Some((_, typed)) = colon_word(&text, app.line.cursor()) {
        let few = typed.chars().count() < COLON_MIN;
        return (!few && app.colon_order != ColonOrder::EmojiOnly)
            .then(|| catalog::query(&typed))
            .flatten();
    }
    let (_, word) = word_at(&text, app.line.cursor())?;
    if word.starts_with('@') {
        return None;
    }
    catalog::query(searched(&word))
}

/// how long typing rests before the word under the caret is asked: the `:` list's rest, or a tab word's.
fn rest(app: &App) -> Duration {
    if colon_word(&app.line.text(), app.line.cursor()).is_some() {
        REST_COLON
    } else {
        REST
    }
}

/// a key went into the box: the rest in typing starts over, and a word a rest asked that the caret has
/// left is dropped if its ask has not started.
pub(crate) fn note_key(app: &mut App, now: Instant) {
    if !app.found.typing {
        return;
    }
    let here = warm_word(app);
    app.found.drop_stale(here.as_deref());
    app.found.warm_due = here.map(|_| now + rest(app));
}

/// every pass of the loop: when the rest is over, the word under the caret is asked (unless it is known, or out).
pub(crate) fn warm_tick(app: &mut App, now: Instant) {
    if app.found.warm_due.is_none_or(|t| t > now) {
        return;
    }
    app.found.warm_due = None;
    let Some(q) = warm_word(app) else { return };
    if app.found.kept(&q).is_some() {
        return;
    }
    // out already (a tab's, or an earlier rest's): not this rest's to drop
    if app.found.asked.iter().any(|a| a.0 == q) {
        return;
    }
    if app.found.ask(&q, now) {
        app.found.warmed.push(q);
    }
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
    // "emoji only" holds after a colon under tab too: no emote joins from the search
    let no_emotes =
        word.starts_with(':') && app.colon_order == heatsync_core::complete::ColonOrder::EmojiOnly;
    let q = catalog::query(searched(&word))
        .filter(|_| !no_emotes && !word.starts_with('@') && may_ask(app));
    let kept = q.as_deref().and_then(|q| app.found.kept(q));
    let pending = match (&q, &kept) {
        (Some(q), None) => {
            // a tab on a word a rest already asked joins that ask: it is wanted now, so it is never dropped
            app.found.adopt(q);
            app.found.ask(q, Instant::now())
        }
        _ => false,
    };
    Some(Ask {
        start,
        len,
        typed,
        q,
        colon: false,
        hits: kept.unwrap_or_else(|| Vec::new().into()),
        pending,
    })
}

/// what the search holds for the `:word` the caret ends, for the `:` list (never asked here: a rest asks, and the
/// answer joins when it lands). `None` = the caret is not on such a word. the word is asked as typed, a `0` and
/// all: the list matches names that hold it, it is not tab's overlay of the name before the 0.
pub(crate) fn peek(app: &mut App) -> Option<Ask> {
    let (start, typed) = colon_word(&app.line.text(), app.line.cursor())?;
    let len = typed.chars().count() + 1;
    let q =
        catalog::query(&typed).filter(|_| app.colon_order != ColonOrder::EmojiOnly && may_ask(app));
    let hits = q
        .as_deref()
        .and_then(|q| app.found.kept(q))
        .unwrap_or_else(|| Vec::new().into());
    Some(Ask {
        start,
        len,
        typed,
        q,
        colon: true,
        hits,
        pending: false,
    })
}

/// the finds the search adds for `typed` in the focused tab, in the law's order: never a name that
/// already means an emote here, never a blocked picture.
fn adds(app: &App, typed: &str, hits: &[Emote]) -> Vec<Emote> {
    if app.emotes.get(app.focus).is_none() {
        return Vec::new();
    }
    let set = app.line_set();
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
    if app.emotes.get(app.focus).is_none() || app.line_set().get(&ask.typed).is_some() {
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
    finds_for(app, ask, have)
        .into_iter()
        .map(|e| e.name)
        .collect()
}

/// the finds `ask` adds to a walk or list that already offers `have`, and the walk they are the picks of.
pub(crate) fn finds_for(app: &mut App, ask: &Ask, have: &[String]) -> Vec<Emote> {
    if !ask.colon {
        pick_base(app, ask);
    }
    let offered: Vec<Emote> = adds(app, &ask.typed, &ask.hits)
        .into_iter()
        .filter(|e| !have.contains(&e.name))
        .collect();
    app.found.passed = None;
    app.found.wait = None;
    app.found.walk = ask.q.clone().map(|q| Walk {
        q,
        typed: ask.typed.clone(),
        offered: offered.clone(),
    });
    offered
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
        // the season's own picture of a name stands beside the plain copy a search answered with: the one a send saves
        let plain = e
            .season
            .and(app.found.walk.as_ref())
            .and_then(|w| {
                w.offered
                    .iter()
                    .find(|o| o.name == e.name && o.season.is_none())
            })
            .cloned();
        let name_of = e.name.clone();
        app.found.passed = Some((name.to_string(), app.picks.put(e)));
        app.picks.set_plain(&name_of, plain);
    }
}

/// the walk is over (a key that is not tab, a pick taken from the list): what is in the box stays picked.
pub(crate) fn end_walk(app: &mut App) {
    app.found.walk = None;
    app.found.wait = None;
    app.found.passed = None;
}

/// every pass of the loop: take what was answered. the finds join the walk or list open on that word; a
/// press that waited for them is made again, and the first finds for the word under the caret (as it is
/// now) start loading. true = the box or its walk changed, so the screen is drawn again.
pub(crate) fn pump(app: &mut App) -> bool {
    let got: Vec<Answer> = match &app.found.link {
        Some(l) => l.answers.try_iter().collect(),
        None => return false,
    };
    if got.is_empty() {
        return false;
    }
    let mut changed = false;
    for (q, hits, skipped) in got {
        app.found.asked.retain(|a| a.0 != q);
        app.found.warmed.retain(|w| *w != q);
        app.found.adopt(&q);
        let waited = app.found.wait.take_if(|w| w.q == q);
        if skipped {
            // a tab came for a word whose ask was skipped as typed past: asked again, and the press waits
            if waited.is_some() && app.found.ask(&q, Instant::now()) {
                app.found.wait = waited;
            }
            continue;
        }
        let Some((hits, whole)) = hits else {
            continue;
        };
        app.found.keep(q.clone(), hits, whole);
        let open = app.completion.is_some()
            || app
                .tab_pick
                .as_ref()
                .is_some_and(|p| !p.emote_names().is_empty())
            || (waited.is_none() && colon_opens(app, &q));
        if open && app.found.walk.as_ref().is_some_and(|w| w.q == q) {
            join(app);
            changed = true;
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
                changed = true;
            }
        }
    }
    crate::tabwarm::finds(app);
    changed
}

/// candidates ahead of the one in the line whose pictures load before the tab that shows them.
pub(crate) const AHEAD: usize = 5;

/// the first finds the search holds for the word under the caret, as tab would reach them after what the room
/// offers: what the loader is asked for as soon as an answer is in, before any tab.
pub(crate) fn first_finds(app: &App) -> Vec<Emote> {
    if !may_ask(app) {
        return Vec::new();
    }
    let Some((_, word)) = word_at(&app.line.text(), app.line.cursor()) else {
        return Vec::new();
    };
    let Some(q) = catalog::query(searched(&word)).filter(|_| !word.starts_with('@')) else {
        return Vec::new();
    };
    let Some(hits) = app.found.kept(&q) else {
        return Vec::new();
    };
    let typed = word.strip_prefix(':').unwrap_or(&word);
    adds(app, typed, &hits).into_iter().take(AHEAD).collect()
}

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

/// the caret is on a `:word` that no list is open on and no tab is waiting on, whose finds `q` is: its answer
/// opens the list.
fn colon_opens(app: &App, q: &str) -> bool {
    app.tab_pick.is_none()
        && app.completion.is_none()
        && app.found.wait.is_none()
        && app.mode == InputMode::Insert
        && app.line.mode() == edit::Mode::Insert
        && app.found.walk.as_ref().is_some_and(|w| {
            w.q == q
                && colon_word(&app.line.text(), app.line.cursor()).is_some_and(|c| c.1 == w.typed)
        })
}

/// the answer for the open walk's word landed: its finds go on the end of the walk or the list. the `:` list
/// wears the finds' own pictures; with no list open on the `:word`, its answer opens one.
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
    let opens = colon_opens(app, &q);
    let have: Vec<String> = match (&app.completion, &app.tab_pick) {
        (Some(c), _) => c.items().to_vec(),
        (None, Some(p)) => p.emote_names().to_vec(),
        (None, None) if opens => Vec::new(),
        (None, None) => return,
    };
    let new: Vec<Emote> = adds(app, &typed, &hits)
        .into_iter()
        .filter(|e| !have.contains(&e.name))
        .collect();
    let names: Vec<String> = new.iter().map(|e| e.name.clone()).collect();
    let text = app.line.text();
    let span = colon_word(&text, app.line.cursor()).map(|(at, w)| (at, w.chars().count() + 1));
    match (&mut app.completion, &mut app.tab_pick) {
        (Some(c), _) => c.append(names),
        (None, Some(p)) if p.is_colon() => p.append_finds(new.clone()),
        (None, Some(p)) => p.append(names),
        (None, None) => {
            app.tab_pick = span.and_then(|span| {
                crate::tablist::Pick::open_colon_finds(&text, app.focus, span, new.clone())
            });
        }
    }
    if app.tab_pick.as_ref().is_some_and(|p| p.is_colon()) {
        if let Some(p) = app.tab_pick.take() {
            crate::input::request_list_pics(app, &p);
            app.tab_pick = Some(p);
        }
    }
    if let Some(w) = &mut app.found.walk {
        w.offered.extend(new);
    }
}

/// what a sent line's picks ask to be saved. the season's own picture of a name (holiday emotes first) is this
/// line's pick and nothing more: it ships with the line and is never saved, swapped in or added, whatever the
/// setting says by now. the plain copy it stood beside (a search answer) is saved in its place, as an add only: never
/// over a name you own or the room answers. a plain catalog pick is saved as it stands. no plain known = nothing.
pub(crate) fn saves(app: &App, picks: &heatsync_core::catalog::Picks, typed: &str) -> Vec<Emote> {
    picks
        .sent(typed)
        .into_iter()
        .filter_map(|e| {
            if e.season.is_none() {
                return Some(e);
            }
            let p = picks.plain(&e.name)?.clone();
            let held = app.inventory.iter().any(|i| i.name == p.name)
                || app.set_here().get(&p.name).is_some();
            (!held).then_some(p)
        })
        .collect()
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
