//! name paints + heatsync profile colors, resolved off-thread and cached.
//! `want` is called once per incoming line (cheap, deduped); `pump` runs on
//! every wake, merges finished batches and starts the next one. drawing only ever
//! reads the cache — it never waits on the network.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use std::sync::Arc;

use heatsync_core::emote::Emote;
use heatsync_core::paint::Paint;
use heatsync_core::senderset::{self, Held};
use heatsync_core::Channel;
use serde_json::Value;

use crate::http;

/// resolved entries kept; the oldest go first.
const CACHE_CAP: usize = 4096;
/// live name colors kept by username.
const NAMES_CAP: usize = 1024;
/// senders vouched for by a line they sent through heatsync, kept.
const PRESENT_CAP: usize = 2048;
/// ids waiting for a batch — a raid's worth of new chatters is bounded.
const PENDING_CAP: usize = 512;
/// senders whose emote set is held (non-empty ones only), the oldest out first.
const SETS_CAP: usize = 512;
/// the server's per-request id limit.
const BATCH: usize = 50;
/// a failed batch waits this long before its ids go again.
const RETRY: Duration = Duration::from_secs(30);
/// minimum spacing of batches, so a busy channel is a trickle, not a stream.
const SPACING: Duration = Duration::from_millis(500);

/// what we know about one chatter. the `Default` (all empty, not known) is a cached "nothing set".
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct UserLook {
    pub(crate) paint: Option<Paint>,
    /// the paint is 7tv's (a heatsync paint beats it): `seventv_paints=off` draws the name plain.
    pub(crate) stv: bool,
    /// the heatsync-picked `#rrggbb` name color.
    pub(crate) color: Option<String>,
    /// the heatsync badge they picked to show (draws nothing for an unknown id).
    pub(crate) badge: Option<&'static heatsync_core::hsbadge::HsBadge>,
    /// the badge picture 7tv gives them (an address on 7tv's own badge path): drawn beside the room's badges
    /// unless 7tv's are off.
    pub(crate) stv_badge: Option<String>,
    /// we hold a non-empty heatsync emote set for them: a heatsync user, as far as this
    /// app can tell. it draws the flame, unless a badge stands in for it.
    pub(crate) known: bool,
}

/// one finished batch: each id's look, and the emote set the same answer carried for it.
type Got = (HashMap<String, UserLook>, HashMap<String, Vec<Held>>);
type Batch = (Vec<String>, Option<Got>);

pub(crate) struct Paints {
    known: HashMap<String, UserLook>,
    /// insertion order of `known`, for eviction.
    order: VecDeque<String>,
    /// lowercase username → live `profile:color`, for lines with no sender id
    /// (kick/youtube frames may omit it). newest wins.
    names: HashMap<String, String>,
    names_order: VecDeque<String>,
    /// sender ids seen sending through heatsync (a line whose emote ticket the server knew): heatsync
    /// users, whatever their cached look says. memory only, oldest out first.
    present: HashSet<String>,
    present_order: VecDeque<String>,
    /// a sender's heatsync emote set by sender id, from the answer that gave their look: the server's frame
    /// carries a set only when its own cache held it, so a first line is drawn from here when the frame had none.
    sets: HashMap<String, Arc<[Held]>>,
    sets_order: VecDeque<String>,
    pending: Vec<String>,
    queued: HashSet<String>,
    inflight: bool,
    next_at: Instant,
    tx: Sender<Batch>,
    rx: Receiver<Batch>,
}

impl Paints {
    pub(crate) fn new() -> Paints {
        let (tx, rx) = channel();
        Paints {
            known: HashMap::new(),
            order: VecDeque::new(),
            names: HashMap::new(),
            names_order: VecDeque::new(),
            present: HashSet::new(),
            present_order: VecDeque::new(),
            sets: HashMap::new(),
            sets_order: VecDeque::new(),
            pending: Vec::new(),
            queued: HashSet::new(),
            inflight: false,
            next_at: Instant::now(),
            tx,
            rx,
        }
    }

    #[cfg(test)]
    pub(crate) fn get(&self, id: &str) -> Option<&UserLook> {
        self.known.get(id)
    }

