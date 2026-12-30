//! what `follow:colors` told this run, and twitch's own chat colour for the streamers of went-live rows: a channel
//! login's colour, for a twitch name that no chat line has coloured yet. memory only. (the went-live rows themselves
//! are not kept here: they sit in chat, never in the mentions tab.)
//!
//! a row names a streamer nobody has heard in chat, so with no heatsync login no colour came with it. twitch's public gql
//! knows each person's chat colour (what the desktop app and the extension show): it is asked in the background, a batch
//! at a time, spaced, once per login, and the row restyles when it lands. a draw only reads what is held.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// the most colours held; the oldest go first.
const CAP: usize = 1024;
/// the most names a draw may note between two pumps.
const NOTE_CAP: usize = 64;
/// the most logins waiting for a call.
const WAIT_CAP: usize = 256;
/// minimum spacing of calls: a trickle, never a burst against twitch.
const SPACING: Duration = Duration::from_millis(500);
/// a failed call waits this long before its logins go again.
const RETRY: Duration = Duration::from_secs(30);

type Answer = Option<Vec<(String, Option<String>)>>;
type Fetch = fn(&[String]) -> Answer;

pub struct FollowLog {
    /// channel login (lowercase) → `#rrggbb`, from `follow:colors`.
    colors: HashMap<String, String>,
    /// login → twitch's own chat colour (`None`: they never picked one), as looked up.
    chat: HashMap<String, Option<String>>,
    order: VecDeque<String>,
    wanted: Vec<String>,
    queued: HashSet<String>,
    /// names a draw met that no one has coloured, noted from `&self` and taken into `wanted` on the next pump
    noted: Mutex<Vec<String>>,
    inflight: bool,
    next_at: Option<Instant>,
    tx: Sender<(Vec<String>, Answer)>,
    rx: Receiver<(Vec<String>, Answer)>,
}

impl Default for FollowLog {
    fn default() -> FollowLog {
        let (tx, rx) = channel();
        FollowLog {
            colors: HashMap::new(),
            chat: HashMap::new(),
            order: VecDeque::new(),
            wanted: Vec::new(),
            queued: HashSet::new(),
            noted: Mutex::new(Vec::new()),
            inflight: false,
            next_at: None,
            tx,
            rx,
        }
    }
}

impl FollowLog {
    /// fold in a colour map. true = something changed.
    pub fn set_colors(&mut self, colors: Vec<(String, String)>) -> bool {
        let mut changed = false;
        for (k, v) in colors {
            changed |= self.colors.insert(k, v.clone()) != Some(v);
        }
        changed
    }

    /// a twitch login's colour: the `follow:colors` map's, else twitch's own as looked up.
    pub fn login_color(&self, login: &str) -> Option<&str> {
        let k = login.to_lowercase();
        self.colors
            .get(&k)
            .map(String::as_str)
            .or_else(|| self.chat.get(&k)?.as_deref())
    }

    /// ask twitch for a login's chat colour, once, unless the map or an earlier ask already has it.
    pub fn want(&mut self, login: &str) {
        let k = login.to_lowercase();
        if !crate::http::plain_login(&k)
            || self.colors.contains_key(&k)
            || self.chat.contains_key(&k)
            || self.queued.contains(&k)
            || self.wanted.len() >= WAIT_CAP
        {
            return;
        }
        self.queued.insert(k.clone());
        self.wanted.push(k);
    }

    /// a name a draw met with no colour known (a tag nobody in the room has spoken as): remembered for the
    /// next pump, which asks twitch for it. all a draw does is this: no call, no wait.
    pub fn note(&self, login: &str) {
        let k = login.to_lowercase();
        if !crate::http::plain_login(&k)
            || self.login_color(&k).is_some()
            || self.chat.contains_key(&k)
        {
            return;
        }
        if let Ok(mut n) = self.noted.lock() {
            if n.len() < NOTE_CAP && !n.contains(&k) {
                n.push(k);
            }
        }
    }

    /// take in a finished call and start the next when due, off this thread. true = a colour landed (redraw).
    pub fn pump(&mut self) -> bool {
        self.pump_with(crate::http::twitch_chat_colors)
    }

