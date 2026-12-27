//! one streamer, one tab: picking or joining a channel opens it at once with the leg you named, asks
//! heatsync (once per name, off the draw) which other accounts the streamer holds, and the tab gains
//! them when the answer lands: z_strm_01 on twitch + a_strm_01 on kick + their youtube. the answer
//! is the profile route the site and the desktop app read (`heatsync_core::accounts`), public, so it
//! works signed out. a tab that is already open for one of those legs gets the rest instead of a
//! twin. a leg taken out of a tab stays out of it (`removed`): it does not come back on a later pick, on this
//! device or any other (`legsOff` of the account's entry, `learn`), until the person names it again (`added`).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::app::App;
use crate::net::Sub;
use heatsync_core::accounts::Accounts;
use heatsync_core::Platform;

/// the most answers kept for the session; past it the memory starts over (a name is one small ask).
const KEEP: usize = 128;

/// the channel a pick or join named: the leg that opened (or focused) the tab, and the name the
/// profile route is asked by (a youtube video is asked by its channel's `@handle`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Anchor {
    sub: (Platform, String),
    ask: (Platform, String),
}

type Answer = (Anchor, Option<Accounts>);

/// how a name is asked: the real route live, a stand-in in a test, nothing in the demo.
type Fetch = fn(Platform, &str) -> Option<Accounts>;

pub(crate) struct Linked {
    pub(crate) fetch: Option<Fetch>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    /// what the route answered, by name asked.
    known: HashMap<(Platform, String), Accounts>,
    /// asks in the air, and whether the tab they will fill was made by that pick.
    asking: HashMap<Anchor, bool>,
    /// legs taken out of a tab by hand: (a leg still in the tab, the platform taken out).
    off: HashSet<(Platform, String, Platform)>,
}

impl Linked {
    /// the live app: names are asked of heatsync.
    pub(crate) fn live() -> Linked {
        Linked {
            fetch: Some(crate::http::profile_accounts),
            ..Linked::default()
        }
    }
}

impl Default for Linked {
    fn default() -> Self {
        let (tx, rx) = channel();
        Linked {
            fetch: None,
            tx,
            rx,
            known: HashMap::new(),
            asking: HashMap::new(),
            off: HashSet::new(),
        }
    }
}

/// what a pick or join names, when it names one channel: `also` is a youtube row's other names.
/// a merge of several channels is the person's own lineup and is left alone.
pub(crate) fn anchor_of(tok: &str, also: &[String]) -> Option<Anchor> {
    let subs = crate::parse_tab(tok);
    let [(p, n)] = subs.as_slice() else {
        return None;
    };
    let ask_name = match p {
        Platform::Twitch | Platform::Kick => n.to_ascii_lowercase(),
        Platform::Youtube => std::iter::once(n)
            .chain(also)
            .find_map(|h| h.strip_prefix('@'))?
            .to_ascii_lowercase(),
    };
    Some(Anchor {
        sub: (*p, n.clone()),
        ask: (*p, ask_name),
    })
}

/// is a tab already holding the channel a pick names? asked before the pick opens it.
pub(crate) fn held(app: &App, a: &Anchor) -> bool {
    app.channels.iter().any(|c| c.matches(a.sub.0, &a.sub.1))
}

/// the tab for `a` is open (made by this pick when `fresh`): ask for its other accounts, or give it
/// what was already learned. never waits: the answer arrives in `drain`.
pub(crate) fn ask(app: &mut App, a: Anchor, fresh: bool) {
    if !held(app, &a) {
        return; // the open was refused: nothing to fill
    }
    if let Some(k) = app.linked.known.get(&a.ask).cloned() {
        apply(app, &a, &k, fresh);
        return;
    }
    // the demo and the tests never touch the network: they have no way to ask
    let Some(fetch) = app.linked.fetch else {
        return;
    };
    if app.linked.asking.contains_key(&a) {
        return;
    }
    app.linked.asking.insert(a.clone(), fresh);
    let tx = app.linked.tx.clone();
    std::thread::spawn(move || {
        let (p, n) = a.ask.clone();
        let _ = tx.send((a, fetch(p, &n)));
    });
}

/// land the answers that came in: the tabs they were asked for gain their legs.
pub(crate) fn drain(app: &mut App) {
    while let Ok((a, got)) = app.linked.rx.try_recv() {
        let fresh = app.linked.asking.remove(&a).unwrap_or(false);
        // an ask that failed is not remembered: the next pick of the name asks again
        let Some(k) = got else { continue };
        if app.linked.known.len() >= KEEP {
            app.linked.known.clear();
        }
        app.linked.known.insert(a.ask.clone(), k.clone());
        apply(app, &a, &k, fresh);
    }
}

/// the chats taken out of a tab that is still open, as the config keeps them (`legs_off`): so a restart does not
/// forget one, signed in or not. sorted, so the file only changes when they do.
pub(crate) fn kept(app: &App) -> Vec<String> {
    let mut out: Vec<String> = app
        .linked
        .off
        .iter()
        .filter(|(p, n, _)| app.channels.iter().any(|c| c.matches(*p, n)))
        .map(|(p, n, taken)| format!("{}:{n}>{}", p.id(), taken.id()))
        .collect();
    out.sort();
    out
}

