//! went-live / switched-game / went-offline rows with no heatsync account: a list of the followed channels that are
//! live (twitch's own Get Followed Streams, or heatsync's public live-status for a device's follows), read again and
//! again, and what changed between two reads told as
//! the SAME frames heatsync's server sends (`follow:stream:online|update|offline`), so routing, the first-game
//! wait, the settings switches and the drawing are the ones the server's frames already go through.
//! pure: the pages and the clock come in, changes and lines go out. nothing here asks anybody anything.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::followimport::{cursor_of, digits, twitch_login};
use crate::proto::{self, ChatLine, Event};
use crate::Platform;

/// the most characters of a game or a title kept (twitch's own caps are 140 and about 100).
const TEXT_MAX: usize = 200;
/// a read this much newer than the last good one is a new start, not a change: the box slept, or twitch was out of
/// reach for a good while, and what happened in between is not news.
pub const STALE_SECS: u64 = 600;
/// reads in a row a channel may be missing from before it is called offline: twitch's list drops a live
/// channel for a read now and then, and a went-offline + went-live pair for that would be a false alarm.
const MISSES: u8 = 2;

/// one live channel of the follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub platform: Platform,
    /// the platform's user id (empty: not known)
    pub id: String,
    /// lowercase login
    pub login: String,
    pub game: String,
    pub title: String,
    /// when the stream started, unix seconds (0: not known). two go-lives found by one read are told in this order.
    pub started: u64,
}

fn text(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(TEXT_MAX)
        .collect()
}

/// one page of Get Followed Streams: who is live, and the cursor of the next page. every row is hostile: one that
/// is not a live stream of a real id and login is dropped, and a cursor that is not twitch's own shape is no
/// cursor. None = no list in the body.
pub fn page(v: &Value) -> Option<(Vec<Live>, Option<String>)> {
    let rows = v.get("data")?.as_array()?;
    let live = rows
        .iter()
        .filter_map(|r| {
            let id = r.get("user_id")?.as_str()?;
            let login = r.get("user_login")?.as_str()?.to_ascii_lowercase();
            // a row with no type is not trusted as live; a rerun or a vodcast is not a go-live
            let live = r.get("type").and_then(Value::as_str) == Some("live");
            (live && digits(id) && twitch_login(&login)).then(|| Live {
                platform: Platform::Twitch,
                id: id.to_string(),
                login,
                game: text(r, "game_name"),
                title: text(r, "title"),
                started: r
                    .get("started_at")
                    .and_then(Value::as_str)
                    .and_then(crate::iso::parse)
                    .map_or(0, |t| u64::try_from(t).unwrap_or(0)),
            })
        })
        .collect();
    Some((live, cursor_of(v)))
}

/// what moved between two reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Online(Live),
    /// switched to `live.game` from `prev` (empty: the first game of a stream, which waits for its go-live)
    Game {
        live: Live,
        prev: String,
    },
    Offline(Live),
}

/// what one read leaves: channels already live that start the book (no row), and the changes (a row each).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Fed {
    pub seen: Vec<(Platform, String)>,
    pub changes: Vec<Change>,
}

/// the follows' live state as of the last good read.
#[derive(Default)]
pub struct Tracker {
    started: bool,
    at: u64,
    live: HashMap<Key, Live>,
    missed: HashMap<Key, u8>,
}

type Key = (Platform, String);

fn key(l: &Live) -> Key {
    (l.platform, l.login.clone())
}

/// a stable order for the rows of one read.
fn order(k: &Key) -> (&'static str, &str) {
    (k.0.id(), &k.1)
}

impl Tracker {
    /// a channel nobody asks about any more (its tab was closed) leaves the book without a sign-off.
    pub fn forget(&mut self, p: Platform, login: &str) {
        let k = (p, login.to_string());
        self.live.remove(&k);
        self.missed.remove(&k);
    }

    /// who the last good read holds live on `p`, lowercase and sorted.
    pub fn names(&self, p: Platform) -> Vec<String> {
        let mut v: Vec<String> = self
            .live
            .keys()
            .filter(|k| k.0 == p)
            .map(|k| k.1.clone())
            .collect();
        v.sort();
        v
    }

