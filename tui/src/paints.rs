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
use crate::paintswatch;

/// resolved entries kept; the oldest go first.
const CACHE_CAP: usize = 4096;
/// live name colors kept by username.
const NAMES_CAP: usize = 1024;
/// ids waiting for a batch — a raid's worth of new chatters is bounded.
const PENDING_CAP: usize = 512;
/// senders whose emote set is held (non-empty ones only), the oldest out first.
const SETS_CAP: usize = 512;
/// emotes held across all those senders (about 200 bytes each, so a few megabytes): one heavy saver has hundreds,
/// and a busy room should not hold five hundred of them. the oldest sender goes first.
const SETS_EMOTES_CAP: usize = 30_000;
/// picture paints' colour strips kept, the oldest out first (a strip is 16 colours).
const SWATCH_CAP: usize = 512;
/// pictures waiting to be read: a raid's worth of new chatters is bounded.
const SWATCH_WAIT_CAP: usize = 128;
/// minimum spacing of picture reads: a trickle, so a busy room is never a burst against 7tv's cdn.
const SWATCH_SPACING: Duration = Duration::from_millis(300);
/// the server's per-request id limit.
const BATCH: usize = 50;
/// a failed batch waits this long before its ids go again.
const RETRY: Duration = Duration::from_secs(30);
/// minimum spacing of batches, so a busy channel is a trickle, not a stream.
const SPACING: Duration = Duration::from_millis(500);

/// what we know about one chatter. the `Default` (all empty) is a cached "nothing set".
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct UserLook {
    pub(crate) paint: Option<Paint>,
    /// the picture a picture paint is made of (7tv's, an address on its paint path): read off-thread into
    /// a gradient and put in `paint` when it lands (`Paints::pump`), never fetched by a draw.
    pub(crate) swatch: Option<String>,
    /// the paint is 7tv's (a heatsync paint beats it): `seventv_paints=off` draws the name plain.
    pub(crate) stv: bool,
    /// the heatsync-picked `#rrggbb` name color.
    pub(crate) color: Option<String>,
    /// the heatsync badge they picked to show (draws nothing for an unknown id).
    pub(crate) badge: Option<&'static heatsync_core::hsbadge::HsBadge>,
    /// the badge picture 7tv gives them (an address on 7tv's own badge path): drawn beside the room's badges
    /// unless 7tv's are off.
    pub(crate) stv_badge: Option<String>,
    /// when they first subscribed to heatsync plus, unix seconds: the server sends it only while the plus
    /// is active, so `Some` is an active member. it draws the plus mark, in place of any picked badge.
    pub(crate) plus: Option<i64>,
    /// the twitch id the look was found by, when the row carried none of its own (a went-live row names its
    /// streamer by the id chat taught us): the badges that hang off the id (ffz's, chatterino's) follow it
    pub(crate) uid: Option<u64>,
}

impl UserLook {
    /// whole months their plus has run at today's date, if it is active.
    pub(crate) fn plus_months(&self) -> Option<u32> {
        let since = self.plus?;
        let now = i64::try_from(crate::clock::now_secs()).unwrap_or(i64::MAX);
        Some(heatsync_core::plustenure::months(since, now))
    }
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
    /// a sender's heatsync emote set by sender id, from the answer that gave their look: the server's frame
    /// carries a set only when its own cache held it, so a first line is drawn from here when the frame had none.
    sets: HashMap<String, Arc<[Held]>>,
    sets_order: VecDeque<String>,
    /// emotes across `sets`, against [`SETS_EMOTES_CAP`].
    sets_emotes: usize,
    /// ids whose look holds only a live colour: the batch (paint, badge, emote set) is still unread, so a line
    /// of theirs asks for it. never past [`CACHE_CAP`], and dropped as the batch lands.
    colour_only: HashSet<String>,
    pending: Vec<String>,
    queued: HashSet<String>,
    inflight: bool,
    next_at: Instant,
    tx: Sender<Batch>,
    rx: Receiver<Batch>,
    /// the colour strip of each picture paint already read; `None` = read and no use, never asked again.
    swatches: HashMap<String, Option<Paint>>,
    swatches_order: VecDeque<String>,
    /// pictures to read, newest chatter last (read first: they are at the bottom of the screen).
    swatch_wait: Vec<String>,
    swatch_busy: bool,
    swatch_next: Instant,
    /// 7tv paints are on: pictures are only read then (off = nothing is fetched from 7tv's cdn).
    stv_on: bool,
    /// a strip landed since the last [`Paints::take_swatched`]: the frame must be drawn again.
    swatched: bool,
    swatch_tx: Sender<(String, paintswatch::Read)>,
    swatch_rx: Receiver<(String, paintswatch::Read)>,
    loader: fn(&str) -> paintswatch::Read,
}