/// what the config kept (`kept`), back in the memory the heal reads.
pub(crate) fn restore(app: &mut App, kept: &[String]) {
    for k in kept {
        let parsed = k.split_once('>').and_then(|(leg, taken)| {
            let (p, n) = leg.split_once(':')?;
            Some((
                Platform::from_id(p)?,
                n.to_string(),
                Platform::from_id(taken)?,
            ))
        });
        if let Some(t) = parsed {
            app.linked.off.insert(t);
        }
    }
}

/// the account's list says which chats were taken out of which tab (`legsOff`): remembered the same way, so a
/// tab that opens from the list, or a pick of its streamer, does not fill one in. only adds: a chat taken out
/// here and not written yet is not forgotten by a list that has not heard of it.
pub(crate) fn learn(app: &mut App, list: &[heatsync_core::tabwrite::Raw]) {
    for e in list {
        let off = heatsync_core::tabwrite::off_platforms(e);
        let Some(tab) = heatsync_core::proto::tab_of(e) else {
            continue;
        };
        for (p, n) in &tab {
            for taken in &off {
                app.linked.off.insert((*p, n.to_ascii_lowercase(), *taken));
            }
        }
    }
}

/// a channel of `platform` was put in the tab `held` (typed in, picked): it is no longer taken out.
pub(crate) fn added(app: &mut App, platform: Platform, held: &[Sub]) {
    for (p, n) in held {
        app.linked
            .off
            .remove(&(*p, n.to_ascii_lowercase(), platform));
    }
}

/// a leg taken out of the tab `left` still holds: remembered, so a later pick of any of them does
/// not put it back.
pub(crate) fn removed(app: &mut App, taken: Platform, left: &[Sub]) {
    for (p, n) in left {
        app.linked.off.insert((*p, n.to_ascii_lowercase(), taken));
    }
}

fn index(app: &App, s: &(Platform, String)) -> Option<usize> {
    app.channels.iter().position(|c| c.matches(s.0, &s.1))
}

/// give the tab holding `a` the legs of `k` it lacks. a platform the tab already has is the tab's own
/// (never swapped, never a second one); a leg taken out by hand stays out; a leg open in another tab
/// is not opened twice: when the tab is the one this pick just made it moves into that tab, and
/// the tab that held the leg is the one in front.
fn apply(app: &mut App, a: &Anchor, k: &Accounts, fresh: bool) {
    let mut i = match index(app, &a.sub) {
        Some(i) => i,
        None => return,
    };
    let mut fresh = fresh;
    let mut changed = false;
    for (p, n) in k.legs() {
        if app.channels[i].subs().any(|(q, _)| q == p) {
            continue;
        }
        // any channel the tab holds can say it: the pick's own, or one the account's entry named
        if app.channels[i]
            .subs()
            .any(|(q, n)| app.linked.off.contains(&(q, n.to_ascii_lowercase(), p)))
        {
            continue;
        }
        let elsewhere = app
            .channels
            .iter()
            .position(|c| c.matches(p, &n))
            .filter(|j| *j != i);
        if let Some(j) = elsewhere {
            let lone = app.channels[i].subs().count() == 1;
            let fits = !app.channels[j].subs().any(|(q, _)| q == a.sub.0)
                && app.channels[j].room_for(a.sub.0);
            if fresh && lone && fits {
                i = absorb(app, i, j, &a.sub);
                fresh = false;
                changed = true;
            }
            continue;
        }
        if !app.channels[i].room_for(p) {
            continue;
        }
        app.channels[i].extra.push((p, n.clone()));
        crate::input::start_sub(app, p, &n);
        changed = true;
    }
    if changed {
        crate::save_state(app);
    }
}

/// the tab `from` (one leg, made a moment ago) goes into the tab `into` that already holds the other
/// leg of the same streamer. returns where `into` is now.
fn absorb(app: &mut App, from: usize, into: usize, leg: &(Platform, String)) -> usize {
    crate::special::on_close(app, from);
    app.channels.remove(from);
    app.emotes.remove(from);
    let into = into - usize::from(into > from);
    app.channels[into].extra.push(leg.clone());
    // named by the pick: the platform is back in that tab
    let held: Vec<Sub> = app.channels[into]
        .subs()
        .map(|(p, n)| (p, n.to_string()))
        .collect();
    added(app, leg.0, &held);
    // the leg stays joined (its tab only changed); its emotes and history are asked again for the new tab
    crate::input::start_sub(app, leg.0, &leg.1);
    app.focus = match app.focus {
        f if f == from => into,
        f if f > from => f - 1,
        f => f,
    };
    app.manage_cursor = app.manage_cursor.min(app.channels.len().saturating_sub(1));
    into
}

#[cfg(test)]
mod tests;