    /// a read from a source that may not know a channel's game yet (heatsync's live-status on a cold lookup lists the
    /// channel live and names its game a few seconds later): an absent game is unknown, never a change. a game the
    /// book holds stays when a read names none; a game named for a channel the book holds with none is learned into
    /// the book quietly (no switch) and handed back, so the row that said it went live can be filled in.
    /// nothing before the first good read.
    pub fn settle_unknown_games(&mut self, now: &mut [Live]) -> Vec<Live> {
        let mut learned = Vec::new();
        if !self.started {
            return learned;
        }
        for l in now.iter_mut() {
            let Some(old) = self.live.get_mut(&key(l)) else {
                continue;
            };
            if l.game.is_empty() {
                l.game = old.game.clone();
            } else if old.game.is_empty() {
                old.game = l.game.clone();
                learned.push(l.clone());
            }
        }
        learned
    }

    /// a good read taken at `at` (unix seconds). the first one only starts the book: whoever is live already
    /// says nothing. a read long after the last one starts it over, and says only who left in the meantime.
    pub fn feed(&mut self, now: Vec<Live>, at: u64) -> Fed {
        let mut now: HashMap<Key, Live> = now.into_iter().map(|l| (key(&l), l)).collect();
        let fresh = self.started && at.saturating_sub(self.at) <= STALE_SECS;
        let mut fed = Fed::default();
        if !fresh {
            let mut gone: Vec<Live> = self
                .live
                .values()
                .filter(|l| !now.contains_key(&key(l)))
                .cloned()
                .collect();
            gone.sort_by(|a, b| order(&key(a)).cmp(&order(&key(b))));
            fed.changes = gone.into_iter().map(Change::Offline).collect();
            fed.seen = now.keys().cloned().collect();
            fed.seen.sort_by(|a, b| order(a).cmp(&order(b)));
            (self.started, self.at, self.live) = (true, at, now);
            self.missed.clear();
            return fed;
        }
        let mut keys: Vec<&Key> = now.keys().collect();
        keys.sort_by(|a, b| order(a).cmp(&order(b)));
        for k in keys {
            let l = &now[k];
            match self.live.get(k) {
                None => fed.changes.push(Change::Online(l.clone())),
                Some(old) if old.game != l.game && !l.game.is_empty() => {
                    fed.changes.push(Change::Game {
                        live: l.clone(),
                        prev: old.game.clone(),
                    })
                }
                Some(_) => {}
            }
        }
        // go-lives of one read are told in the order the streams started (what the server's pushes say), the login's
        // order only between ones that started in the same second or have no start
        let places: Vec<usize> = (0..fed.changes.len())
            .filter(|&i| matches!(fed.changes[i], Change::Online(_)))
            .collect();
        let mut ons: Vec<Change> = places.iter().map(|&i| fed.changes[i].clone()).collect();
        ons.sort_by_key(|c| match c {
            Change::Online(l) => l.started,
            _ => 0,
        });
        for (i, c) in places.into_iter().zip(ons) {
            fed.changes[i] = c;
        }
        // missing: carried for a read, offline on the second
        let mut left: Vec<Key> = self
            .live
            .keys()
            .filter(|k| !now.contains_key(*k))
            .cloned()
            .collect();
        left.sort_by(|a, b| order(a).cmp(&order(b)));
        let still: HashSet<&Key> = left.iter().collect();
        self.missed.retain(|k, _| still.contains(k));
        for k in left {
            let n = self.missed.entry(k.clone()).or_insert(0);
            *n += 1;
            if *n >= MISSES {
                self.missed.remove(&k);
                if let Some(old) = self.live.remove(&k) {
                    fed.changes.push(Change::Offline(old));
                }
            } else if let Some(old) = self.live.get(&k) {
                now.insert(k, old.clone());
            }
        }
        self.live = now;
        self.at = at;
        fed
    }
}

/// most follows whose game is read (twitch lets nobody follow more than 2000).
pub const MAX_FOLLOWS: usize = 2000;

/// one page of Get Followed Channels: the ids of who is followed, and the cursor of the next page. hostile: an id
/// is plain digits. None = no list in the body.
pub fn follows_page(v: &Value) -> Option<(Vec<String>, Option<String>)> {
    let rows = v.get("data")?.as_array()?;
    let ids = rows
        .iter()
        .take(100)
        .filter_map(|r| r.get("broadcaster_id")?.as_str())
        .filter(|i| digits(i))
        .map(str::to_string)
        .collect();
    Some((ids, cursor_of(v)))
}

