//! the focused twitch tab's prediction: asked of twitch's public gql off the draw path, every
//! 15s while one is up and a slow look otherwise, never for a tab you are not on, one request
//! at a time. a failed answer keeps what showed and backs off. `--mock` is seeded, never asked.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use heatsync_core::pred::{self, Pred, Row};
use heatsync_core::{Channel, Platform};

const LIVE_EVERY: Duration = Duration::from_secs(15);
const IDLE_EVERY: Duration = Duration::from_secs(45);
const BACKOFF_MAX: Duration = Duration::from_secs(180);
/// a request that never came back is forgotten after this
const LOST: Duration = Duration::from_secs(30);
/// a session holds a few tabs; past this the oldest answers are not kept
const MAX_CHANNELS: usize = 64;
/// closed predictions are remembered this many deep (a prediction lives minutes; the oldest is let go)
const MAX_CLOSED: usize = 20;

type Answer = (String, Option<Option<Pred>>);

#[derive(Default)]
struct Entry {
    /// `None` until twitch has answered once
    pred: Option<Option<Pred>>,
    failed: u32,
    asked: Option<Instant>,
    inflight: bool,
}

impl Entry {
    fn gap(&self) -> Duration {
        if self.failed > 0 {
            IDLE_EVERY
                .saturating_mul(1 << self.failed.min(4))
                .min(BACKOFF_MAX)
        } else if self
            .pred
            .as_ref()
            .is_some_and(|p| p.as_ref().is_some_and(Pred::live))
        {
            LIVE_EVERY
        } else {
            IDLE_EVERY
        }
    }

    fn due(&self, now: Instant) -> bool {
        match self.asked {
            None => true,
            Some(at) if self.inflight => now.duration_since(at) >= LOST,
            Some(at) => now.duration_since(at) >= self.gap(),
        }
    }
}

pub(crate) struct Preds {
    map: HashMap<String, Entry>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    /// what the row last said, to repaint only when the words or the clock change
    sig: Option<Row>,
    /// `--mock`: nothing is asked
    mock: bool,
    /// the ids of predictions the viewer closed, oldest first. memory only, like a dismissed pin: a
    /// new prediction has a new id and shows, a restart shows the open one again.
    closed: Vec<String>,
}

impl Default for Preds {
    fn default() -> Self {
        let (tx, rx) = channel();
        Preds {
            map: HashMap::new(),
            tx,
            rx,
            sig: None,
            mock: false,
            closed: Vec::new(),
        }
    }
}

/// the twitch channel a tab's prediction is about: its first twitch source, lowercase.
pub(crate) fn login_of(ch: &Channel) -> Option<String> {
    ch.subs()
        .find(|(p, _)| *p == Platform::Twitch)
        .map(|(_, n)| n.to_lowercase())
}

impl Preds {
    /// `--mock`: these are the answers, and twitch is never asked.
    pub(crate) fn seeded(preds: Vec<(String, Pred)>) -> Preds {
        let mut p = Preds {
            mock: true,
            ..Preds::default()
        };
        for (login, pred) in preds {
            p.map.insert(
                login,
                Entry {
                    pred: Some(Some(pred)),
                    ..Entry::default()
                },
            );
        }
        p
    }

    /// what the prediction row says for `login` at `now` (unix seconds), and the id of the
    /// prediction it is about. `None` when there is none, it is too old, or it was closed.
    pub(crate) fn shown(&self, login: &str, now: i64) -> Option<(Row, &str)> {
        let p = self.map.get(login)?.pred.as_ref()?.as_ref()?;
        if self.closed.contains(&p.id) {
            return None;
        }
        Some((pred::row(p, now)?, p.id.as_str()))
    }

    /// what the prediction row says for `login` at `now` (unix seconds).
    pub(crate) fn row(&self, login: &str, now: i64) -> Option<Row> {
        self.shown(login, now).map(|(r, _)| r)
    }

    /// a test stands twitch's next answer in for `login`, keeping what was closed.
    #[cfg(test)]
    pub(crate) fn hold(&mut self, login: &str, pred: Pred) {
        let e = self.map.entry(login.to_string()).or_default();
        e.pred = Some(Some(pred));
    }

