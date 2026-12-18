//! holiday emotes first, the fetched half: the season's own picture of an emote name (the santa-hat KEKW
//! that is also called KEKW), asked of heatsync.org (`core::variants`). only with `holiday_emotes_first`
//! on, in a month that is a season, on a tab press in a live chat room: the season and the emote names
//! the offer lists leave the machine (at most a hundred an ask, no login, nothing of yours), never while
//! a line is typed and never in the demo. an answer is cleared against heatsync's content flags like any
//! emote this terminal draws, kept for the run, and joins the open list or walk as the name's second row;
//! the next press has it in the law's order.

use std::sync::mpsc::{self, Receiver, Sender};

use heatsync_core::emote::{Emote, RefKind};
use heatsync_core::seasons::Season;
use heatsync_core::variants::Variants;

use crate::app::{App, Feed};

type Ask = (Season, Vec<String>);
/// what the search said: `None` = no answer (the network, a flag lookup that failed), which is not kept.
type Answer = (Season, Option<Vec<(String, Option<Emote>)>>);

struct Link {
    ask: Sender<Ask>,
    answers: Receiver<Answer>,
    /// a test's end of the wire: the asks, and where it puts the answers. no test ever calls out.
    #[cfg(test)]
    wire: (Receiver<Ask>, Sender<Answer>),
}

#[derive(Default)]
pub(crate) struct State {
    link: Option<Link>,
    /// no server to ask (a bad `HEATSYNC_URL`, no thread): the offer is what is here.
    dead: bool,
    /// what was learned this run
    pub(crate) vars: Variants,
}

#[cfg(test)]
fn spawn() -> Option<Link> {
    let (ask, asks) = mpsc::channel::<Ask>();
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
    let (ask, asks) = mpsc::channel::<Ask>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("season-variants".into())
        .spawn(move || {
            // ends when the app drops its end
            for (season, names) in asks {
                let found = crate::http::season_variants(
                    &base,
                    &heatsync_core::variants::path(season, &names),
                )
                .map(|v| heatsync_core::variants::parse(&v, season, &names))
                .and_then(cleared);
                if tell.send((season, found)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

/// the pictures of an answer minus what heatsync flags (`/api/emote-flags`, the read the emote search and
/// 7tv's personal sets go through). no answer from it = nothing of this one is kept: it is asked again.
#[cfg_attr(test, allow(dead_code))]
fn cleared(found: Vec<(String, Option<Emote>)>) -> Option<Vec<(String, Option<Emote>)>> {
    let pics: Vec<Emote> = found.iter().filter_map(|f| f.1.clone()).collect();
    if pics.is_empty() {
        return Some(found);
    }
    let ids = heatsync_core::cw::ask_ids(&pics);
    let answer = crate::http::emote_flags(&ids)?;
    let clean = heatsync_core::cw::clear(pics, &answer)?;
    Some(
        found
            .into_iter()
            .map(|(n, e)| {
                let ok = e.and_then(|_| {
                    clean
                        .iter()
                        .find(|c| c.name == n && c.kind != RefKind::Gone)
                });
                (n, ok.cloned())
            })
            .collect(),
    )
}

impl State {
    /// the names of `season` due for an ask, sent. false = nothing was sent.
    fn send(&mut self, season: Season, names: &[&str], now: u64) -> bool {
        if self.dead {
            return false;
        }
        let batches = self.vars.due(season, names.iter().copied(), now);
        if batches.is_empty() {
            return false;
        }
        if self.link.is_none() {
            self.link = spawn();
            self.dead = self.link.is_none();
        }
        let Some(l) = &self.link else { return false };
        for b in batches {
            if l.ask.send((season, b)).is_err() {
                self.link = None;
                self.dead = true;
                return false;
            }
        }
        true
    }

    /// the asks since the last look (a test's side of the wire).
    #[cfg(test)]
    pub(crate) fn asked(&self) -> Vec<Ask> {
        self.link
            .as_ref()
            .map_or(Vec::new(), |l| l.wire.0.try_iter().collect())
    }

    /// the server answers (`None`: no answer). it lands on the next `pump`.
    #[cfg(test)]
    pub(crate) fn answer(&mut self, season: Season, found: Option<Vec<(String, Option<Emote>)>>) {
        if self.link.is_none() {
            self.link = spawn();
        }
        let l = self.link.as_ref().expect("a test link");
        l.wire
            .1
            .send((season, found))
            .expect("the app holds its end");
    }
}

/// may this tab ask at all: the feed is live (the demo never calls out) and it is a chat room (a whisper
/// or a post has no emotes to be asked about).
fn may_ask(app: &App) -> bool {
    matches!(app.feed, Feed::Live { .. })
        && app
            .channels
            .get(app.focus)
            .is_some_and(|c| !c.kind.is_special())
}

/// a tab press (or the list's open) offered `names`: the emote names among them, and the word, are asked
/// for the season in force. nothing in a month that is no season's, with the setting off, or in the demo.
pub(crate) fn ask(app: &mut App, names: &[String]) {
    let Some(season) = app.season() else { return };
    if !may_ask(app) {
        return;
    }
    let Some(set) = app.emotes.get(app.focus) else {
        return;
    };
    let emotes: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| set.get(n).is_some())
        .collect();
    let now = crate::clock::now_secs();
    app.found.season.send(season, &emotes, now);
}

/// once per tick: take what was answered. what it taught joins the walk or list open now, as the name's
/// second row, after everything there (nothing already walked moves).
pub(crate) fn pump(app: &mut App) {
    let got: Vec<Answer> = match &app.found.season.link {
        Some(l) => l.answers.try_iter().collect(),
        None => return,
    };
    for (season, found) in got {
        let Some(found) = found else { continue };
        let taught: Vec<Emote> = found.iter().filter_map(|f| f.1.clone()).collect();
        if !app.found.season.vars.learn(season, found) || app.season() != Some(season) {
            continue;
        }
        for e in taught {
            if let Some(c) = &mut app.completion {
                c.append_alt(e);
            } else if let Some(p) = &mut app.tab_pick {
                p.append_alt(e);
            }
        }
    }
}