    /// a finished batch, as the fetch thread would hand it in.
    #[cfg(test)]
    pub(crate) fn land_for_test(&self, ids: &[&str], sets: HashMap<String, Vec<Held>>) {
        let ids = ids.iter().map(|s| s.to_string()).collect();
        let _ = self.tx.send((ids, Some((HashMap::new(), sets))));
    }

    #[cfg(test)]
    pub(crate) fn insert_for_test(&mut self, id: &str, look: UserLook) {
        self.store(id.to_string(), look);
    }

    /// ask for an id unless it's cached, queued, or the queue is full.
    pub(crate) fn want(&mut self, id: &str) {
        if self.known.contains_key(id)
            || self.queued.contains(id)
            || self.pending.len() >= PENDING_CAP
        {
            return;
        }
        self.queued.insert(id.to_string());
        self.pending.push(id.to_string());
    }

    /// a sender id seen sending through heatsync: it wears the flame from now on.
    pub(crate) fn vouch(&mut self, id: &str) {
        if id.is_empty() || self.present.contains(id) {
            return;
        }
        if self.present.len() >= PRESENT_CAP {
            if let Some(old) = self.present_order.pop_front() {
                self.present.remove(&old);
            }
        }
        self.present.insert(id.to_string());
        self.present_order.push_back(id.to_string());
        // a cached look is marked once here, so drawing it never copies it
        if let Some(l) = self.known.get_mut(id) {
            l.known = true;
        }
    }

    /// what to draw a line's name with: the cached look for its sender id,
    /// else (only when chat sent no color) a live color matched by username.
    /// a vouched sender is known either way.
    pub(crate) fn look_for(
        &self,
        uid: Option<&str>,
        user: &str,
        has_color: bool,
    ) -> Option<Cow<'_, UserLook>> {
        let vouched = !self.present.is_empty() && uid.is_some_and(|u| self.present.contains(u));
        if let Some(l) = uid.and_then(|u| self.known.get(u)) {
            return Some(Cow::Borrowed(l));
        }
        let color = if has_color || self.names.is_empty() {
            None
        } else {
            self.names.get(&user.to_lowercase())
        };
        if color.is_none() && !vouched {
            return None;
        }
        Some(Cow::Owned(UserLook {
            color: color.cloned(),
            known: vouched,
            ..Default::default()
        }))
    }

    /// a live `profile:color`: the color for that id (a cached paint stays)
    /// and for each username it names.
    pub(crate) fn set_color(&mut self, id: Option<&str>, names: &[String], color: &str) {
        if let Some(id) = id {
            if let Some(l) = self.known.get_mut(id) {
                l.color = Some(color.to_string());
            } else {
                self.store(
                    id.to_string(),
                    UserLook {
                        color: Some(color.to_string()),
                        ..Default::default()
                    },
                );
            }
        }
        for n in names {
            if self.names.insert(n.clone(), color.to_string()).is_none() {
                self.names_order.push_back(n.clone());
            }
        }
        while self.names.len() > NAMES_CAP {
            match self.names_order.pop_front() {
                Some(old) => {
                    self.names.remove(&old);
                }
                None => break,
            }
        }
    }

    /// `cosmetic:changed`: refetch only ids we already resolved — the push
    /// goes to everyone, so unseen ids aren't worth a request.
    pub(crate) fn invalidate(&mut self, ids: &[String]) {
        for id in ids {
            if self.known.remove(id).is_some() {
                self.want(id);
            }
        }
    }

    /// the emotes of this sender's set that a line of theirs can draw (none when no set is held yet): only its
    /// own words, the site's time and personal-emotes rules (core `senderset`).
    pub(crate) fn sender_refs(
        &self,
        uid: Option<&str>,
        text: &str,
        said_ms: u64,
        personal: bool,
    ) -> Vec<Emote> {
        uid.and_then(|u| self.sets.get(u))
            .map_or_else(Vec::new, |h| senderset::used(h, text, said_ms, personal))
    }

    /// lines already on screen from senders whose set just arrived: what the line says gets its pictures, the
    /// rest of the row stays as it was. true when any row changed.
    pub(crate) fn rescan(
        &self,
        channels: &mut [Channel],
        fresh: &HashSet<String>,
        personal: bool,
    ) -> bool {
        let mut any = false;
        for m in channels.iter_mut().flat_map(|c| c.messages.iter_mut()) {
            let Some(uid) = m.uid.as_deref().filter(|u| fresh.contains(*u)) else {
                continue;
            };
            let extra: Vec<Emote> = self
                .sender_refs(Some(uid), &m.text, m.extra.said_ms, personal)
                .into_iter()
                .filter(|e| m.refs().get(&e.name).is_none())
                .collect();
            if extra.is_empty() {
                continue;
            }
            m.emotes = Some(Arc::new(m.refs().with_refs(extra)));
            any = true;
        }
        any
    }

    fn hold_set(&mut self, id: String, set: Vec<Held>) {
        if set.is_empty() {
            return;
        }
        if self.sets.insert(id.clone(), set.into()).is_none() {
            self.sets_order.push_back(id);
        }
        while self.sets.len() > SETS_CAP {
            match self.sets_order.pop_front() {
                Some(old) => {
                    self.sets.remove(&old);
                }
                None => break,
            }
        }
    }

    /// merge finished batches; start the next one when due. the senders whose emote set just arrived.
    pub(crate) fn pump(&mut self) -> HashSet<String> {
        let mut fresh = HashSet::new();
        while let Ok((ids, got)) = self.rx.try_recv() {
            self.inflight = false;
            match got {
                Some((mut got, mut sets)) => {
                    for id in ids {
                        if let Some(set) = sets.remove(&id).filter(|s| !s.is_empty()) {
                            fresh.insert(id.clone());
                            self.hold_set(id.clone(), set);
                        }
                        let mut look = got.remove(&id).unwrap_or_default();
                        // a live color that landed mid-fetch is newer
                        if let Some(old) = self.known.get(&id) {
                            look.color = old.color.clone().or(look.color);
                        }
                        self.queued.remove(&id);
                        self.store(id, look);
                    }
                }
                None => {
                    // network trouble: back off, ids stay queued
                    self.next_at = Instant::now() + RETRY;
                    self.pending.extend(ids);
                }
            }
        }
        if self.inflight || self.pending.is_empty() || Instant::now() < self.next_at {
            return fresh;
        }
        // newest chatters first: they're at the bottom of the screen
        let from = self.pending.len().saturating_sub(BATCH);
        let ids: Vec<String> = self.pending.drain(from..).collect();
        self.inflight = true;
        self.next_at = Instant::now() + SPACING;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let got = fetch(&ids);
            let _ = tx.send((ids, got));
        });
        fresh
    }

    fn store(&mut self, id: String, mut look: UserLook) {
        look.known |= self.present.contains(&id);
        if self.known.insert(id.clone(), look).is_none() {
            self.order.push_back(id);
        }
        while self.known.len() > CACHE_CAP {
            match self.order.pop_front() {
                Some(old) => {
                    self.known.remove(&old);
                }
                None => break,
            }
        }
    }
}