impl Paints {
    pub(crate) fn new() -> Paints {
        let (tx, rx) = channel();
        let (swatch_tx, swatch_rx) = channel();
        Paints {
            known: HashMap::new(),
            order: VecDeque::new(),
            names: HashMap::new(),
            names_order: VecDeque::new(),
            sets: HashMap::new(),
            sets_order: VecDeque::new(),
            sets_emotes: 0,
            colour_only: HashSet::new(),
            pending: Vec::new(),
            queued: HashSet::new(),
            inflight: false,
            next_at: Instant::now(),
            tx,
            rx,
            swatches: HashMap::new(),
            swatches_order: VecDeque::new(),
            swatch_wait: Vec::new(),
            swatch_busy: false,
            swatch_next: Instant::now(),
            stv_on: true,
            swatched: false,
            swatch_tx,
            swatch_rx,
            loader: paintswatch::read,
        }
    }

    /// 7tv paints on or off (`seventv_paints`). turning them on reads the pictures of the looks held so far.
    pub(crate) fn set_stv(&mut self, on: bool) {
        if on == self.stv_on {
            return;
        }
        self.stv_on = on;
        if on {
            let urls: Vec<String> = self
                .known
                .values()
                .filter_map(|l| l.swatch.clone())
                .collect();
            for u in urls {
                self.want_swatch(&u);
            }
        }
    }

    /// did a picture paint's colours land since the last call: the lines on screen wear them next frame.
    pub(crate) fn take_swatched(&mut self) -> bool {
        std::mem::take(&mut self.swatched)
    }

    /// a look's picture paint, from the strip already read, else ask for the picture.
    fn dress(&mut self, look: &mut UserLook) {
        let Some(url) = look.swatch.clone() else {
            return;
        };
        match self.swatches.get(&url) {
            Some(Some(p)) => look.paint = Some(p.clone()),
            Some(None) => {}
            None => self.want_swatch(&url),
        }
    }

    fn want_swatch(&mut self, url: &str) {
        if !self.stv_on
            || self.swatches.contains_key(url)
            || self.swatch_wait.iter().any(|u| u == url)
            || self.swatch_wait.len() >= SWATCH_WAIT_CAP
        {
            return;
        }
        self.swatch_wait.push(url.to_string());
    }

