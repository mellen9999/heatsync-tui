//! a link's title under the line that has it (`link_previews`, off by default; always off in streamer mode).
//! heatsync's own resolver answers (`GET /api/embed/resolve?url=…`, the one the site's embeds use): the
//! link goes to heatsync.org and nowhere else, never to the link's own host, so a chatter's page learns
//! nothing about you. what comes back is a title (and a host to say where it is), drawn as one dim row.
//! a link to one archived chat line of heatsync's own (`heatsync.org/search/logs/…?m=`) is asked of the
//! archive instead, as the site and the extension do, and the row is the line: who said what, and where.
//! like [`crate::paints`], drawing only ever reads the cache and never waits on the network.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;

/// answers held; the oldest go first.
const CAP: usize = 300;
/// links waiting for their turn.
const PENDING_CAP: usize = 32;
/// one link a second: a busy room is a trickle, not a stream.
const SPACING: Duration = Duration::from_secs(1);
/// a failed ask waits this long.
const RETRY: Duration = Duration::from_secs(60);
/// the resolver takes https links up to this long.
const MAX_URL: usize = 2048;
/// the title as drawn, in characters.
const TITLE_MAX: usize = 120;

/// what a link is called, and where it lives.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    title: String,
    host: String,
}

/// `Ok(Some)` the resolver knows the link, `Ok(None)` it does not (no card, not asked again), `Err` try later.
type Answer = (String, Result<Option<Card>, ()>);

pub(crate) struct Previews {
    /// the switch (`link_previews`). streamer mode overrides it: see [`Previews::active`].
    pub(crate) on: bool,
    held: HashMap<String, Option<Card>>,
    order: VecDeque<String>,
    pending: Vec<String>,
    queued: HashSet<String>,
    inflight: bool,
    next_at: Instant,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

/// the first https link of a line the resolver can be asked about.
pub(crate) fn first_link(text: &str) -> Option<String> {
    if !text.contains("https://") {
        return None;
    }
    heatsync_core::links::find(text)
        .into_iter()
        .map(|l| l.url)
        .find(|u| u.starts_with("https://") && u.len() <= MAX_URL)
}

/// the answer's card: its title (a stranger's words: cleaned, cut) and the host of the link itself. a
/// link the resolver flagged (media a viewer may not want) or one with no title draws nothing.
fn card_of(link: &str, v: &Value) -> Option<Card> {
    if v.get("flagged")
        .and_then(Value::as_array)
        .is_some_and(|f| !f.is_empty())
    {
        return None;
    }
    let title: String = heatsync_core::sanitize::clean(v.get("title")?.as_str()?)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TITLE_MAX)
        .collect();
    if title.is_empty() {
        return None;
    }
    let url = url::Url::parse(link).ok()?;
    let host = url.host_str()?.trim_start_matches("www.").to_string();
    Some(Card { title, host })
}

/// the archive's answer as a card: who said what is the title, where and when is the host.
fn log_card(v: &Value) -> Option<Card> {
    let (title, host) = heatsync_core::logline::row(v, TITLE_MAX)?;
    Some(Card { title, host })
}

/// what a link is: a chat line of the archive when it names one (`log` is asked for it), else whatever the
/// resolver says (`embed`). the two asks are the caller's, so this never waits on a network by itself.
fn lookup(
    link: &str,
    log: impl FnOnce(&str) -> Result<Option<Value>, ()>,
    embed: impl FnOnce(&str) -> Result<Option<Value>, ()>,
) -> Result<Option<Card>, ()> {
    match heatsync_core::logline::parse(link) {
        Some(r) => log(&r.path()).map(|v| v.and_then(|v| log_card(&v))),
        None => embed(link).map(|v| v.and_then(|v| card_of(link, &v))),
    }
}

impl Previews {
    pub(crate) fn new(on: bool) -> Previews {
        let (tx, rx) = channel();
        Previews {
            on,
            held: HashMap::new(),
            order: VecDeque::new(),
            pending: Vec::new(),
            queued: HashSet::new(),
            inflight: false,
            next_at: Instant::now(),
            tx,
            rx,
        }
    }

    /// previews are on and not held back by streamer mode.
    pub(crate) fn active(&self, streamer: bool) -> bool {
        self.on && !streamer
    }

    /// ask about the first link of a line unless it is held, queued, or the queue is full.
    pub(crate) fn want(&mut self, text: &str) {
        let Some(link) = first_link(text) else { return };
        if self.held.contains_key(&link)
            || self.queued.contains(&link)
            || self.pending.len() >= PENDING_CAP
        {
            return;
        }
        self.queued.insert(link.clone());
        self.pending.push(link);
    }

    /// the dim row for a line: `title — host`, once its link has been answered.
    pub(crate) fn row_for(&self, text: &str) -> Option<String> {
        let link = first_link(text)?;
        let card = self.held.get(&link)?.as_ref()?;
        Some(match card.host.is_empty() {
            true => format!("↳ {}", card.title),
            false => format!("↳ {} — {}", card.title, card.host),
        })
    }

