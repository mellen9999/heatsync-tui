//! the emote tickets on other people's lines: someone signed out of heatsync files their picks and the line
//! carries the number (`ticket.rs` is the sending side). each number is asked of heatsync once, on a thread of
//! its own, and its picks go on every line that carries it, over the room's copy of a word as any pick is.
//! memory only and bounded; a miss is asked again after a while; a mock feed never calls out.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::Channel;

use crate::app::{App, Feed};
use crate::paints::Paints;

/// tickets held at once.
const CAP: usize = 512;
/// numbers waiting to be asked: past it a line stays plain, and the next line with its number asks.
const WAITING: usize = 64;
/// asks out at once: past it a number waits its turn, so a flood of made-up numbers costs a trickle.
const ASKING: usize = 8;
/// a miss (an unknown number, a network blip) is asked again after this: the sender files before it sends.
const MISS: Duration = Duration::from_secs(30);
/// an ask never answered is made again after this.
const LOST: Duration = Duration::from_secs(60);

enum Held {
    Asked(Instant),
    /// what the ticket holds: empty for a hello, which carries no picks.
    Picks(Arc<[Emote]>),
    Missed(Instant),
}

/// a number and its picks, `None` for a miss.
type Answer = (u32, Option<Vec<Emote>>);

struct Link {
    ask: Sender<u32>,
    answers: Receiver<Answer>,
}

#[derive(Default)]
pub(crate) struct Tickets {
    held: HashMap<u32, Held>,
    /// the order `held` was filled in, oldest first, for eviction.
    order: VecDeque<u32>,
    want: Vec<u32>,
    /// asks sent and not answered yet.
    asking: usize,
    link: Option<Link>,
    /// no server to ask (a bad `HEATSYNC_URL`, no thread): lines stay as they came.
    off: bool,
}

/// `refs` plus `picks`, or `refs` as it was when there are none.
pub(crate) fn with(refs: Option<Arc<EmoteSet>>, picks: &[Emote]) -> Option<Arc<EmoteSet>> {
    if picks.is_empty() {
        return refs;
    }
    let base = refs.as_deref().unwrap_or(EmoteSet::none());
    Some(Arc::new(base.with_picks(picks)))
}