    /// strips that finished: kept, and worn by every look that waits on that picture. one read at a time.
    fn pump_swatches(&mut self) {
        while let Ok((url, got)) = self.swatch_rx.try_recv() {
            self.swatch_busy = false;
            let strip = match got {
                paintswatch::Read::Got(p) => Some(p),
                paintswatch::Read::Bad => None,
                paintswatch::Read::Offline => {
                    self.swatch_next = Instant::now() + RETRY;
                    self.swatch_wait.insert(0, url);
                    continue;
                }
            };
            if let Some(p) = &strip {
                for look in self.known.values_mut() {
                    if look.swatch.as_deref() == Some(url.as_str()) {
                        look.paint = Some(p.clone());
                    }
                }
                self.swatched = true;
            }
            if self.swatches.insert(url.clone(), strip).is_none() {
                self.swatches_order.push_back(url);
            }
            while self.swatches.len() > SWATCH_CAP {
                match self.swatches_order.pop_front() {
                    Some(old) => {
                        self.swatches.remove(&old);
                    }
                    None => break,
                }
            }
        }
        if self.swatch_busy || !self.stv_on || Instant::now() < self.swatch_next {
            return;
        }
        let Some(url) = self.swatch_wait.pop() else {
            return;
        };
        self.swatch_busy = true;
        self.swatch_next = Instant::now() + SWATCH_SPACING;
        let (tx, load) = (self.swatch_tx.clone(), self.loader);
        std::thread::spawn(move || {
            let got = load(&url);
            let _ = tx.send((url, got));
        });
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

    /// the ids waiting for the next batch.
    #[cfg(test)]
    pub(crate) fn pending_for_test(&self) -> &[String] {
        &self.pending
    }

    /// a sender's set as the batch would have put it.
    #[cfg(test)]
    pub(crate) fn hold_for_test(&mut self, id: &str, set: Vec<Held>) {
        self.hold_set(id.to_string(), set);
    }

    #[cfg(test)]
    pub(crate) fn insert_for_test(&mut self, id: &str, look: UserLook) {
        self.store(id.to_string(), look);
    }

    /// ask for an id unless it's cached, queued, or the queue is full.
    pub(crate) fn want(&mut self, id: &str) {
        if (self.known.contains_key(id) && !self.colour_only.contains(id))
            || self.queued.contains(id)
            || self.pending.len() >= PENDING_CAP
        {
            return;
        }
        self.queued.insert(id.to_string());
        self.pending.push(id.to_string());
    }

    /// what is held for a sender id: no waiting, no request.
    pub(crate) fn cached(&self, id: &str) -> Option<&UserLook> {
        self.known.get(id)
    }

    /// what to draw a line's name with: the cached look for its sender id,
    /// else (only when chat sent no color) a live color matched by username.
    pub(crate) fn look_for(
        &self,
        uid: Option<&str>,
        user: &str,
        has_color: bool,
    ) -> Option<Cow<'_, UserLook>> {
        if let Some(l) = uid.and_then(|u| self.known.get(u)) {
            return Some(Cow::Borrowed(l));
        }
        let color = if has_color || self.names.is_empty() {
            None
        } else {
            self.names.get(&user.to_lowercase())
        };
        Some(Cow::Owned(UserLook {
            color: Some(color?.clone()),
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
                if self.colour_only.len() < CACHE_CAP {
                    self.colour_only.insert(id.to_string());
                }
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
        for c in channels.iter_mut() {
            let names = &c.names;
            for m in c.messages.iter_mut() {
                // a line with no id of its own is its sender's, as their other lines in this tab say
                let uid = m.uid.clone().or_else(|| {
                    names
                        .find(m.platform, &m.user, false)
                        .and_then(|h| h.uid.clone())
                });
                let Some(uid) = uid.as_deref().filter(|u| fresh.contains(*u)) else {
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
        }
        any
    }

    fn hold_set(&mut self, id: String, set: Vec<Held>) {
        // read again: a name the new read lacks is tombstoned, so lines said while they held it still draw it
        let set = match self.sets.get(&id) {
            Some(old) => senderset::merge(old, set, crate::clock::now_ms().max(0) as u64),
            None => set,
        };
        if set.is_empty() {
            if let Some(gone) = self.sets.remove(&id) {
                self.sets_emotes -= gone.len();
                self.sets_order.retain(|k| *k != id);
            }
            return;
        }
        self.sets_emotes += set.len();
        match self.sets.insert(id.clone(), set.into()) {
            None => self.sets_order.push_back(id),
            Some(old) => self.sets_emotes -= old.len(),
        }
        while self.sets.len() > SETS_CAP || self.sets_emotes > SETS_EMOTES_CAP {
            match self.sets_order.pop_front() {
                Some(old) => {
                    if let Some(gone) = self.sets.remove(&old) {
                        self.sets_emotes -= gone.len();
                    }
                }
                None => break,
            }
        }
    }

    /// merge finished batches; start the next one when due. the senders whose emote set just arrived.
    pub(crate) fn pump(&mut self) -> HashSet<String> {
        let mut fresh = HashSet::new();
        self.pump_swatches();
        while let Ok((ids, got)) = self.rx.try_recv() {
            self.inflight = false;
            match got {
                Some((mut got, mut sets)) => {
                    for id in ids {
                        // an emptied set matters only to a sender already held: the next read tombstones it
                        if let Some(set) = sets
                            .remove(&id)
                            .filter(|s| !s.is_empty() || self.sets.contains_key(&id))
                        {
                            fresh.insert(id.clone());
                            self.hold_set(id.clone(), set);
                        }
                        let mut look = got.remove(&id).unwrap_or_default();
                        // a live color that landed mid-fetch is newer
                        if let Some(old) = self.known.get(&id) {
                            look.color = old.color.clone().or(look.color);
                        }
                        self.dress(&mut look);
                        self.queued.remove(&id);
                        self.colour_only.remove(&id);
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

    fn store(&mut self, id: String, look: UserLook) {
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
    // a sender's emote set is the same on a twitch, kick or youtube name: every id the batch route knows is asked about
    let keys: Vec<String> = ids.iter().filter_map(|i| sender_key(i)).collect();
    let sets = if keys.is_empty() {
        Value::Null
    } else {
        http::sender_sets(&keys)?
    };
    let got = resolve(ids, &hs, &stv);
    Some((
        got,
        sets_of(&sets, ids, crate::clock::now_ms().max(0) as u64),
    ))
}

/// the same answer's emote sets by sender id: what a line of theirs can draw (core `senderset`). no new
/// request: this is the call the senders' sets already ride.
fn sets_of(answer: &Value, ids: &[String], now_ms: u64) -> HashMap<String, Vec<Held>> {
    let Some(sets) = answer.get("sets") else {
        return HashMap::new();
    };
    ids.iter()
        .filter_map(|id| {
            let rows = sets.get(sender_key(id)?)?;
            // an answer that names the sender with no rows is a set emptied (the next read tombstones what it held)
            rows.is_array()
                .then(|| (id.clone(), senderset::parse(rows, now_ms)))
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
pub(crate) fn resolve(ids: &[String], hs: &Value, stv: &Value) -> HashMap<String, UserLook> {
    ids.iter()
        .map(|id| {
            let spec = hs.get("paints").and_then(|p| p.get(id));
            let own = spec.and_then(Paint::from_heatsync);
            // a heatsync fill that is a 7tv picture: the picture's colours replace the base once read
            let own_picture = spec.and_then(Paint::heatsync_image);
            let theirs = stv
                .get("cosmetics")
                .and_then(|c| c.get(id))
                .and_then(|c| c.get("paint"));
            let heatsyncs = own.is_some() || own_picture.is_some();
            let (paint, swatch) = if heatsyncs {
                (own, own_picture)
            } else {
                let drawn = theirs.and_then(Paint::from_7tv);
                let picture = drawn.is_none().then(|| theirs.and_then(Paint::stv_image));
                (drawn, picture.flatten())
            };
            let stv_paint = !heatsyncs && (paint.is_some() || swatch.is_some());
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
            // `plus` is id → the ISO date their plus began, for active members only; anything else is no plus
            let plus = hs
                .get("plus")
                .and_then(|b| b.get(id))
                .and_then(Value::as_str)
                .and_then(heatsync_core::iso::parse);
            let stv_badge = stv
                .get("cosmetics")
                .and_then(|c| c.get(id))
                .and_then(|c| c.get("badge"))
                .and_then(stv_badge_url);
            (
                id.clone(),
                UserLook {
                    stv: stv_paint,
                    paint,
                    swatch,
                    color,
                    badge,
                    stv_badge,
                    plus,
                    uid: None,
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
    fn the_batch_answer_also_yields_each_senders_set_by_sender_id() {
        let answer = json!({"sets": {
            "twitch:1": [{"custom_name": "catJAM", "url": "https://cdn.heatsync.org/c.webp", "source": "upload"}],
            "kick:2": [{"custom_name": "Hidden", "cw": "gore"}],
            "ytc:UCexample000000000000004": [],
            "twitch:9": [{"custom_name": "Unasked", "url": "https://cdn.heatsync.org/u.webp"}]}});
        let got = sets_of(
            &answer,
            &ids(&[
                "1",
                "kick_2",
                "yt_UCexample000000000000004",
                "kick_3",
                "junk",
            ]),
            0,
        );
        assert_eq!(
            got.keys().cloned().collect::<HashSet<_>>(),
            HashSet::from(["1".into(), "kick_2".into(), "yt_UCexample000000000000004".into()]),
            "an unanswered id and an id with no key are none; a stub or an empty answer is an empty set: {got:?}"
        );
        assert_eq!(got["1"][0].emote.name, "catJAM");
        assert!(got["kick_2"].is_empty() && got["yt_UCexample000000000000004"].is_empty());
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
    fn held_emotes_are_bounded_across_senders_and_the_oldest_goes_first() {
        let mut p = Paints::new();
        let big = |n: usize| -> Vec<Held> {
            let rows: Vec<serde_json::Value> = (0..n)
                .map(|i| json!({"custom_name": format!("e{i}"), "url": format!("https://cdn.heatsync.org/{i}.webp")}))
                .collect();
            senderset::parse(&serde_json::Value::Array(rows), 0)
        };
        for i in 0..40 {
            p.hold_set(format!("kick_{i}"), big(1000));
        }
        assert!(p.sets_emotes <= SETS_EMOTES_CAP);
        assert_eq!(
            p.sets_emotes,
            p.sets.values().map(|s| s.len()).sum::<usize>()
        );
        assert!(!p.sets.contains_key("kick_0") && p.sets.contains_key("kick_39"));
        // a set read again replaces its old count
        p.hold_set("kick_39".into(), big(10));
        assert_eq!(
            p.sets_emotes,
            p.sets.values().map(|s| s.len()).sum::<usize>()
        );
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
    fn a_line_with_no_sender_id_gets_the_senders_emotes_from_the_id_their_other_lines_gave() {
        use heatsync_core::{Channel, Platform};
        let mut p = Paints::new();
        p.hold_set("77".into(), one("catJAM"));
        let line = |uid: Option<&str>| heatsync_core::Message {
            platform: Platform::Twitch,
            user: "amy".into(),
            text: "hi catJAM".into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: uid.map(str::to_string),
        };
        let mut ch = Channel::new("x_7", Platform::Twitch, 10);
        // a backfilled line (no id) first, then the live one that says whose the name is
        for m in [line(None), line(Some("77"))] {
            ch.names.note(&m);
            ch.messages.push_back(m);
        }
        let fresh = HashSet::from(["77".to_string()]);
        let mut chans = [ch];
        assert!(p.rescan(&mut chans, &fresh, true));
        assert!(chans[0].messages[0].refs().get("catJAM").is_some());
        assert!(chans[0].messages[1].refs().get("catJAM").is_some());
    }

    const UC: &str = "UCabcdefghijklmnopqrstuv";

    #[test]
    fn a_kick_or_youtube_chatter_is_asked_by_their_own_key() {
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
    fn the_plus_map_gives_each_active_member_their_first_subscribed_date_and_nobody_else() {
        let hs = json!({"paints": {}, "plus": {
            "1": "2026-01-02T03:04:05.678Z",
            "2": "not a date",
            "3": 7,
            "4": "2026-02-30T00:00:00.000Z",
        }});
        let got = resolve(&ids(&["1", "2", "3", "4", "5"]), &hs, &Value::Null);
        assert_eq!(
            got["1"].plus,
            heatsync_core::iso::parse("2026-01-02T03:04:05Z")
        );
        assert!(got["1"].plus.is_some());
        for k in ["2", "3", "4", "5"] {
            assert!(got[k].plus.is_none(), "{k}: not a member, or not a date");
        }
        // a server that predates the map sends none at all
        let old = resolve(&ids(&["1"]), &json!({"paints": {}}), &Value::Null);
        assert!(old["1"].plus.is_none());
    }

    #[test]
    fn a_looks_months_are_whole_months_since_the_first_day_and_none_without_a_plus() {
        use heatsync_core::plustenure::MONTH_SECS;
        let now = i64::try_from(crate::clock::now_secs()).unwrap();
        let at = |ago: i64| UserLook {
            plus: Some(now - ago),
            ..Default::default()
        };
        assert_eq!(UserLook::default().plus_months(), None);
        assert_eq!(at(0).plus_months(), Some(0));
        assert_eq!(at(3 * MONTH_SECS + 60).plus_months(), Some(3));
        assert_eq!(at(120 * MONTH_SECS + 60).plus_months(), Some(120));
        assert_eq!(
            at(-5 * MONTH_SECS).plus_months(),
            Some(0),
            "a future date is no tenure"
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

    const PIC: &str = "https://cdn.7tv.app/paint/01ABC/layer/01DEF/1x.webp";
    const STILL: &str = "https://cdn.7tv.app/paint/01ABC/layer/01DEF/1x_static.webp";

    fn picture_paint() -> Value {
        json!({"function": "URL", "color": null, "stops": [], "image_url": PIC,
            "shadows": [{"x_offset": 1, "y_offset": 1, "radius": 0.1, "color": 5593087}]})
    }

    fn red_blue() -> paintswatch::Read {
        paintswatch::Read::Got(Paint::from_strip(&[[255, 0, 0], [0, 0, 255]]).unwrap())
    }

    /// pump until the picture read lands (the read is one thread, no network).
    fn pump_until_swatched(p: &mut Paints) {
        for _ in 0..200 {
            p.pump();
            if p.take_swatched() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the picture never landed");
    }

    #[test]
    fn a_picture_paint_names_its_still_and_a_heatsync_paint_beats_it() {
        let stv = json!({"cosmetics": {"1": {"paint": picture_paint()}, "2": {"paint": picture_paint()}}});
        let hs = json!({"paints": {"2": {"base": {"type": "solid", "stops": [{"color": "#010203", "pos": 0}]}}}});
        let got = resolve(&ids(&["1", "2"]), &hs, &stv);
        // 7tv's picture: nothing to draw until its colours are read, but it is 7tv's (the switch cuts it)
        assert_eq!(got["1"].swatch.as_deref(), Some(STILL));
        assert!(got["1"].paint.is_none() && got["1"].stv);
        // someone with both wears heatsync's, as the desktop does
        assert!(got["2"].swatch.is_none() && !got["2"].stv);
        assert_eq!(got["2"].paint.as_ref().unwrap().sample(0.0), [1, 2, 3]);
    }

    #[test]
    fn a_heatsync_fill_that_is_a_7tv_picture_waits_for_its_colours_and_stays_heatsyncs() {
        let hs = json!({"paints": {"1": {"fill": {"layers": [{"kind": "image", "src": PIC}]},
            "base": {"type": "solid", "stops": [{"color": "#010203", "pos": 0}]}}}});
        let got = resolve(&ids(&["1"]), &hs, &Value::Null);
        assert_eq!(got["1"].swatch.as_deref(), Some(STILL));
        assert!(!got["1"].stv);
        // until the picture is read the base shows
        assert_eq!(got["1"].paint.as_ref().unwrap().sample(0.0), [1, 2, 3]);
    }

    #[test]
    fn a_picture_is_read_once_for_everyone_who_wears_it_and_then_they_wear_it() {
        static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let mut p = Paints::new();
        p.loader = |u| {
            assert_eq!(u, STILL);
            READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            red_blue()
        };
        let mut a = UserLook {
            swatch: Some(STILL.into()),
            stv: true,
            ..Default::default()
        };
        let mut b = a.clone();
        p.dress(&mut a);
        p.dress(&mut b);
        p.store("1".into(), a);
        p.store("2".into(), b);
        assert_eq!(p.swatch_wait.len(), 1, "one picture, asked once");
        pump_until_swatched(&mut p);
        assert_eq!(READS.load(std::sync::atomic::Ordering::SeqCst), 1);
        for id in ["1", "2"] {
            let paint = p.get(id).unwrap().paint.as_ref().unwrap();
            assert_eq!(paint.sample(0.0), [255, 0, 0]);
            assert_eq!(paint.sample(1.0), [0, 0, 255]);
        }
        // a look that arrives later is dressed at once, with no second read
        let mut c = UserLook {
            swatch: Some(STILL.into()),
            ..Default::default()
        };
        p.dress(&mut c);
        assert!(c.paint.is_some() && p.swatch_wait.is_empty());
    }

    #[test]
    fn a_picture_that_moves_lands_as_a_paint_that_moves() {
        let mut p = Paints::new();
        p.loader = |u| {
            assert_eq!(u, STILL);
            paintswatch::of_bytes(include_bytes!("../tests/fixtures/paint-animated.webp"))
        };
        let mut look = UserLook {
            swatch: Some(STILL.into()),
            stv: true,
            ..Default::default()
        };
        p.dress(&mut look);
        p.store("1".into(), look);
        pump_until_swatched(&mut p);
        let paint = p.get("1").unwrap().paint.as_ref().unwrap();
        assert!(
            paint.animated(),
            "the whole picture was read, not its first frame"
        );
    }

    #[test]
    fn nothing_is_fetched_while_7tv_paints_are_off_and_turning_them_on_reads_what_waited() {
        let mut p = Paints::new();
        p.loader = |_| red_blue();
        p.set_stv(false);
        let mut a = UserLook {
            swatch: Some(STILL.into()),
            stv: true,
            ..Default::default()
        };
        p.dress(&mut a);
        p.store("1".into(), a);
        p.pump();
        assert!(p.swatch_wait.is_empty() && !p.swatch_busy);
        p.set_stv(true);
        assert_eq!(p.swatch_wait.len(), 1);
        pump_until_swatched(&mut p);
        assert!(p.get("1").unwrap().paint.is_some());
    }

    #[test]
    fn a_picture_that_is_no_paint_is_not_asked_again_and_one_that_was_offline_is() {
        let mut p = Paints::new();
        p.loader = |_| paintswatch::Read::Bad;
        let mut a = UserLook {
            swatch: Some(STILL.into()),
            ..Default::default()
        };
        p.dress(&mut a);
        p.pump();
        for _ in 0..100 {
            if !p.swatch_busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            p.pump();
        }
        assert_eq!(p.swatches.get(STILL), Some(&None));
        p.dress(&mut a);
        assert!(p.swatch_wait.is_empty() && a.paint.is_none());
        // offline: back in line, after a wait
        let mut q = Paints::new();
        q.loader = |_| paintswatch::Read::Offline;
        q.want_swatch(STILL);
        q.pump();
        for _ in 0..100 {
            if !q.swatch_busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            q.pump();
        }
        assert_eq!(q.swatch_wait, vec![STILL.to_string()]);
        assert!(q.swatch_next > Instant::now() + Duration::from_secs(20));
    }

    #[test]
    fn stv_only_knows_twitch_and_kick() {
        assert!(stv_known("123") && stv_known("kick_9"));
        assert!(!stv_known("yt_UCabc") && !stv_known("kick_") && !stv_known(""));
    }
}