/// one answer of Get Channel Information: the category each channel is on, live or not. hostile like `page`.
pub fn channels(v: &Value) -> Option<Vec<Live>> {
    let rows = v.get("data")?.as_array()?;
    Some(
        rows.iter()
            .take(100)
            .filter_map(|r| {
                let id = r.get("broadcaster_id")?.as_str()?;
                let login = r.get("broadcaster_login")?.as_str()?.to_ascii_lowercase();
                (digits(id) && twitch_login(&login)).then(|| Live {
                    platform: Platform::Twitch,
                    id: id.to_string(),
                    login,
                    game: text(r, "game_name"),
                    title: text(r, "title"),
                    started: 0,
                })
            })
            .collect(),
    )
}

/// the category every followed channel is on, live or not. twitch's list of live follows never shows a game set
/// before going live, and heatsync's server tells it to a signed-in account the moment the streamer makes it.
#[derive(Default)]
pub struct Games {
    known: Option<HashMap<Key, Live>>,
}

impl Games {
    /// a different login, or none: the next read is a baseline again.
    pub fn reset(&mut self) {
        self.known = None;
    }

    /// the read of every followed channel. the first is the baseline and says nothing. after it, a channel on another
    /// category than the one held is a switch with the one before; a channel with no category named (or none held)
    /// is learned, never a switch. `whole` = every call was read: only then do unfollowed channels leave the book.
    pub fn feed(&mut self, now: Vec<Live>, whole: bool) -> Vec<Change> {
        let now: HashMap<Key, Live> = now
            .into_iter()
            .take(MAX_FOLLOWS)
            .map(|l| (key(&l), l))
            .collect();
        let Some(mut known) = self.known.take() else {
            self.known = Some(now);
            return Vec::new();
        };
        let mut keys: Vec<&Key> = now.keys().collect();
        keys.sort_by(|a, b| order(a).cmp(&order(b)));
        let mut out = Vec::new();
        for k in keys {
            let l = &now[k];
            match known.get_mut(k) {
                Some(was) if !was.game.is_empty() && !l.game.is_empty() && was.game != l.game => {
                    out.push(Change::Game {
                        live: l.clone(),
                        prev: was.game.clone(),
                    });
                    *was = l.clone();
                }
                Some(was) if !l.game.is_empty() => *was = l.clone(),
                Some(_) => {}
                None => {
                    known.insert(k.clone(), l.clone());
                }
            }
        }
        if whole {
            known.retain(|k, _| now.contains_key(k));
        }
        self.known = Some(known);
        out
    }
}

/// the changes of one round in the order they are told: the live list's, and the channels' own pages' ahead of a go-live
/// they led into. a category set before going live is read on the round that finds the stream, and it came first
/// (the extension's order: "switched to X", then "went live — X"), so a switch to the game a channel went live with
/// comes before that go-live; every other change keeps its place.
pub fn in_order(live: &[Change], pages: Vec<Change>) -> Vec<Change> {
    let led = |c: &Change| {
        match c {
        Change::Game { live: p, .. } => live.iter().any(|o| {
            matches!(o, Change::Online(l) if l.platform == p.platform && l.login == p.login && l.game == p.game)
        }),
        _ => false,
    }
    };
    let (before, after): (Vec<Change>, Vec<Change>) = pages.into_iter().partition(led);
    before
        .into_iter()
        .chain(live.iter().cloned())
        .chain(after)
        .collect()
}

fn frame(kind: &str, l: &Live, extra: Value) -> String {
    let mut v = json!({
        "type": format!("follow:stream:{kind}"),
        "platform": l.platform.id(),
        "channel": l.login,
        "userId": l.id,
        "game": l.game,
        "title": l.title,
    });
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    v.to_string()
}