    /// close one prediction by id: its row is gone for good, the next one (another id) shows.
    /// only the row is hidden, nothing is sent to twitch and no bet is touched.
    pub(crate) fn close(&mut self, id: &str) {
        if self.closed.iter().any(|c| c == id) {
            return;
        }
        if self.closed.len() >= MAX_CLOSED {
            self.closed.remove(0);
        }
        self.closed.push(id.to_string());
    }

    /// close the prediction `login`'s row shows right now; false = none is showing.
    pub(crate) fn close_shown(&mut self, login: &str, now: i64) -> bool {
        let Some(id) = self.shown(login, now).map(|(_, id)| id.to_string()) else {
            return false;
        };
        self.close(&id);
        true
    }

    /// a prediction may have just changed (a mod action landed): ask twitch again at the next
    /// tick instead of at the next slow look. never for a room not looked at, never twice at once.
    pub(crate) fn ask_again(&mut self, login: &str) {
        if let Some(e) = self.map.get_mut(login).filter(|e| !e.inflight) {
            e.asked = None;
        }
    }

    /// land answers, ask if one is due, and say whether the row changed. `focus` is the
    /// focused tab; `now` is unix seconds.
    pub(crate) fn tick(&mut self, focus: Option<&Channel>, at: Instant, now: i64) -> bool {
        while let Ok((login, res)) = self.rx.try_recv() {
            let Some(e) = self.map.get_mut(&login) else {
                continue;
            };
            e.inflight = false;
            match res {
                Some(p) => {
                    e.failed = 0;
                    e.pred = Some(p);
                }
                None => e.failed = e.failed.saturating_add(1),
            }
        }
        let login = focus.and_then(login_of);
        if let Some(login) = login.as_deref().filter(|_| !self.mock) {
            if !self.map.contains_key(login) && self.map.len() >= MAX_CHANNELS {
                self.map.clear();
            }
            let e = self.map.entry(login.to_string()).or_default();
            if e.due(at) {
                e.asked = Some(at);
                e.inflight = true;
                let (tx, login) = (self.tx.clone(), login.to_string());
                std::thread::spawn(move || {
                    let _ = tx.send((login.clone(), crate::http::twitch_prediction(&login, now)));
                });
            }
        }
        let now_row = login.and_then(|l| self.row(&l, now));
        let changed = now_row != self.sig;
        self.sig = now_row;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::pred::{Outcome, State};

    fn live() -> Pred {
        Pred {
            id: "1".into(),
            title: "t".into(),
            state: State::Active,
            opened: 1000,
            ended: 0,
            window: 60,
            outcomes: ["a", "b"]
                .map(|t| Outcome {
                    title: t.into(),
                    points: 1,
                    won: false,
                })
                .to_vec(),
        }
    }

    #[test]
    fn it_asks_fast_while_one_is_up_slow_otherwise_and_backs_off_on_failure() {
        let mut e = Entry::default();
        assert!(e.due(Instant::now()), "never asked: ask now");
        e.pred = Some(None);
        assert_eq!(e.gap(), IDLE_EVERY);
        e.pred = Some(Some(live()));
        assert_eq!(e.gap(), LIVE_EVERY);
        e.failed = 1;
        assert_eq!(e.gap(), IDLE_EVERY * 2);
        e.failed = 40;
        assert_eq!(e.gap(), BACKOFF_MAX, "never longer than three minutes");
    }

    #[test]
    fn one_request_at_a_time_until_it_is_lost() {
        let t0 = Instant::now();
        let e = Entry {
            asked: Some(t0),
            inflight: true,
            ..Entry::default()
        };
        assert!(!e.due(t0 + Duration::from_secs(29)));
        assert!(
            e.due(t0 + LOST),
            "a request that never came back is forgotten"
        );
    }

    #[test]
    fn a_mod_action_makes_the_next_tick_ask_instead_of_waiting_the_slow_look() {
        let mut e = Entry::default();
        let t0 = Instant::now();
        e.asked = Some(t0);
        assert!(!e.due(t0 + Duration::from_secs(5)), "just asked: waits");
        let mut p = Preds::default();
        p.map.insert("forsen".into(), e);
        p.ask_again("forsen");
        assert!(p.map["forsen"].due(t0 + Duration::from_secs(5)));
        // one still on its way is not asked a second time
        let busy = Entry {
            asked: Some(t0),
            inflight: true,
            ..Entry::default()
        };
        p.map.insert("busy".into(), busy);
        p.ask_again("busy");
        assert!(!p.map["busy"].due(t0 + Duration::from_secs(5)));
        p.ask_again("nobody");
    }

    #[test]
    fn a_seeded_demo_shows_its_row_and_asks_nobody() {
        let mut p = Preds::seeded(vec![("xqc".into(), live())]);
        let ch = Channel::new("XQC", Platform::Twitch, 8);
        assert!(p.tick(Some(&ch), Instant::now(), 1010), "the row appeared");
        assert!(p.row("xqc", 1010).is_some());
        assert!(
            !p.tick(Some(&ch), Instant::now(), 1010),
            "same second: no repaint"
        );
        assert!(p.tick(Some(&ch), Instant::now(), 1011), "the clock moved");
        assert!(p.rx.try_recv().is_err(), "nothing was asked");
    }

    #[test]
    fn a_tab_with_no_twitch_leg_has_no_row() {
        let ch = Channel::new("somekick", Platform::Kick, 8);
        assert_eq!(login_of(&ch), None);
        let mut kick_and_twitch = Channel::new("k", Platform::Kick, 8);
        kick_and_twitch.extra.push((Platform::Twitch, "Tw".into()));
        assert_eq!(login_of(&kick_and_twitch).as_deref(), Some("tw"));
    }

    fn numbered(id: &str) -> Pred {
        Pred {
            id: id.into(),
            ..live()
        }
    }

    fn swap(p: &mut Preds, login: &str, pred: Pred) {
        p.map.insert(
            login.into(),
            Entry {
                pred: Some(Some(pred)),
                ..Entry::default()
            },
        );
    }

    #[test]
    fn closing_hides_that_prediction_and_a_new_id_shows_normally() {
        let mut p = Preds::seeded(vec![("xqc".into(), numbered("a"))]);
        assert!(p.row("xqc", 1010).is_some());
        assert_eq!(p.shown("xqc", 1010).map(|(_, id)| id), Some("a"));
        assert!(p.close_shown("xqc", 1010));
        assert!(p.row("xqc", 1010).is_none(), "the closed one stays gone");
        assert!(p.row("xqc", 1011).is_none(), "on every later look too");
        assert!(!p.close_shown("xqc", 1010), "nothing is showing to close");
        // twitch sends the next one: a different id shows
        swap(&mut p, "xqc", numbered("b"));
        assert!(p.row("xqc", 1010).is_some());
        // and the same old one coming back is still closed
        swap(&mut p, "xqc", numbered("a"));
        assert!(p.row("xqc", 1010).is_none());
    }

    #[test]
    fn a_closed_row_repaints_away_on_the_next_tick() {
        let mut p = Preds::seeded(vec![("xqc".into(), numbered("a"))]);
        let ch = Channel::new("XQC", Platform::Twitch, 8);
        assert!(p.tick(Some(&ch), Instant::now(), 1010));
        p.close("a");
        assert!(p.tick(Some(&ch), Instant::now(), 1010), "the row left");
        assert!(!p.tick(Some(&ch), Instant::now(), 1010), "then it is quiet");
    }

    #[test]
    fn only_the_last_twenty_closed_are_remembered_and_none_twice() {
        let mut p = Preds::default();
        for i in 0..MAX_CLOSED + 5 {
            p.close(&format!("id{i}"));
        }
        p.close("id24");
        assert_eq!(p.closed.len(), MAX_CLOSED);
        assert_eq!(p.closed.first().map(String::as_str), Some("id5"));
        assert_eq!(p.closed.last().map(String::as_str), Some("id24"));
    }

    #[test]
    fn a_closed_prediction_is_only_hidden_never_changed() {
        let mut p = Preds::seeded(vec![("xqc".into(), numbered("a"))]);
        p.close("a");
        let kept = p.map["xqc"].pred.clone().flatten().expect("still held");
        assert_eq!(kept, numbered("a"), "the answer itself is untouched");
        assert!(p.rx.try_recv().is_err(), "nothing was asked or sent");
    }
}