/// both lookups for one batch; either failing fails the batch (it retries).
fn fetch(ids: &[String]) -> Option<Got> {
    let hs = http::paints(ids)?;
    // 7tv only knows twitch ids and `kick_<id>`
    let stv_ids: Vec<String> = ids.iter().filter(|i| stv_known(i)).cloned().collect();
    let stv = if stv_ids.is_empty() {
        Value::Null
    } else {
        http::cosmetics(&stv_ids)?
    };
    // the flame sits on a twitch, kick or youtube name alike: every id the batch route knows is asked about
    let keys: Vec<String> = ids.iter().filter_map(|i| sender_key(i)).collect();
    let sets = if keys.is_empty() {
        Value::Null
    } else {
        http::sender_sets(&keys)?
    };
    let mut got = resolve(ids, &hs, &stv);
    for (id, look) in got.iter_mut() {
        look.known = is_known(&sets, id);
    }
    Some((
        got,
        sets_of(&sets, ids, crate::clock::now_ms().max(0) as u64),
    ))
}

/// the same answer's emote sets by sender id: what a line of theirs can draw (core `senderset`). no new
/// request: this is the call the flame already makes.
fn sets_of(answer: &Value, ids: &[String], now_ms: u64) -> HashMap<String, Vec<Held>> {
    let Some(sets) = answer.get("sets") else {
        return HashMap::new();
    };
    ids.iter()
        .filter_map(|id| {
            let rows = sets.get(sender_key(id)?)?;
            let held = senderset::parse(rows, now_ms);
            (!held.is_empty()).then(|| (id.clone(), held))
        })
        .collect()
}