    fn pump_with(&mut self, fetch: Fetch) -> bool {
        let mut landed = false;
        let noted = self.noted.get_mut().map(std::mem::take).unwrap_or_default();
        for k in noted {
            self.want(&k);
        }
        while let Ok((logins, got)) = self.rx.try_recv() {
            self.inflight = false;
            match got {
                Some(rows) => {
                    for (login, color) in rows {
                        landed |= color.is_some();
                        self.hold(login, color);
                    }
                    // asked and not answered (a login twitch dropped from the reply): known as none
                    for l in logins {
                        if self.queued.remove(&l) {
                            self.hold(l, None);
                        }
                    }
                }
                None => {
                    self.next_at = Some(Instant::now() + RETRY);
                    self.wanted.extend(logins);
                }
            }
        }
        if self.inflight
            || self.wanted.is_empty()
            || self.next_at.is_some_and(|t| Instant::now() < t)
        {
            return landed;
        }
        // newest rows first: they are at the bottom of the screen
        let from = self.wanted.len().saturating_sub(crate::http::COLOR_BATCH);
        let logins: Vec<String> = self.wanted.drain(from..).collect();
        self.inflight = true;
        self.next_at = Some(Instant::now() + SPACING);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let got = fetch(&logins);
            let _ = tx.send((logins, got));
        });
        landed
    }

    fn hold(&mut self, login: String, color: Option<String>) {
        self.queued.remove(&login);
        if self.chat.insert(login.clone(), color).is_none() {
            self.order.push_back(login);
        }
        while self.chat.len() > CAP {
            match self.order.pop_front() {
                Some(old) => {
                    self.chat.remove(&old);
                }
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_map_folds_in_and_answers_by_lowercase_login() {
        let mut l = FollowLog::default();
        assert_eq!(l.login_color("C_7"), None);
        assert!(l.set_colors(vec![("c_7".into(), "#ff0000".into())]));
        assert!(!l.set_colors(vec![("c_7".into(), "#ff0000".into())]));
        assert_eq!(l.login_color("C_7"), Some("#ff0000"));
    }

    fn stub(logins: &[String]) -> Answer {
        Some(
            logins
                .iter()
                .map(|l| (l.clone(), (l != "plain_1").then(|| "#b22222".to_string())))
                .collect(),
        )
    }

    fn settle(l: &mut FollowLog, f: Fetch) {
        let began = Instant::now();
        while l.inflight || !l.wanted.is_empty() {
            l.next_at = None;
            l.pump_with(f);
            assert!(began.elapsed() < Duration::from_secs(5), "no answer");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // heller, bobross, greekgodx on 12-29: no colour came with the row, twitch has theirs
    #[test]
    fn a_streamer_nobody_coloured_is_asked_of_twitch_once_and_the_map_still_wins() {
        let mut l = FollowLog::default();
        for who in ["Heller", "heller", "plain_1", "bad name", ""] {
            l.want(who);
        }
        assert_eq!(
            l.wanted,
            ["heller", "plain_1"],
            "once each, plain logins only"
        );
        assert_eq!(
            l.login_color("heller"),
            None,
            "nothing is read before it lands"
        );
        settle(&mut l, stub);
        assert_eq!(l.login_color("HELLER"), Some("#b22222"));
        assert_eq!(
            l.login_color("plain_1"),
            None,
            "twitch has none: the steady colour made from the name"
        );
        l.want("heller");
        l.want("plain_1");
        assert!(
            l.wanted.is_empty(),
            "answered, even with no colour: never asked again"
        );
        l.set_colors(vec![("heller".into(), "#00ff00".into())]);
        assert_eq!(
            l.login_color("heller"),
            Some("#00ff00"),
            "the server's map first"
        );
    }

    #[test]
    fn a_name_a_draw_met_is_asked_of_twitch_on_the_next_pump_and_never_twice() {
        let mut l = FollowLog::default();
        // a draw only notes: nothing is queued or called from `&self`
        l.note("Ghost_9");
        l.note("ghost_9");
        l.note("bad name");
        assert!(l.wanted.is_empty() && !l.inflight);
        l.pump_with(stub);
        settle(&mut l, stub);
        assert_eq!(l.login_color("ghost_9"), Some("#b22222"));
        assert_eq!(l.login_color("bad name"), None);
        // answered, even with none: a later draw notes nothing
        l.note("plain_1");
        l.pump_with(stub);
        settle(&mut l, stub);
        l.note("ghost_9");
        l.note("plain_1");
        assert!(l.noted.lock().unwrap().is_empty());
    }

    #[test]
    fn a_draw_cannot_note_more_than_the_cap_between_pumps() {
        let l = FollowLog::default();
        for i in 0..(NOTE_CAP + 40) {
            l.note(&format!("name_{i}"));
        }
        assert_eq!(l.noted.lock().unwrap().len(), NOTE_CAP);
    }

    #[test]
    fn a_failed_call_asks_again_later_and_holds_nothing() {
        let mut l = FollowLog::default();
        l.want("amy_7");
        l.pump_with(|_| None);
        let began = Instant::now();
        while l.inflight {
            l.pump_with(|_| None);
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(l.wanted, ["amy_7"]);
        assert!(l
            .next_at
            .is_some_and(|t| t > Instant::now() + Duration::from_secs(20)));
        assert_eq!(l.login_color("amy_7"), None);
    }
}