    /// merge finished answers; start the next ask when due.
    pub(crate) fn pump(&mut self, streamer: bool) {
        while let Ok((link, got)) = self.rx.try_recv() {
            self.inflight = false;
            self.queued.remove(&link);
            match got {
                Ok(card) => self.store(link, card),
                Err(()) => {
                    // network trouble or a rate limit: wait, and ask again when a line shows it again
                    self.next_at = Instant::now() + RETRY;
                }
            }
        }
        if !self.active(streamer) {
            // off, or streamer mode: nothing waits to be sent later
            self.hold_back();
            return;
        }
        if self.inflight || self.pending.is_empty() || Instant::now() < self.next_at {
            return;
        }
        // the newest line's link first: it is at the bottom of the screen
        let Some(link) = self.pending.pop() else {
            return;
        };
        self.inflight = true;
        self.next_at = Instant::now() + SPACING;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let got = lookup(&link, crate::http::archive_line, crate::http::embed_resolve);
            let _ = tx.send((link, got));
        });
    }

    fn store(&mut self, link: String, card: Option<Card>) {
        if self.held.insert(link.clone(), card).is_none() {
            self.order.push_back(link);
        }
        while self.held.len() > CAP {
            match self.order.pop_front() {
                Some(old) => {
                    self.held.remove(&old);
                }
                None => break,
            }
        }
    }

    /// drop what is waiting (streamer mode came on): nothing queued before it is sent after it.
    pub(crate) fn hold_back(&mut self) {
        self.pending.clear();
        self.queued.clear();
    }

    #[cfg(test)]
    pub(crate) fn pending_for_test(&self) -> &[String] {
        &self.pending
    }

    #[cfg(test)]
    pub(crate) fn store_for_test(&mut self, link: &str, title: &str) {
        let v = serde_json::json!({ "title": title });
        self.store(link.to_string(), card_of(link, &v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_an_https_link_is_asked_about_and_only_its_first() {
        assert_eq!(
            first_link("see https://example.org/a and https://example.net/b").as_deref(),
            Some("https://example.org/a")
        );
        assert_eq!(first_link("plain http://example.org/a"), None);
        assert_eq!(first_link("no link here"), None);
        assert_eq!(first_link("example.org/a"), None, "no scheme: not asked");
        let long = format!("https://example.org/{}", "a".repeat(MAX_URL));
        assert_eq!(first_link(&long), None);
    }

    // a terminal plays nothing, so a clip or a channel link gets no player card: a clip's title row (the
    // resolver reads twitch's and kick's clips alike), and for a channel link the bare label, the same on
    // both platforms. every link goes to the resolver the same way: the platform picks nothing here.
    #[test]
    fn a_twitch_and_a_kick_link_are_treated_alike() {
        for (twitch, kick) in [
            (
                "https://clips.twitch.tv/BlueFastSlug-abc",
                "https://kick.com/xqc/clips/clip_01HZABCDEFGHJK",
            ),
            ("https://www.twitch.tv/xqc", "https://kick.com/xqc"),
        ] {
            for link in [twitch, kick] {
                assert_eq!(
                    first_link(&format!("look {link} lol")).as_deref(),
                    Some(link)
                );
            }
        }
        // a clip's answer is a title row, whoever's clip it is
        for (link, host) in [
            (
                "https://clips.twitch.tv/BlueFastSlug-abc",
                "clips.twitch.tv",
            ),
            ("https://kick.com/xqc/clips/clip_01HZABCDEFGHJK", "kick.com"),
        ] {
            let c = card_of(link, &json!({"title": "a clip", "author": "xqc"})).unwrap();
            assert_eq!((c.title.as_str(), c.host.as_str()), ("a clip", host));
        }
        // a channel link the resolver has no answer for (no title) draws nothing, on either
        for link in ["https://www.twitch.tv/xqc", "https://kick.com/xqc"] {
            assert_eq!(card_of(link, &json!({})), None);
        }
    }

    #[test]
    fn the_card_is_a_cleaned_title_and_the_links_own_host() {
        let c = card_of(
            "https://www.example.org/x?y=1",
            &json!({"title": "  a\u{1b}[31m  big\n title ", "author": "z"}),
        )
        .unwrap();
        assert_eq!(
            (c.title.as_str(), c.host.as_str()),
            ("a[31m big title", "example.org")
        );
        let long = card_of("https://example.org/", &json!({"title": "x".repeat(500)})).unwrap();
        assert_eq!(long.title.chars().count(), TITLE_MAX);
        // no title, an empty one, or a flagged answer: no card
        assert_eq!(card_of("https://example.org/", &json!({})), None);
        assert_eq!(
            card_of("https://example.org/", &json!({"title": " "})),
            None
        );
        assert_eq!(
            card_of(
                "https://example.org/",
                &json!({"title": "t", "flagged": ["nsfw"]})
            ),
            None
        );
    }

    #[test]
    fn a_line_asks_once_and_draws_its_row_when_answered_and_streamer_mode_holds_it_back() {
        let mut p = Previews::new(true);
        let text = "look https://example.org/a";
        p.want(text);
        p.want(text);
        assert_eq!(p.pending_for_test(), ["https://example.org/a"]);
        assert_eq!(p.row_for(text), None, "nothing until it is answered");
        p.store_for_test("https://example.org/a", "a page");
        assert_eq!(p.row_for(text).as_deref(), Some("↳ a page — example.org"));
        // answered: not asked again
        p.hold_back();
        p.want(text);
        assert!(p.pending_for_test().is_empty());
        // streamer mode: no ask goes out, and what waited is dropped
        assert!(p.active(false) && !p.active(true));
        assert!(!Previews::new(false).active(false));
        let mut p = Previews::new(true);
        p.want("https://example.net/z");
        p.hold_back();
        assert!(p.pending_for_test().is_empty());
    }

    #[test]
    fn a_failed_ask_waits_and_a_link_the_resolver_does_not_know_is_held_empty() {
        let mut p = Previews::new(true);
        p.inflight = true;
        p.tx.send(("https://example.org/a".into(), Err(())))
            .unwrap();
        p.pump(false);
        assert!(!p.inflight && p.next_at > Instant::now());
        p.tx.send(("https://example.org/b".into(), Ok(None)))
            .unwrap();
        p.pump(false);
        assert_eq!(p.row_for("https://example.org/b"), None);
        p.want("https://example.org/b");
        assert!(
            p.pending_for_test().is_empty(),
            "held empty: never asked again"
        );
        for i in 0..CAP + 5 {
            p.store(format!("https://e.org/{i}"), None);
        }
        assert_eq!(p.held.len(), CAP);
    }

    // a heatsync chat-log link is one archived line: the archive route answers it, the resolver is never asked,
    // and the row says who said what and where. any other link (a heatsync page included) goes to the resolver.
    #[test]
    fn a_log_link_asks_the_archive_and_draws_the_line_and_any_other_asks_the_resolver() {
        let log = "https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=a1";
        let line = json!({"message": {"channel": "xqc", "username": "bob", "display_name": "Bob",
            "message": "hello there", "timestamp": "2026-12-20T10:00:00.000Z"}});
        let asked = std::cell::RefCell::new(Vec::new());
        let got = lookup(
            log,
            |p| {
                asked.borrow_mut().push(p.to_string());
                Ok(Some(line.clone()))
            },
            |_| panic!("the resolver is not asked about a chat line"),
        );
        assert_eq!(
            asked.into_inner(),
            ["/api/archive/message/twitch/xqc?id=a1"]
        );
        let mut p = Previews::new(true);
        p.store(log.to_string(), got.unwrap());
        assert_eq!(
            p.row_for(&format!("look {log}")).as_deref(),
            Some("↳ Bob: hello there — #xqc · 2026-12-20")
        );
        // the archive does not hold it (cold, taken down, left out): no row, and not asked again
        let none = lookup(log, |_| Ok(None), |_| panic!("no resolver"));
        assert_eq!(none, Ok(None));
        // a busy archive: try again later
        assert_eq!(lookup(log, |_| Err(()), |_| panic!("no resolver")), Err(()));
        // a heatsync page that is not a line goes to the resolver, as every other link does
        let page = "https://heatsync.org/search/logs/twitch/xqc/2026-12-20";
        let got = lookup(
            page,
            |_| panic!("no archive"),
            |_| Ok(Some(json!({"title": "a day"}))),
        );
        assert_eq!(got.unwrap().map(|c| c.title), Some("a day".into()));
    }

    #[test]
    fn a_line_with_no_day_or_channel_still_draws_and_never_ends_on_a_dash() {
        let mut p = Previews::new(true);
        let link = "https://heatsync.org/logs/kick/xqc/2026-12-20?m=7";
        let line = json!({"message": {"username": "bob", "message": "hi"}});
        p.store(link.to_string(), log_card(&line));
        assert_eq!(p.row_for(link).as_deref(), Some("↳ bob: hi"));
    }

    // the link as people paste it (a full stop behind it, a word either side) is the same line the archive holds
    #[test]
    fn a_pasted_log_link_reads_as_the_line_it_names() {
        for said in [
            "look https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=a1 lol",
            "look https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=a1.",
        ] {
            let link = first_link(said).unwrap_or_default();
            let got = heatsync_core::logline::parse(&link).map(|r| r.path());
            assert_eq!(
                got.as_deref(),
                Some("/api/archive/message/twitch/xqc?id=a1"),
                "{said} -> {link}"
            );
        }
    }
}