/// the key `/api/users/emotes/batch` knows a paint-space id by: a twitch id bare digits, `kick_<n>` as
/// `kick:<n>`, `yt_UC…` as `ytc:UC…` (a youtube channel id, 24 characters). anything else (an id the
/// route cannot resolve) is not asked.
pub(crate) fn sender_key(id: &str) -> Option<String> {
    let digits = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    if digits(id) {
        return Some(format!("twitch:{id}"));
    }
    if let Some(n) = id.strip_prefix("kick_").filter(|n| digits(n)) {
        return Some(format!("kick:{n}"));
    }
    let c = id.strip_prefix("yt_")?;
    let shape = c.len() == 24
        && c.starts_with("UC")
        && c.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    shape.then(|| format!("ytc:{c}"))
}

/// `/api/users/emotes/batch` body → is this sender a heatsync user: it holds an emote set, or the
/// route knows it sends through heatsync with no account (`present`). the answer is keyed by what
/// was sent; an id that doesn't resolve comes back `[]`.
fn is_known(sets: &Value, id: &str) -> bool {
    let Some(key) = sender_key(id) else {
        return false;
    };
    let held = sets
        .get("sets")
        .and_then(|s| s.get(&key))
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty());
    held || sets
        .get("present")
        .and_then(|p| p.get(&key))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn stv_known(id: &str) -> bool {
    let n = id.strip_prefix("kick_").unwrap_or(id);
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
}

/// the picture of a 7tv badge (`{host: {url, files: [{name}]}}`): the 2x webp when there is one, else the
/// first webp, on 7tv's own badge path. anything else is none.
fn stv_badge_url(b: &Value) -> Option<String> {
    let host = b.get("host")?;
    let base = host.get("url")?.as_str()?;
    let base = match base.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => base.to_string(),
    };
    let names: Vec<&str> = host
        .get("files")?
        .as_array()?
        .iter()
        .filter_map(|f| f.get("name")?.as_str())
        .filter(|n| n.ends_with(".webp"))
        .collect();
    let name = names.iter().find(|n| **n == "2x.webp").or(names.first())?;
    let url = format!("{}/{name}", base.trim_end_matches('/'));
    crate::badgepics::stv_art(&url).then_some(url)
}