/// the line the server's frame for this change makes (None: it says nothing, like a switch to no game).
pub fn line(c: &Change) -> Option<ChatLine> {
    let raw = match c {
        Change::Online(l) => frame("online", l, json!({})),
        Change::Game { live, prev } => frame("update", live, json!({ "prevGame": prev })),
        Change::Offline(l) => frame("offline", l, json!({})),
    };
    match proto::parse(&raw) {
        Event::Chat(l) => Some(l),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::StreamKind;

    fn live(login: &str, game: &str) -> Live {
        Live {
            platform: Platform::Twitch,
            id: "55".into(),
            login: login.into(),
            game: game.into(),
            title: "t".into(),
            started: 0,
        }
    }

    // greekgodx and itsaident, 12-29: found by one read, told in the order the streams started, not the alphabet
    #[test]
    fn two_go_lives_of_one_read_come_in_the_order_the_streams_started() {
        let mut t = Tracker::default();
        t.feed(vec![live("other_1", "Go")], 1000);
        let at = |login: &str, started: &str| {
            page(&json!({"data": [{"user_id": "55", "user_login": login, "game_name": "Go", "title": "t",
                "type": "live", "started_at": started}]}))
            .unwrap()
            .0
            .remove(0)
        };
        let now = vec![
            live("other_1", "Go"),
            at("greekgodx", "2026-12-29T19:03:10Z"),
            at("itsaident", "2026-12-29T19:01:40Z"),
            at("zed_9", "garbage"),
        ];
        let told: Vec<String> = t
            .feed(now, 1030)
            .changes
            .iter()
            .filter_map(|c| match c {
                Change::Online(l) => Some(l.login.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            told,
            ["zed_9", "itsaident", "greekgodx"],
            "no start sorts first, then by start"
        );
    }

    #[test]
    fn a_game_the_source_did_not_know_yet_is_filled_in_and_never_a_change() {
        let mut t = Tracker::default();
        let mut now = vec![live("amy", "")];
        assert!(
            t.settle_unknown_games(&mut now).is_empty(),
            "nothing before the first read"
        );
        t.feed(now, 1000);
        // listed live, game unknown: the book has her bare
        let mut now = vec![live("amy", "")];
        assert!(t.settle_unknown_games(&mut now).is_empty());
        assert!(t.feed(now, 1090).changes.is_empty());
        // the game arrives: learned quietly, handed back for the row, no change
        let mut now = vec![live("amy", "Doom")];
        let learned = t.settle_unknown_games(&mut now);
        assert_eq!(learned.len(), 1);
        assert_eq!(learned[0].game, "Doom");
        assert!(t.feed(now, 1180).changes.is_empty());
        // a read that names none keeps the game the book holds, so it cannot flip back and forth
        let mut now = vec![live("amy", "")];
        assert!(t.settle_unknown_games(&mut now).is_empty());
        assert_eq!(now[0].game, "Doom");
        assert!(t.feed(now, 1270).changes.is_empty());
        // a known game that changes is still a switch
        let mut now = vec![live("amy", "Heretic")];
        assert!(t.settle_unknown_games(&mut now).is_empty());
        let fed = t.feed(now, 1360);
        assert!(matches!(&fed.changes[..], [Change::Game { prev, .. }] if prev == "Doom"));
    }

    #[test]
    fn a_page_keeps_live_rows_of_real_people_and_a_cursor_of_twitchs_shape() {
        let v = json!({
            "data": [
                {"user_id": "11", "user_login": "Alpha", "game_name": "Doom", "title": "go", "type": "live"},
                {"user_id": "12", "user_login": "beta", "type": ""},
                {"user_id": "x3", "user_login": "gamma", "type": "live"},
                {"user_id": "14", "user_login": "bad name", "type": "live"},
                {"user_id": "15", "user_login": "delta", "type": "live"},
                "junk"
            ],
            "pagination": {"cursor": "eyJiIjpudWxsfQ"}
        });
        let (rows, cursor) = page(&v).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0],
            Live {
                platform: Platform::Twitch,
                id: "11".into(),
                login: "alpha".into(),
                game: "Doom".into(),
                title: "go".into(),
                started: 0,
            }
        );
        assert_eq!(
            (rows[1].login.as_str(), rows[1].game.as_str()),
            ("delta", "")
        );
        assert_eq!(cursor.as_deref(), Some("eyJiIjpudWxsfQ"));
        let bad = json!({"data": [], "pagination": {"cursor": "a b&c=d"}});
        assert_eq!(page(&bad), Some((vec![], None)));
        assert!(page(&json!({"error": "x"})).is_none());
        let long = "g".repeat(500);
        let big = json!({"data": [{"user_id": "1", "user_login": "a", "type": "live", "game_name": long}]});
        assert_eq!(page(&big).unwrap().0[0].game.chars().count(), TEXT_MAX);
    }

    fn on_page(rows: &[(&str, &str)]) -> Vec<Live> {
        rows.iter().map(|(l, g)| live(l, g)).collect()
    }

    // dansgaming's case: the category is set before the stream starts, so the list of live follows never carries it
    #[test]
    fn a_category_set_before_going_live_is_a_switch_read_from_the_channel_not_the_live_list() {
        let mut g = Games::default();
        let read = |d: &str| on_page(&[("dansgaming", d), ("other", "Go")]);
        assert!(
            g.feed(read("Just Chatting"), true).is_empty(),
            "the baseline"
        );
        assert!(g.feed(read("Just Chatting"), true).is_empty());
        let fed = g.feed(read("Elden Ring"), true);
        assert_eq!(
            fed,
            [Change::Game {
                live: live("dansgaming", "Elden Ring"),
                prev: "Just Chatting".into()
            }]
        );
        assert!(g.feed(read("Elden Ring"), true).is_empty(), "told once");
        assert_eq!(
            g.feed(read("Just Chatting"), true).len(),
            1,
            "a switch back is news"
        );
        // told as the line the server's frame makes
        let l = line(&fed[0]).unwrap();
        assert_eq!(l.note.unwrap().what, "switched to Elden Ring");
    }

    #[test]
    fn a_switch_into_a_go_live_of_the_same_round_is_told_ahead_of_it() {
        let game = |login: &str, g: &str, p: &str| Change::Game {
            live: live(login, g),
            prev: p.into(),
        };
        let went = vec![
            Change::Online(live("heller", "Stonewards")),
            game("heller", "WARDOGS", "Stonewards"),
        ];
        let pages = vec![
            game("heller", "Stonewards", "Dune"),
            game("heller", "WARDOGS", "Stonewards"),
            game("other_1", "Go", "Chess"),
        ];
        let told = in_order(&went, pages);
        assert_eq!(
            told,
            vec![
                game("heller", "Stonewards", "Dune"),
                Change::Online(live("heller", "Stonewards")),
                game("heller", "WARDOGS", "Stonewards"),
                game("heller", "WARDOGS", "Stonewards"),
                game("other_1", "Go", "Chess"),
            ],
            "the list's own switch and the page read after it, as before"
        );
    }

    #[test]
    fn a_channel_with_no_category_named_or_held_is_learned_never_a_switch() {
        let mut g = Games::default();
        g.feed(on_page(&[("a_1", ""), ("b_2", "Go")]), true);
        assert!(g
            .feed(on_page(&[("a_1", "Doom"), ("b_2", "")]), true)
            .is_empty());
        assert_eq!(
            g.feed(on_page(&[("a_1", "Doom"), ("b_2", "Chess")]), true)
                .len(),
            1
        );
        assert!(g.feed(on_page(&[("new_3", "Art")]), false).is_empty());
        // a partial read keeps who it did not reach; a whole one lets the unfollowed go
        assert!(g.feed(on_page(&[("a_1", "Doom")]), false).is_empty());
        assert_eq!(
            g.feed(on_page(&[("b_2", "Go")]), true).len(),
            1,
            "b_2 was still held"
        );
        g.feed(on_page(&[("a_1", "Doom")]), true);
        assert!(g.feed(on_page(&[("b_2", "Slots")]), true).is_empty());
        g.reset();
        assert!(g.feed(on_page(&[("a_1", "Chess")]), true).is_empty());
    }

    #[test]
    fn follows_and_channel_answers_are_checked_before_they_are_believed() {
        let v = json!({"data": [
            {"broadcaster_id": "5"}, {"broadcaster_id": "x1"}, {"broadcaster_id": 7}, "junk"
        ], "pagination": {"cursor": "abc123"}});
        let (ids, next) = follows_page(&v).unwrap();
        assert_eq!(
            (ids, next.as_deref()),
            (vec!["5".to_string()], Some("abc123"))
        );
        assert!(follows_page(&json!({"data": 3})).is_none());
        let v = json!({"data": [
            {"broadcaster_id": "5", "broadcaster_login": "Alpha", "game_name": "Chess\nboard", "title": "t"},
            {"broadcaster_id": "6", "broadcaster_login": "bad name", "game_name": "Go"},
            {"game_name": "no login"}
        ]});
        let rows = channels(&v).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].login.as_str(), rows[0].id.as_str()),
            ("alpha", "5")
        );
        assert!(channels(&Value::Null).is_none());
    }

    #[test]
    fn the_first_read_only_starts_the_book() {
        let mut t = Tracker::default();
        let fed = t.feed(vec![live("b", "Doom"), live("a", "")], 1000);
        assert_eq!(
            fed.seen,
            [
                (Platform::Twitch, "a".into()),
                (Platform::Twitch, "b".into())
            ]
        );
        assert!(fed.changes.is_empty());
    }

    #[test]
    fn a_new_channel_is_a_go_live_and_a_new_game_is_a_switch() {
        let mut t = Tracker::default();
        t.feed(vec![live("a", "Doom")], 1000);
        let fed = t.feed(vec![live("a", "Quake"), live("b", "Doom")], 1090);
        assert!(fed.seen.is_empty());
        assert_eq!(
            fed.changes,
            [
                Change::Game {
                    live: live("a", "Quake"),
                    prev: "Doom".into()
                },
                Change::Online(live("b", "Doom")),
            ]
        );
        // the same read again says nothing, and a cleared game says nothing
        assert!(t
            .feed(vec![live("a", "Quake"), live("b", "")], 1180)
            .changes
            .is_empty());
        // its first game is a switch with no previous one
        let fed = t.feed(vec![live("a", "Quake"), live("b", "Doom")], 1270);
        assert_eq!(
            fed.changes,
            [Change::Game {
                live: live("b", "Doom"),
                prev: String::new()
            }]
        );
    }

    #[test]
    fn the_same_name_on_two_platforms_is_two_channels() {
        let kick = |g: &str| Live {
            platform: Platform::Kick,
            ..live("a", g)
        };
        let mut t = Tracker::default();
        t.feed(vec![live("a", "Doom")], 1000);
        let fed = t.feed(vec![live("a", "Doom"), kick("")], 1090);
        assert_eq!(fed.changes, [Change::Online(kick(""))]);
        let l = line(&fed.changes[0]).unwrap();
        assert_eq!(l.platform, Platform::Kick);
        assert_eq!(l.note.unwrap().what, "went live");
    }

    #[test]
    fn a_channel_missing_twice_in_a_row_is_offline_once_and_one_miss_is_forgiven() {
        let mut t = Tracker::default();
        t.feed(vec![live("a", "Doom"), live("b", "Doom")], 1000);
        assert!(t.feed(vec![live("a", "Doom")], 1090).changes.is_empty());
        // b is back: no go-live
        assert!(t
            .feed(vec![live("a", "Doom"), live("b", "Doom")], 1180)
            .changes
            .is_empty());
        t.feed(vec![live("a", "Doom")], 1270);
        let fed = t.feed(vec![live("a", "Doom")], 1360);
        assert_eq!(fed.changes, [Change::Offline(live("b", "Doom"))]);
        assert!(t.feed(vec![live("a", "Doom")], 1450).changes.is_empty());
        // and coming back later is a go-live again
        let fed = t.feed(vec![live("a", "Doom"), live("b", "Doom")], 1540);
        assert_eq!(fed.changes, [Change::Online(live("b", "Doom"))]);
    }

    #[test]
    fn a_read_long_after_the_last_starts_over_and_only_says_who_left() {
        let mut t = Tracker::default();
        t.feed(vec![live("a", "Doom"), live("b", "Doom")], 1000);
        let fed = t.feed(
            vec![live("b", "Quake"), live("c", "Doom")],
            1000 + STALE_SECS + 1,
        );
        assert_eq!(fed.changes, [Change::Offline(live("a", "Doom"))]);
        assert_eq!(fed.seen.len(), 2);
        // the new book holds: b's game is what it is now
        assert!(t
            .feed(
                vec![live("b", "Quake"), live("c", "Doom")],
                1000 + STALE_SECS + 91
            )
            .changes
            .is_empty());
    }

    #[test]
    fn a_change_is_the_line_the_servers_frame_makes() {
        let on = line(&Change::Online(live("a_7", "Doom"))).unwrap();
        assert_eq!(on.note.as_ref().unwrap().what, "went live — Doom");
        let s = on.stream.as_ref().unwrap();
        assert!(s.follow && s.kind == StreamKind::Online);
        assert_eq!(
            (on.channel.as_str(), on.uid.as_deref()),
            ("a_7", Some("55"))
        );
        let sw = line(&Change::Game {
            live: live("a_7", "Quake"),
            prev: "Doom".into(),
        })
        .unwrap();
        assert_eq!(sw.note.as_ref().unwrap().what, "switched to Quake");
        let s = sw.stream.as_ref().unwrap();
        assert_eq!((s.game.as_str(), s.prev_game.as_str()), ("Quake", "Doom"));
        let off = line(&Change::Offline(live("a_7", ""))).unwrap();
        assert_eq!(off.stream.as_ref().unwrap().kind, StreamKind::Offline);
        // a game with control bytes arrives clean
        let dirty = line(&Change::Online(live("a_7", "Do\u{1b}[31mom"))).unwrap();
        assert!(!dirty.note.unwrap().what.contains('\u{1b}'));
    }
}