fn spawn() -> Option<Link> {
    let base = crate::hsauth::base_url().ok()?;
    let (ask, asks) = mpsc::channel::<u32>();
    let (tell, answers) = mpsc::channel();
    std::thread::Builder::new()
        .name("tickets".into())
        .spawn(move || {
            // ends when the app drops its end
            for n in asks {
                if tell.send((n, crate::http::ticket_refs(&base, n))).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Link { ask, answers })
}

impl Tickets {
    /// a fresh line's refs with its ticket's picks when they are known; a number not known yet is noted to ask.
    pub(crate) fn attach(
        &mut self,
        ticket: Option<u32>,
        refs: Option<Arc<EmoteSet>>,
        now: Instant,
    ) -> Option<Arc<EmoteSet>> {
        let Some(n) = ticket else {
            return refs;
        };
        let due = match self.held.get(&n) {
            Some(Held::Picks(p)) => return with(refs, p),
            Some(Held::Asked(at)) => now.duration_since(*at) >= LOST,
            Some(Held::Missed(at)) => now.duration_since(*at) >= MISS,
            None => true,
        };
        if due && !self.off && self.want.len() < WAITING && !self.want.contains(&n) {
            self.want.push(n);
        }
        refs
    }

    #[cfg(test)]
    pub(crate) fn hold_for_test(&mut self, n: u32, picks: Vec<Emote>) {
        self.hold(n, Held::Picks(picks.into()));
    }

    /// the server knew the ticket: its line was sent through heatsync, and its sender is a heatsync user.
    pub(crate) fn vouches(&self, ticket: Option<u32>) -> bool {
        ticket.is_some_and(|n| matches!(self.held.get(&n), Some(Held::Picks(_))))
    }

    fn hold(&mut self, n: u32, h: Held) {
        if self.held.insert(n, h).is_none() {
            self.order.push_back(n);
        }
        while self.held.len() > CAP {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            self.held.remove(&old);
        }
    }

    /// once per tick: ask what is wanted, take what was answered. the numbers the server knew, with their
    /// picks (none for a hello).
    fn step(&mut self, now: Instant) -> HashMap<u32, Arc<[Emote]>> {
        let mut fresh = HashMap::new();
        if self.link.is_none() && !self.want.is_empty() && !self.off {
            self.link = spawn();
            self.off = self.link.is_none();
        }
        let Some(link) = &self.link else {
            self.want.clear();
            return fresh;
        };
        let got: Vec<Answer> = link.answers.try_iter().collect();
        self.asking = self.asking.saturating_sub(got.len());
        for (n, picks) in got {
            // only an ask still held is answered: an evicted one would grow the store past its cap
            if !matches!(self.held.get(&n), Some(Held::Asked(_))) {
                continue;
            }
            match picks {
                Some(p) => {
                    let p: Arc<[Emote]> = p.into();
                    fresh.insert(n, p.clone());
                    self.hold(n, Held::Picks(p));
                }
                None => self.hold(n, Held::Missed(now)),
            }
        }
        let room = ASKING.saturating_sub(self.asking).min(self.want.len());
        for n in self.want.drain(..room).collect::<Vec<_>>() {
            self.hold(n, Held::Asked(now));
            self.asking += 1;
            if let Some(link) = &self.link {
                if link.ask.send(n).is_err() {
                    // the thread is gone: nothing more is asked
                    self.link = None;
                    self.off = true;
                    self.want.clear();
                }
            }
        }
        fresh
    }
}

/// the lines already in `channels` that carry one of `fresh`: their picks go on, and their senders are
/// vouched for.
fn rescan(channels: &mut [Channel], paints: &mut Paints, fresh: &HashMap<u32, Arc<[Emote]>>) {
    for ch in channels {
        for m in ch.messages.iter_mut() {
            let Some(p) = m.extra.ticket.and_then(|n| fresh.get(&n)) else {
                continue;
            };
            if !p.is_empty() {
                m.emotes = with(m.emotes.take(), p);
            }
            if let Some(u) = &m.uid {
                paints.vouch(u);
            }
        }
    }
}

/// once per tick, next to the emote sets. a mock feed never calls out. the focused tab's sweep then fetches
/// the pictures of the lines that changed.
pub(crate) fn pump(app: &mut App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        app.tickets.want.clear();
        return;
    }
    let fresh = app.tickets.step(Instant::now());
    if !fresh.is_empty() {
        rescan(&mut app.channels, &mut app.paints, &fresh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::{msg_ref, RefKind};

    fn pick(name: &str) -> Emote {
        let mut e = msg_ref(name, &format!("https://cdn.hs/{name}.webp"), "7tv", false).unwrap();
        e.kind = RefKind::Pick;
        e
    }

    /// a store wired to channels the test holds: what it asks, and a way to answer.
    fn wired() -> (Tickets, Receiver<u32>, Sender<Answer>) {
        let (ask, asks) = mpsc::channel();
        let (tell, answers) = mpsc::channel();
        let t = Tickets {
            link: Some(Link { ask, answers }),
            ..Tickets::default()
        };
        (t, asks, tell)
    }

    fn has(refs: &Option<Arc<EmoteSet>>, name: &str) -> bool {
        refs.as_deref().is_some_and(|r| r.get(name).is_some())
    }

    #[test]
    fn a_number_is_asked_once_and_its_picks_ride_every_line_after() {
        let (mut t, asks, tell) = wired();
        let now = Instant::now();
        assert!(t.attach(Some(7), None, now).is_none());
        t.attach(Some(7), None, now);
        assert!(t.attach(None, None, now).is_none());
        t.step(now);
        assert_eq!(asks.try_iter().collect::<Vec<_>>(), [7], "asked once");
        // asked and not answered yet: not asked again
        t.attach(Some(7), None, now);
        t.step(now);
        assert!(asks.try_recv().is_err());
        tell.send((7, Some(vec![pick("Pog")]))).unwrap();
        let fresh = t.step(now);
        assert!(fresh.contains_key(&7));
        assert!(has(&t.attach(Some(7), None, now), "Pog"));
        assert!(!has(&t.attach(Some(8), None, now), "Pog"));
    }

    #[test]
    fn a_miss_is_asked_again_after_a_while_and_a_hello_holds_nothing() {
        let (mut t, asks, tell) = wired();
        let now = Instant::now();
        t.attach(Some(1), None, now);
        t.attach(Some(2), None, now);
        t.step(now);
        tell.send((1, None)).unwrap();
        tell.send((2, Some(Vec::new()))).unwrap();
        let fresh = t.step(now);
        assert!(fresh[&2].is_empty(), "a hello is known and holds no picks");
        assert!(!fresh.contains_key(&1));
        assert!(t.vouches(Some(2)) && !t.vouches(Some(1)) && !t.vouches(None));
        asks.try_iter().count();
        t.attach(Some(1), None, now + Duration::from_secs(5));
        t.attach(Some(2), None, now + MISS);
        t.step(now);
        assert!(asks.try_recv().is_err(), "too soon, and a hello is known");
        t.attach(Some(1), None, now + MISS);
        t.step(now + MISS);
        assert_eq!(asks.try_iter().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_few_asks_are_out_at_once_and_the_rest_wait_their_turn() {
        let (mut t, asks, tell) = wired();
        let now = Instant::now();
        for n in 0..20 {
            t.attach(Some(n), None, now);
        }
        t.step(now);
        let first: Vec<u32> = asks.try_iter().collect();
        assert_eq!(first.len(), ASKING);
        t.step(now);
        assert!(
            asks.try_recv().is_err(),
            "none more until some are answered"
        );
        for n in &first[..3] {
            tell.send((*n, None)).unwrap();
        }
        t.step(now);
        assert_eq!(asks.try_iter().count(), 3);
    }

    #[test]
    fn the_store_and_its_queue_are_bounded() {
        let (mut t, asks, tell) = wired();
        let now = Instant::now();
        for n in 0..1000 {
            t.attach(Some(n), None, now);
        }
        assert_eq!(t.want.len(), WAITING);
        // every ask answered as a miss, far past what the store holds
        for n in 0..(2 * CAP as u32) {
            t.attach(Some(n), None, now);
            t.step(now);
            for asked in asks.try_iter() {
                tell.send((asked, None)).unwrap();
            }
        }
        t.step(now);
        assert!(t.held.len() <= CAP && t.order.len() <= CAP);
        // an answer to an evicted ask is not held
        let evicted = (0..2000)
            .find(|n| !t.held.contains_key(n) && !t.want.contains(n))
            .unwrap();
        tell.send((evicted, Some(vec![pick("Pog")]))).unwrap();
        assert!(!t.step(now).contains_key(&evicted));
        assert!(!t.held.contains_key(&evicted));
    }

    fn line(text: &str, ticket: Option<u32>) -> heatsync_core::Message {
        heatsync_core::Message {
            platform: heatsync_core::Platform::Twitch,
            user: "someone".into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            reply_to: None,
            id: None,
            gone: None,
            note: None,
            uid: None,
            extra: heatsync_core::Extra {
                ticket,
                ..Default::default()
            },
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
        }
    }

    #[test]
    fn an_answer_puts_its_picks_on_the_lines_already_there() {
        let mut ch = Channel::new("xqc", heatsync_core::Platform::Twitch, 10);
        ch.messages.push_back(line("hi Pog", Some(3)));
        ch.messages.push_back(line("Pog plain", None));
        let mut hello = line("hey", Some(4));
        hello.uid = Some("44".into());
        ch.messages.push_back(hello);
        ch.messages[0].uid = Some("33".into());
        let mut chans = vec![ch];
        let mut paints = Paints::new();
        let fresh = HashMap::from([
            (3u32, Arc::<[Emote]>::from(vec![pick("Pog")])),
            (4u32, Arc::<[Emote]>::from(Vec::new())),
        ]);
        rescan(&mut chans, &mut paints, &fresh);
        let ms = &chans[0].messages;
        assert!(ms[0].refs().get("Pog").is_some());
        assert!(
            ms[1].refs().get("Pog").is_none(),
            "a line without the ticket"
        );
        assert!(ms[2].emotes.is_none(), "a hello adds no refs");
        // both senders sent through heatsync
        for u in ["33", "44"] {
            assert!(paints.look_for(Some(u), "x", true).is_some_and(|l| l.known));
        }
    }
}