/// `/api/paints` + `/api/cosmetics/batch` bodies → one look per id. a
/// heatsync paint beats a 7tv one.
fn resolve(ids: &[String], hs: &Value, stv: &Value) -> HashMap<String, UserLook> {
    ids.iter()
        .map(|id| {
            let own = hs
                .get("paints")
                .and_then(|p| p.get(id))
                .and_then(Paint::from_heatsync);
            let theirs = || {
                stv.get("cosmetics")
                    .and_then(|c| c.get(id))
                    .and_then(|c| c.get("paint"))
                    .and_then(Paint::from_7tv)
            };
            let stv_paint = own.is_none();
            let paint = own.or_else(theirs);
            let color = hs
                .get("colors")
                .and_then(|c| c.get(id))
                .and_then(Value::as_str)
                .filter(|c| {
                    c.len() == 7
                        && c.starts_with('#')
                        && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
                })
                .map(str::to_string);
            let badge = hs
                .get("badges")
                .and_then(|b| b.get(id))
                .and_then(Value::as_str)
                .and_then(heatsync_core::hsbadge::by_id);
            let stv_badge = stv
                .get("cosmetics")
                .and_then(|c| c.get(id))
                .and_then(|c| c.get("badge"))
                .and_then(stv_badge_url);
            (
                id.clone(),
                UserLook {
                    stv: paint.is_some() && stv_paint,
                    paint,
                    color,
                    badge,
                    stv_badge,
                    known: false,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_7tv_badge_is_its_2x_webp_on_7tvs_own_badge_path_and_nothing_else() {
        let badge = |url: &str, files: Value| json!({"host": {"url": url, "files": files}});
        let files = json!([{"name": "1x.webp"}, {"name": "2x.webp"}, {"name": "3x.avif"}]);
        assert_eq!(
            stv_badge_url(&badge("//cdn.7tv.app/badge/01ABC", files.clone())).as_deref(),
            Some("https://cdn.7tv.app/badge/01ABC/2x.webp")
        );
        // no 2x: the first webp; no webp: none
        assert_eq!(
            stv_badge_url(&badge(
                "https://cdn.7tv.app/badge/01ABC/",
                json!([{"name": "1x.webp"}])
            ))
            .as_deref(),
            Some("https://cdn.7tv.app/badge/01ABC/1x.webp")
        );
        assert_eq!(
            stv_badge_url(&badge(
                "//cdn.7tv.app/badge/x",
                json!([{"name": "1x.avif"}])
            )),
            None
        );
        // off 7tv's path, off https, or a name that climbs out of it: none
        for bad in [
            badge("//evil.example/badge/01ABC", files.clone()),
            badge("http://cdn.7tv.app/badge/01ABC", files.clone()),
            badge("//cdn.7tv.app/emote/01ABC", files.clone()),
            badge("//cdn.7tv.app/badge/a b", files.clone()),
            badge("//cdn.7tv.app/badge/x", json!([{"name": "../../x.webp"}])),
            json!({}),
            json!({"host": 3}),
        ] {
            assert_eq!(stv_badge_url(&bad), None, "{bad}");
        }
    }

    #[test]
    fn the_cosmetics_answers_badge_rides_on_the_look() {
        let stv = json!({"cosmetics": {
            "1": {"paint": null, "badge": {"host": {"url": "//cdn.7tv.app/badge/B1", "files": [{"name": "2x.webp"}]}}},
            "2": {"paint": null, "badge": null}}});
        let got = resolve(&ids(&["1", "2", "3"]), &json!({}), &stv);
        assert_eq!(
            got["1"].stv_badge.as_deref(),
            Some("https://cdn.7tv.app/badge/B1/2x.webp")
        );
        assert_eq!((&got["2"].stv_badge, &got["3"].stv_badge), (&None, &None));
        // 7tv's paints off takes the badge with them; the picked colour and the rest stay
        let look = std::borrow::Cow::<UserLook>::Owned(got["1"].clone());
        let off = crate::paintoff::unpainted(Some(look.clone()), false, true).unwrap();
        assert_eq!(off.stv_badge, None);
        let on = crate::paintoff::unpainted(Some(look), false, false).unwrap();
        assert!(on.stv_badge.is_some());
    }

    #[test]
    fn heatsync_paint_beats_7tv_and_colors_ride_along() {
        let hs = json!({"paints": {"1": {"base": {"type": "solid", "stops": [{"color": "#010203", "pos": 0}]}}},
            "colors": {"1": "#aabbcc", "2": "nope"}});
        let stv = json!({"cosmetics": {
            "1": {"paint": {"function": "SOLID", "color": 0xff0000ffu32 as i32}},
            "2": {"paint": {"function": "SOLID", "color": 0x00ff00ffu32 as i32}}}});
        let got = resolve(&ids(&["1", "2", "3"]), &hs, &stv);
        assert_eq!(got["1"].paint.as_ref().unwrap().sample(0.0), [1, 2, 3]);
        assert_eq!(got["1"].color.as_deref(), Some("#aabbcc"));
        assert_eq!(got["2"].paint.as_ref().unwrap().sample(0.0), [0, 255, 0]);
        assert_eq!(got["2"].color, None, "malformed color dropped");
        assert_eq!(got["3"], UserLook::default());
        // which paint is 7tv's is kept, for the switch that turns 7tv's paints off
        assert!(!got["1"].stv, "a heatsync paint is not 7tv's");
        assert!(got["2"].stv);
        assert!(!got["3"].stv);
    }

    #[test]
    fn the_flame_batch_answer_also_yields_each_senders_set_by_sender_id() {
        let answer = json!({"sets": {
            "twitch:1": [{"custom_name": "catJAM", "url": "https://cdn.heatsync.org/c.webp", "source": "upload"}],
            "kick:2": [{"custom_name": "Hidden", "cw": "gore"}],
            "ytc:UClFe5TPbW1MVrOPpbNHTDoQ": [],
            "twitch:9": [{"custom_name": "Unasked", "url": "https://cdn.heatsync.org/u.webp"}]}});
        let got = sets_of(
            &answer,
            &ids(&[
                "1",
                "kick_2",
                "yt_UClFe5TPbW1MVrOPpbNHTDoQ",
                "kick_3",
                "junk",
            ]),
            0,
        );
        assert_eq!(
            got.len(),
            1,
            "a stub, an empty set, an unanswered id and an id with no key are none: {got:?}"
        );
        assert_eq!(got["1"][0].emote.name, "catJAM");
        assert!(sets_of(&json!({}), &ids(&["1"]), 0).is_empty());
    }

    fn one(name: &str) -> Vec<Held> {
        senderset::parse(
            &json!([{"custom_name": name, "url": format!("https://cdn.heatsync.org/{name}.webp")}]),
            0,
        )
    }

    #[test]
    fn held_sets_are_bounded_and_the_oldest_goes_first() {
        let mut p = Paints::new();
        for i in 0..SETS_CAP + 3 {
            p.hold_set(format!("kick_{i}"), one("catJAM"));
        }
        p.hold_set("kick_empty".into(), Vec::new());
        assert_eq!(p.sets.len(), SETS_CAP);
        assert!(!p.sets.contains_key("kick_0") && p.sets.contains_key("kick_3"));
        assert!(
            !p.sets.contains_key("kick_empty"),
            "an empty set is not held"
        );
        assert_eq!(p.sender_refs(Some("kick_3"), "hi catJAM", 0, true).len(), 1);
        assert!(p
            .sender_refs(Some("kick_0"), "hi catJAM", 0, true)
            .is_empty());
        assert!(p.sender_refs(None, "hi catJAM", 0, true).is_empty());
    }

    #[test]
    fn pump_tells_which_senders_got_a_set() {
        let mut p = Paints::new();
        p.land_for_test(
            &["kick_1", "kick_2"],
            HashMap::from([("kick_1".to_string(), one("catJAM"))]),
        );
        let fresh = p.pump();
        assert_eq!(fresh, HashSet::from(["kick_1".to_string()]));
        assert!(p.sets.contains_key("kick_1") && !p.sets.contains_key("kick_2"));
        assert!(p.pump().is_empty());
    }

    #[test]
    fn a_held_emote_set_is_what_makes_a_chatter_known() {
        let sets = json!({"sets": {"twitch:1": [{"name": "catJAM"}], "twitch:2": []}});
        assert!(is_known(&sets, "1"));
        assert!(!is_known(&sets, "2"), "an empty set is a stranger");
        assert!(!is_known(&sets, "3"), "never answered is a stranger");
        assert!(!is_known(&Value::Null, "1"));
    }

    const UC: &str = "UCabcdefghijklmnopqrstuv";

    #[test]
    fn a_kick_or_youtube_chatter_is_asked_by_their_own_key_and_known_the_same_way() {
        assert_eq!(sender_key("123").as_deref(), Some("twitch:123"));
        assert_eq!(sender_key("kick_456").as_deref(), Some("kick:456"));
        assert_eq!(
            sender_key(&format!("yt_{UC}")).as_deref(),
            Some(format!("ytc:{UC}").as_str())
        );
        for no in [
            "",
            "kick_",
            "kick_x1",
            "yt_",
            "yt_UC1",
            "yt_abcdefghijklmnopqrstuvwx",
            "bob",
            "kick_1,2",
        ] {
            assert_eq!(sender_key(no), None, "{no}");
        }
        let sets = json!({
            "sets": {"kick:456": [{"name": "catJAM"}], format!("ytc:{UC}"): [], "kick:7": []},
            "present": {format!("ytc:{UC}"): true, "kick:8": false}});
        assert!(is_known(&sets, "kick_456"), "a held set");
        assert!(is_known(&sets, &format!("yt_{UC}")), "present, no set");
        assert!(!is_known(&sets, "kick_7"), "an empty set is a stranger");
        assert!(!is_known(&sets, "kick_8"), "present false");
        // a kick id is not the twitch id of the same number
        assert!(!is_known(&sets, "456"));
    }

    #[test]
    fn a_picked_badge_rides_the_batch_and_unknown_ids_draw_nothing() {
        let hs = json!({"paints": {}, "badges": {"1": "ember", "2": "from_the_future", "3": 7}});
        let got = resolve(&ids(&["1", "2", "3", "4"]), &hs, &Value::Null);
        assert_eq!(got["1"].badge.map(|b| b.id), Some("ember"));
        for k in ["2", "3", "4"] {
            assert!(got[k].badge.is_none(), "{k}");
        }
        // a server that predates badges sends no map at all
        let old = resolve(&ids(&["1"]), &json!({"paints": {}}), &Value::Null);
        assert!(old["1"].badge.is_none());
    }

    #[test]
    fn a_vouched_sender_is_known_with_or_without_a_cached_look() {
        let mut p = Paints::new();
        assert!(p.look_for(Some("9"), "a", true).is_none());
        p.vouch("9");
        assert!(p.look_for(Some("9"), "a", true).unwrap().known);
        assert!(
            p.look_for(Some("8"), "b", true).is_none(),
            "only that sender"
        );
        p.insert_for_test(
            "9",
            UserLook {
                color: Some("#ff0000".into()),
                ..Default::default()
            },
        );
        let l = p.look_for(Some("9"), "a", true).unwrap();
        assert!(l.known && l.color.as_deref() == Some("#ff0000"));
        for i in 0..PRESENT_CAP + 10 {
            p.vouch(&format!("x{i}"));
        }
        assert!(p.present.len() <= PRESENT_CAP && p.present_order.len() <= PRESENT_CAP);
        // the list keeps its size; a look marked while it was on it keeps the mark
        assert!(
            p.look_for(Some("x0"), "c", true).is_none(),
            "the oldest went first"
        );
        assert!(p.look_for(Some("9"), "a", true).unwrap().known);
        assert!(
            matches!(p.look_for(Some("9"), "a", true), Some(Cow::Borrowed(_))),
            "never copied"
        );
    }

    #[test]
    fn want_dedupes_and_skips_known() {
        let mut p = Paints::new();
        p.want("1");
        p.want("1");
        assert_eq!(p.pending.len(), 1);
        p.store("2".into(), UserLook::default());
        p.want("2");
        assert_eq!(p.pending.len(), 1);
    }

    #[test]
    fn cache_is_capped_oldest_first() {
        let mut p = Paints::new();
        for i in 0..CACHE_CAP + 10 {
            p.store(i.to_string(), UserLook::default());
        }
        assert_eq!(p.known.len(), CACHE_CAP);
        assert!(p.get("0").is_none() && p.get(&(CACHE_CAP + 9).to_string()).is_some());
    }

    #[test]
    fn invalidate_requeues_only_resolved_ids() {
        let mut p = Paints::new();
        p.store("1".into(), UserLook::default());
        p.invalidate(&ids(&["1", "9"]));
        assert_eq!(p.pending, ids(&["1"]));
        assert!(p.get("1").is_none());
    }

    #[test]
    fn live_color_keeps_the_cached_paint() {
        let mut p = Paints::new();
        let paint = Paint::from_7tv(&json!({"function": "SOLID", "color": 0xff0000ffu32 as i32}));
        p.store(
            "1".into(),
            UserLook {
                paint: paint.clone(),
                ..Default::default()
            },
        );
        p.set_color(Some("1"), &[], "#112233");
        assert_eq!(p.get("1").unwrap().paint, paint);
        assert_eq!(p.get("1").unwrap().color.as_deref(), Some("#112233"));
    }

    #[test]
    fn live_color_matches_by_lowercase_username_when_chat_sent_none() {
        let mut p = Paints::new();
        p.set_color(None, &["kicker".into()], "#445566");
        let c = |l: Option<Cow<UserLook>>| l.and_then(|l| l.color.clone());
        assert_eq!(
            c(p.look_for(None, "KicKer", false)).as_deref(),
            Some("#445566")
        );
        assert_eq!(c(p.look_for(None, "KicKer", true)), None, "chat color wins");
        assert_eq!(c(p.look_for(None, "other", false)), None);
        for i in 0..NAMES_CAP + 5 {
            p.set_color(None, &[format!("n{i}")], "#000000");
        }
        assert_eq!(p.names.len(), NAMES_CAP);
    }

    #[test]
    fn stv_only_knows_twitch_and_kick() {
        assert!(stv_known("123") && stv_known("kick_9"));
        assert!(!stv_known("yt_UCabc") && !stv_known("kick_") && !stv_known(""));
    }
}
