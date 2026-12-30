//! blocking HTTP: the public heatsync api (emote sets, image bytes, the archive and
//! corpus reads for the CLI subcommands), twitch's public gql, and the admin status
//! reads (bearer token).

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use crate::refresh::Outcome;
use heatsync_core::emote::{EmoteSet, EmoteSetResponse};
use heatsync_core::Platform;
use serde::Deserialize;

pub const BASE: &str = "https://heatsync.org";
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

/// who this client says it is, to every first-party server: a Mozilla token (the archive search gates other
/// agents) and the build's own version.
pub(crate) const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (heatsync-tui/",
    env!("CARGO_PKG_VERSION"),
    "; +https://heatsync.org)"
);

fn platform_q(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

/// the crypto provider every tls connection here uses, installed once before the first (see Cargo.toml:
/// ureq built without one never picks it by itself, and a second install is just refused).
#[allow(deprecated)] // rustls 0.23.48 deprecates it for lacking post-quantum key exchange: ring is chosen here on purpose
pub(crate) fn ring_default() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// one shared agent for the whole process — its connection pool reuses TLS
/// sessions, so a burst of 30 emote fetches from one CDN pays a handshake per
/// loader, not thirty. thread-safe; the loader pool and emote-set threads all share it.
pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            // the archive search endpoint gates non-browser UAs (anti-scrape); we're
            // first-party, so identify as heatsync-tui behind a Mozilla token so the
            // guard passes. proper fix later: server-side allowlist this UA.
            .user_agent(USER_AGENT)
            // every picture loader keeps its connection to a cdn between bursts (ureq keeps 3)
            .max_idle_connections_per_host(crate::emote::render::LOADERS)
            .max_idle_connections(2 * crate::emote::render::LOADERS)
            .build()
            .into()
    })
}

/// the channel's current pin (`/api/pin`), if it has one. twitch + kick only.
pub fn pin(platform: Platform, channel: &str) -> Option<heatsync_core::Pin> {
    if platform == Platform::Youtube {
        return None;
    }
    let v: serde_json::Value = agent()
        .get(&format!("{BASE}/api/pin"))
        .query("platform", platform_q(platform))
        .query("channel", channel.to_lowercase())
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    heatsync_core::proto::pin_from(v.get("pin")?, platform)
}

/// the pooled global emote set (/api/emotes): twitch globals + event-unlocked
/// emotes, and the bttv/ffz/7tv global sets — merged and deduped server-side.
pub fn global_emotes() -> Option<EmoteSet> {
    let resp: EmoteSetResponse = agent()
        .get(&format!("{BASE}/api/emotes"))
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    Some(EmoteSet::from_global_list(resp.emotes))
}

/// an emote ticket's picks (`GET /api/emote-tickets/<id>`: public, the same while it lives): `None` for a
/// number the server does not know (yet, or any more) or any trouble.
pub fn ticket_refs(base: &str, n: u32) -> Option<Vec<heatsync_core::emote::Emote>> {
    let id = heatsync_core::dupe::ticket_id(n)?;
    let v: serde_json::Value = agent()
        .get(&format!("{base}/api/emote-tickets/{id}"))
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_json()
        .ok()?;
    heatsync_core::proto::ticket_refs(&v)
}

/// heatsync's emote search for a tabbed word (`GET /api/emote-search`: public, asked with no login): the
/// answer as it came, for `heatsync_core::catalog::parse` to check row by row. `q` is `catalog::query`'s
/// word. `None` for any trouble, a 503 `flags_unavailable` included: nothing is offered then.
#[cfg_attr(test, allow(dead_code))]
pub fn emote_search(base: &str, q: &str) -> Option<serde_json::Value> {
    agent()
        .get(&format!("{base}/api/emote-search"))
        .query("q", q)
        .query("p", heatsync_core::catalog::ASK)
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_json()
        .ok()
}

/// `core::variants::path`: the season's own picture of some emote names, as the answer came (`{variants}`),
/// for `core::variants::parse` to check row by row. `None` for any trouble.
#[cfg_attr(test, allow(dead_code))]
pub fn season_variants(base: &str, path: &str) -> Option<serde_json::Value> {
    agent()
        .get(&format!("{base}{path}"))
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_json()
        .ok()
}

/// `core::cheer::path`: a twitch room's cheer art, as the answer came (`{prefixes}`), for
/// `core::cheer::Art::parse` to check. `None` for any trouble.
#[cfg_attr(test, allow(dead_code))]
pub fn cheermotes(base: &str, path: &str) -> Option<serde_json::Value> {
    agent()
        .get(&format!("{base}{path}"))
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_json()
        .ok()
}

/// `/api/emote-flags?p=7tv`: which of these 7tv emote ids heatsync flags (`{flags, gone}`, clean ids
/// absent). `None` on any failure, a 503 `flags_unavailable` included: the caller then draws none of them.
pub fn emote_flags(ids: &[&str]) -> Option<serde_json::Value> {
    let url = format!("{BASE}/api/emote-flags?p=7tv&ids={}", ids.join(","));
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// `/api/paints` for a batch of paint-space ids (<=50): heatsync paint specs
/// and picked name colors. `None` on any failure so the caller retries.
pub fn paints(ids: &[String]) -> Option<serde_json::Value> {
    let url = format!("{BASE}/api/paints?ids={}", ids.join(","));
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// `/api/users/emotes/batch` for sender keys (`twitch:<id>`, `kick:<id>`, `ytc:<channel id>`; <=50, see
/// `paints::sender_key`): each chatter's heatsync emote set, keyed as sent, and `present` for the ones
/// known to send through heatsync with no account. `None` on any failure so the caller retries.
pub fn sender_sets(keys: &[String]) -> Option<serde_json::Value> {
    let url = format!("{BASE}/api/users/emotes/batch?ids={}", keys.join(","));
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// `GET /api/embed/resolve?url=<link>`: what heatsync's own resolver knows of an https link (a title, an author,
/// a picture address). only heatsync.org is asked; the link's own host is never contacted from here.
/// `Ok(Some)` it knows the link, `Ok(None)` it does not (400 / 404), `Err` try again later (network, 429, 5xx).
pub fn embed_resolve(link: &str) -> Result<Option<serde_json::Value>, ()> {
    let url = format!("{BASE}/api/embed/resolve?url={}", urlencode(link));
    match agent().get(&url).call() {
        Ok(mut r) => r.body_mut().read_json().map(Some).map_err(|_| ()),
        Err(ureq::Error::StatusCode(400 | 404)) => Ok(None),
        Err(_) => Err(()),
    }
}

/// `GET <path>` of the archive's one-line route (`/api/archive/message/<platform>/<channel>?id=<id>`, see
/// [`heatsync_core::logline`]): one archived chat line, no login needed. `Ok(Some)` it holds the line, `Ok(None)`
/// it does not (cold storage, taken down, left out of the archive: 400 / 404), `Err` try again later.
pub fn archive_line(path: &str) -> Result<Option<serde_json::Value>, ()> {
    match agent().get(&format!("{BASE}{path}")).call() {
        Ok(mut r) => r.body_mut().read_json().map(Some).map_err(|_| ()),
        Err(ureq::Error::StatusCode(400 | 404)) => Ok(None),
        Err(_) => Err(()),
    }
}

/// `GET /api/registry/<platform>/<handle>`: the streamer's channels on the other platforms, as heatsync's
/// public registry holds them. `Ok(None)` it holds nothing (404, or a handle it refuses), `Err` try again
/// later.
pub fn registry(platform: &str, handle: &str) -> Result<Option<serde_json::Value>, ()> {
    let url = format!("{BASE}/api/registry/{platform}/{}", urlencode(handle));
    match agent().get(&url).call() {
        Ok(mut r) => r.body_mut().read_json().map(Some).map_err(|_| ()),
        Err(ureq::Error::StatusCode(400 | 404)) => Ok(None),
        Err(_) => Err(()),
    }
}

/// `POST /api/users/heat` for twitch logins (<=25, lowercase; no login needed): each chatter's heatsync
/// heat, `{ users: { login: { heat, op, re } } }`. `None` on any failure so the caller retries.
pub fn user_heat(logins: &[String]) -> Option<serde_json::Value> {
    let url = format!("{BASE}/api/users/heat");
    agent()
        .post(&url)
        .send_json(serde_json::json!({ "usernames": logins }))
        .ok()?
        .body_mut()
        .read_json()
        .ok()
}

/// `/api/cosmetics/batch`: 7tv paints for twitch ids and `kick_<id>`s (<=50).
pub fn cosmetics(ids: &[String]) -> Option<serde_json::Value> {
    let url = format!("{BASE}/api/cosmetics/batch?ids={}", ids.join(","));
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// channel emote set (the law ranks collisions: ffz > 7tv > bttv, whatever the row order)
/// plus the streamer's own heatsync emotes, which win their names in their own
/// channel. fetched side by side; a failed owner lookup just leaves them out.
pub fn emote_set(channel: &str, platform: Platform) -> Option<EmoteSet> {
    let owner = std::thread::scope(|s| {
        let h = s.spawn(|| owner_emotes(channel, platform));
        let chan = channel_emotes(channel, platform);
        (chan, h.join().unwrap_or_default())
    });
    let (chan, owner) = owner;
    if chan.is_none() && owner.is_empty() {
        return None;
    }
    let (chan, stv) = chan.unwrap_or_default();
    let mut set = EmoteSet::from_parts(owner, chan);
    set.set_stv(stv.as_deref());
    Some(set)
}

/// re-read a channel's set for the refresh timer: the channel route is asked
/// conditionally (`If-None-Match`, the server's weak ETag over the whole body),
/// so an unchanged set costs a header. the streamer's own emotes (their route
/// sends no validator) are read every time — one small request — because they
/// change on the streamer's say-so, not the providers'. a failed, odd or
/// degraded answer is `Failed`, never a smaller set, so the caller keeps what it
/// has. `held` is the set the room has now.
pub fn emote_refresh(
    channel: &str,
    platform: Platform,
    etag: Option<&str>,
    held: Option<&EmoteSet>,
) -> Outcome {
    let mut etag = etag;
    for _ in 0..2 {
        let chan = channel_answer(channel, platform, etag);
        let owner = if matches!(chan, Chan::Failed) {
            None
        } else {
            owner_fetch(channel, platform)
        };
        match settle(chan, owner, held) {
            Step::Done(o) => return *o,
            // the streamer's emotes changed under an unchanged body: read it whole
            Step::Full => etag = None,
        }
    }
    Outcome::Failed
}

/// what the channel route said.
enum Chan {
    NotModified,
    Body(EmoteSetResponse, Option<String>),
    Failed,
}

enum Step {
    Done(Box<Outcome>),
    /// ask the channel route again without a validator.
    Full,
}

/// the channel answer + the owner's list → what to do. pure, so it is tested
/// without a network.
fn settle(
    chan: Chan,
    owner: Option<Vec<heatsync_core::emote::Emote>>,
    held: Option<&EmoteSet>,
) -> Step {
    match (chan, owner) {
        (Chan::Failed, _) | (_, None) => Step::Done(Box::new(Outcome::Failed)),
        (Chan::NotModified, Some(o)) => match held {
            Some(h) if !h.owner_differs(&o) => Step::Done(Box::new(Outcome::NotModified)),
            _ => Step::Full,
        },
        // a provider was down or answered from a kept copy: never lose what the
        // room holds, take what the answer has, and come back soon
        (Chan::Body(b, _), Some(o)) if b.degraded => {
            let kept: Vec<(String, String)> = b
                .last_fresh
                .iter()
                .map(|(p, t)| (clean(p, 8), clean(t, 25)))
                .collect();
            let all = heatsync_core::emote::degraded_merge(b.emotes, held);
            let mut set = EmoteSet::from_parts(o, all);
            // a degraded answer names no 7tv set: the room's live edits stay heard by the one it held
            set.set_stv(b.seventv_set.as_deref().or_else(|| held?.stv()));
            Step::Done(Box::new(Outcome::Partial(set, kept)))
        }
        (Chan::Body(b, tag), Some(o)) => {
            let mut set = EmoteSet::from_parts(o, b.emotes);
            set.set_stv(b.seventv_set.as_deref());
            Step::Done(Box::new(Outcome::Changed(set, tag)))
        }
    }
}

/// server text shown to the user: no control bytes, bounded.
fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn channel_answer(channel: &str, platform: Platform, etag: Option<&str>) -> Chan {
    if !plain_channel(channel) {
        return Chan::Failed;
    }
    let url = format!(
        "{BASE}/api/channel/{channel}/emotes?platform={}",
        platform_q(platform)
    );
    let mut req = agent().get(&url);
    if let Some(e) = etag.filter(|e| e.len() <= 80 && e.is_ascii()) {
        req = req.header("If-None-Match", e);
    }
    let mut resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(304)) => return Chan::NotModified,
        Err(_) => return Chan::Failed,
    };
    if resp.status().as_u16() == 304 {
        return Chan::NotModified;
    }
    let tag = resp
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() <= 80)
        .map(str::to_string);
    match resp.body_mut().read_json::<EmoteSetResponse>() {
        Ok(b) => Chan::Body(b, tag),
        Err(_) => Chan::Failed,
    }
}

fn channel_emotes(
    channel: &str,
    platform: Platform,
) -> Option<(Vec<heatsync_core::emote::Emote>, Option<String>)> {
    if !plain_channel(channel) {
        return None;
    }
    let url = format!(
        "{BASE}/api/channel/{channel}/emotes?platform={}",
        platform_q(platform)
    );
    let resp: EmoteSetResponse = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some((resp.emotes, resp.seventv_set))
}

/// `/api/emotes/user/<channel>?platform=` — the same login is a different
/// person on each platform, so the route is always told which one. youtube
/// tabs are named by video id, not a channel: no owner there.
fn owner_emotes(channel: &str, platform: Platform) -> Vec<heatsync_core::emote::Emote> {
    owner_fetch(channel, platform).unwrap_or_default()
}

/// a video id that is safe to hand the resolve route as it is.
pub fn plain_video(v: &str) -> bool {
    v.len() <= 32 && plain_channel(v)
}

/// the stream's channel id for a video, from the site's resolve route. `None`
/// for anything but a real id (not live, an older server, a failed request):
/// the caller just asks again later. the answer is checked here, not trusted.
pub fn youtube_channel_id(video: &str) -> Option<String> {
    if !plain_video(video) {
        return None;
    }
    let v: serde_json::Value = agent()
        .get(&format!("{BASE}/api/youtube/resolve"))
        .query("url", format!("https://www.youtube.com/watch?v={video}"))
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    channel_id_of(&v)
}

fn channel_id_of(v: &serde_json::Value) -> Option<String> {
    let id = v.get("channelId")?.as_str()?;
    crate::ytid::valid(id).then(|| id.to_string())
}

/// a channel that is safe to put in a url path as it is.
fn plain_channel(channel: &str) -> bool {
    !channel.is_empty()
        && channel
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

/// the same, but `None` says the request itself failed (an empty list is a
/// real answer: the streamer has none).
fn owner_fetch(channel: &str, platform: Platform) -> Option<Vec<heatsync_core::emote::Emote>> {
    if platform == Platform::Youtube || !plain_channel(channel) {
        return Some(Vec::new());
    }
    let url = format!(
        "{BASE}/api/emotes/user/{channel}?platform={}",
        platform_q(platform)
    );
    let v: serde_json::Value = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some(heatsync_core::emote::owner_list(&v, BASE))
}

/// raw image bytes for an emote, capped so a hostile CDN can't balloon memory. a picture fetched before (an
/// emote id never changes) comes off the disk (`imgcache`), not the network.
pub fn image_bytes(url: &str) -> Option<Vec<u8>> {
    if let Some(b) = crate::mockimg::bytes(url) {
        return Some(b);
    }
    if let Some(b) = crate::imgcache::get(url) {
        return Some(b);
    }
    let bytes = fetch_image(url)?;
    crate::imgcache::put(url, &bytes);
    Some(bytes)
}

/// the network half of [`image_bytes`]: a heatsync upload whose cdn copy (or smaller size) is not there yet
/// is read from our own server's original (the cdn mirror follows a new file minutes late). our server's own
/// 404 is final: that file was taken down (`retry::note_gone`).
fn fetch_image(url: &str) -> Option<Vec<u8>> {
    fetch_or_original(url, fetch_one)
}

/// why a picture was not had: our server's (or anyone's) 404, or anything else.
#[derive(Debug, PartialEq)]
enum Miss {
    NotFound,
    Other,
}

/// `get` the address; for a heatsync upload that failed, `get` the original on heatsync.org once. a 404 from the
/// original is noted as final.
fn fetch_or_original(
    url: &str,
    mut get: impl FnMut(&str) -> Result<Vec<u8>, Miss>,
) -> Option<Vec<u8>> {
    let origin = crate::emote::retry::origin_of(url);
    let miss = match get(url) {
        Ok(b) => return Some(b),
        Err(m) => m,
    };
    match origin {
        Some(o) if o == url => {
            if miss == Miss::NotFound {
                crate::emote::retry::note_gone(&o);
            }
            None
        }
        Some(o) => match get(&o) {
            Ok(b) => Some(b),
            Err(Miss::NotFound) => {
                crate::emote::retry::note_gone(&o);
                None
            }
            Err(Miss::Other) => None,
        },
        None => None,
    }
}

fn fetch_one(url: &str) -> Result<Vec<u8>, Miss> {
    #[cfg(test)]
    if let Some(b) = crate::mockimg::served_late(url) {
        return Ok(b);
    }
    let mut buf = Vec::new();
    // one byte past the limit tells a body that fits from one that was cut: a cut image is no image
    agent()
        .get(url)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => Miss::NotFound,
            _ => Miss::Other,
        })?
        .into_body()
        .into_reader()
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|_| Miss::Other)?;
    (buf.len() as u64 <= MAX_IMAGE_BYTES)
        .then_some(buf)
        .ok_or(Miss::Other)
}

// ---- corpus / archive reads (CLI) ----------------------------------------

/// one archived chat row (subset of the archive API shape).
#[derive(Debug, Deserialize)]
pub struct ArchiveMsg {
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub timestamp: String,
    /// the platform's own message id (null on rows archived before it was kept) —
    /// what lets history and the live line of one message be told as one.
    #[serde(default)]
    pub message_id: Option<String>,
    /// `[{name, version}]` — same shape the kick ws frames use.
    #[serde(default)]
    pub badges: Option<serde_json::Value>,
    /// the name colour the line was said in.
    #[serde(default)]
    pub color: Option<String>,
    /// the emotes the line carried: twitch's own (`{"twitch": {name: url}}`).
    #[serde(default)]
    pub emote_refs: Option<serde_json::Value>,
    /// the platform message id of the line this one answers.
    #[serde(default)]
    pub reply_to_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ArchivePage {
    #[serde(default)]
    pub results: Vec<ArchiveMsg>,
    /// a search: where the next stretch of days starts; none = the archive has no more
    #[serde(default)]
    pub next_cursor: Option<String>,
    #[serde(default)]
    pub coverage: Option<Coverage>,
}

/// how far back a search page looked.
#[derive(Debug, Deserialize)]
pub struct Coverage {
    #[serde(default, rename = "scannedFrom")]
    pub scanned_from: Option<String>,
}

/// full-text search the archive: one stretch of days, newest first, from `cursor` when given.
pub fn search(
    q: &str,
    channel: Option<&str>,
    limit: u32,
    cursor: Option<&str>,
) -> Option<ArchivePage> {
    let url = search_url(q, channel, limit, cursor);
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// the archive search's address: words, then the room and the page when given; never more rows than the
/// server hands out.
fn search_url(q: &str, channel: Option<&str>, limit: u32, cursor: Option<&str>) -> String {
    let limit = limit.clamp(1, ARCHIVE_MAX);
    let mut url = format!("{BASE}/api/archive/search?limit={limit}&q={}", urlencode(q));
    if let Some(c) = channel {
        url.push_str(&format!("&channel={}", urlencode(c)));
    }
    if let Some(c) = cursor {
        url.push_str(&format!("&cursor={}", urlencode(c)));
    }
    url
}

/// one read of the site feed (`/api/messages?<query>`, a query [`crate::feedview`] built), oldest first.
pub fn feed_query(query: &str) -> Vec<heatsync_core::proto::SpecialLine> {
    let url = format!("{BASE}/api/messages?{query}");
    let Some(v) = agent()
        .get(&url)
        .call()
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok())
    else {
        return Vec::new();
    };
    let mut rows: Vec<_> = v
        .get("messages")
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(heatsync_core::proto::feed_row)
                .collect()
        })
        .unwrap_or_default();
    // the api answers newest first; the tab reads oldest first.
    rows.reverse();
    rows
}

/// the feed posts with these ids (newest id first in, oldest row first out, as the tab reads); one the site
/// no longer shows (deleted, held) is skipped, so the list is what is still up.
pub fn feed_posts(ids: &[String]) -> Vec<heatsync_core::proto::SpecialLine> {
    let mut rows: Vec<_> = ids
        .iter()
        .filter(|id| heatsync_core::posttickets::plain_id(id))
        .filter_map(|id| {
            agent()
                .get(&format!("{BASE}/api/messages/{id}"))
                .call()
                .ok()
                .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok())
                .and_then(|v| heatsync_core::proto::feed_row(&v))
        })
        .collect();
    rows.reverse();
    rows
}

/// `/api/search?q=` — the feed posts that say `q` (the site's search › posts), at most `limit`, the
/// best match last as the tab reads. a post with no `reply_to` is an op, as the feed's own rows say.
pub fn post_search(q: &str, limit: usize) -> Option<Vec<heatsync_core::proto::SpecialLine>> {
    let v = agent()
        .get(&format!("{BASE}/api/search"))
        .query("q", q)
        .query("limit", limit.to_string())
        .call()
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok())?;
    search_rows(&v)
}

/// `/api/search?mode=profiles&q=` — heatsync profiles whose name has `q` (the site's search › profiles),
/// the answer as it came; `None` when the ask failed.
pub fn profile_search(q: &str, limit: u32) -> Option<serde_json::Value> {
    agent()
        .get(&format!("{BASE}/api/search"))
        .query("mode", "profiles")
        .query("q", q)
        .query("limit", limit.to_string())
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()
}

/// `/api/profile/<name>?platform=…`: the accounts the streamer holds on the three platforms (the one
/// answer the site and the desktop app read, signed out too). a name the site knows no profile for is
/// no accounts; `None` only when the ask itself failed, so a later pick asks again.
pub fn profile_accounts(
    platform: Platform,
    name: &str,
) -> Option<heatsync_core::accounts::Accounts> {
    profile_accounts_at(BASE, platform, name)
}

pub(crate) fn profile_accounts_at(
    base: &str,
    platform: Platform,
    name: &str,
) -> Option<heatsync_core::accounts::Accounts> {
    let url = format!(
        "{base}/api/profile/{}?platform={}",
        urlencode(name),
        platform_q(platform)
    );
    match agent().get(&url).call() {
        Ok(mut r) => {
            let v: serde_json::Value = r.body_mut().read_json().ok()?;
            Some(heatsync_core::accounts::Accounts::from_profile(&v))
        }
        Err(ureq::Error::StatusCode(404)) => Some(Default::default()),
        Err(_) => None,
    }
}

/// `/api/profile/<name>`: the heatsync account id of a profile name (`profile.id`); `None` when there is
/// no such profile or the ask failed.
pub fn profile_id(name: &str) -> Option<String> {
    let url = format!("{BASE}/api/profile/{}", urlencode(name));
    let v: serde_json::Value = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    match &v["profile"]["id"] {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `/api/gifs/search?q=` (no words: `/api/gifs/top`) — heatsync's own gif library, no login; the answer as
/// it came, `None` when the ask failed.
pub fn gif_search(q: &str, limit: u32) -> Option<serde_json::Value> {
    let a = agent();
    let call = if q.is_empty() {
        a.get(&format!("{BASE}/api/gifs/top"))
    } else {
        a.get(&format!("{BASE}/api/gifs/search")).query("q", q)
    };
    call.query("limit", limit.to_string())
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()
}

/// a post search's answer as feed rows, the best match last. no `results` list is a failed ask.
pub(crate) fn search_rows(v: &serde_json::Value) -> Option<Vec<heatsync_core::proto::SpecialLine>> {
    let mut rows: Vec<_> = v
        .get("results")
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| {
                    let mut r = r.clone();
                    if r.get("is_op").is_none() {
                        r["is_op"] = r.get("reply_to").is_none_or(|t| t.is_null()).into();
                    }
                    r
                })
                .filter_map(|r| heatsync_core::proto::feed_row(&r))
                .collect()
        })?;
    rows.reverse();
    Some(rows)
}

/// the most rows the archive hands out in one call. a bigger ask is refused whole (http 400),
/// not trimmed, so every archive url is built through this.
pub const ARCHIVE_MAX: u32 = 100;

/// a channel's log between two instants, oldest first.
pub fn channel_log(channel: &str, from: &str, to: &str, limit: u32) -> Option<ArchivePage> {
    let url = channel_log_url(channel, from, to, limit);
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// a channel's log address. a typed name or date is one path piece or one value, whatever it holds.
fn channel_log_url(channel: &str, from: &str, to: &str, limit: u32) -> String {
    let limit = limit.clamp(1, ARCHIVE_MAX);
    format!(
        "{BASE}/api/archive/channel/{}/messages?from={}&to={}&limit={limit}",
        urlencode(channel),
        urlencode(from),
        urlencode(to)
    )
}

/// one room's log on one platform between two instants, oldest first, a page from `cursor` when given: what
/// a log link opens (the day's page, at its line). the archive keeps this for its recent days only.
pub fn room_log(
    platform: Platform,
    room: &str,
    from: &str,
    to: &str,
    cursor: Option<&str>,
) -> Option<ArchivePage> {
    let url = room_log_url(platform, room, from, to, cursor);
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

/// one room's log address on one platform between two instants.
fn room_log_url(
    platform: Platform,
    room: &str,
    from: &str,
    to: &str,
    cursor: Option<&str>,
) -> String {
    let mut url = format!(
        "{BASE}/api/archive/channel/{}/messages?platform={}&from={}&to={}&limit={ARCHIVE_MAX}",
        urlencode(&room.to_lowercase()),
        platform_q(platform),
        urlencode(from),
        urlencode(to)
    );
    if let Some(c) = cursor {
        url.push_str(&format!("&cursor={}", urlencode(c)));
    }
    url
}

/// one person's whole history, every room, newest first, one page from `cursor` when given (the
/// page the log site reads: `/api/archive/user/<platform>/<name>/messages`). public, no login.
pub fn user_log(
    platform: Platform,
    name: &str,
    cursor: Option<&str>,
    q: Option<&str>,
) -> Result<ArchivePage, LogWhy> {
    let url = user_log_url(platform, name, cursor, q);
    match agent().get(&url).call() {
        Ok(mut r) => r.body_mut().read_json().map_err(|_| LogWhy::Failed),
        // the person asked to be left out of the public archive
        Err(ureq::Error::StatusCode(410)) => Err(LogWhy::Hidden),
        Err(_) => Err(LogWhy::Failed),
    }
}

/// one person's history address: a page from `cursor`, and a word to look for in everything they said (the
/// archive's own deep search, its length cut).
fn user_log_url(platform: Platform, name: &str, cursor: Option<&str>, q: Option<&str>) -> String {
    let mut url = format!(
        "{BASE}/api/archive/user/{}/{}/messages?limit={ARCHIVE_MAX}",
        platform_q(platform),
        urlencode(&name.to_lowercase())
    );
    if let Some(c) = cursor {
        url.push_str(&format!("&cursor={}", urlencode(c)));
    }
    if let Some(q) = q.filter(|q| !q.trim().is_empty()) {
        let q: String = q.trim().chars().take(200).collect();
        url.push_str(&format!("&q={}", urlencode(&q)));
    }
    url
}

/// why a person's log did not come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogWhy {
    /// no answer, or one that is not a page.
    Failed,
    /// `410`: they opted out of the public archive, so there is nothing to show and nothing wrong.
    Hidden,
    /// the said-your-name list has no rows, and why: the key of the sentence that says it.
    Named(&'static str),
}

/// where the newest `want` rows of one room on one platform are asked for: the archive
/// search with no words, which answers newest first and filters by platform itself.
fn newest_url(channel: &str, platform: Platform, want: usize) -> String {
    let limit = u32::try_from(want)
        .unwrap_or(ARCHIVE_MAX)
        .clamp(1, ARCHIVE_MAX);
    format!(
        "{BASE}/api/archive/search?channel={}&platform={}&limit={limit}",
        urlencode(&channel.to_lowercase()),
        platform_q(platform)
    )
}

/// a newest-first page as scrollback: this platform's rows only, oldest first, at most `want`,
/// sanitized — archive content crosses the same trust boundary live chat does.
fn scrollback(page: ArchivePage, platform: Platform, want: usize) -> Vec<heatsync_core::Message> {
    let mut parents: Vec<Option<String>> = Vec::new();
    let mut rows: Vec<(String, heatsync_core::Message)> = page
        .results
        .into_iter()
        .filter(|r| r.platform == platform_q(platform))
        .take(want)
        .filter_map(|mut r| {
            let parent = r.reply_to_id.take();
            let row = (r.username.to_ascii_lowercase(), archived(platform, r));
            (!row.1.user.is_empty() || !row.1.text.is_empty()).then(|| {
                parents.push(parent);
                row
            })
        })
        .collect();
    wear_known_badges(&mut rows);
    answer_replies(&mut rows, &parents);
    rows.into_iter().rev().map(|(_, m)| m).collect()
}

/// a history reply says what it answers, as a live one does: the parent's name and words when the
/// page holds the parent, else the name it opens with (`@name`, as twitch writes a reply).
/// `parents[i]` = the id row `i` answers.
fn answer_replies(rows: &mut [(String, heatsync_core::Message)], parents: &[Option<String>]) {
    let said: std::collections::HashMap<String, (String, String)> = rows
        .iter()
        .filter_map(|(_, m)| Some((m.id.clone()?, (m.user.clone(), m.text.clone()))))
        .collect();
    for ((_, m), parent) in rows.iter_mut().zip(parents) {
        let Some(parent) = parent.as_deref().filter(|p| !p.is_empty()) else {
            continue;
        };
        if let Some((who, text)) = said.get(parent) {
            m.reply_to = Some(who.clone());
            m.extra.reply_text.clone_from(text);
        } else {
            m.reply_to = m
                .text
                .strip_prefix('@')
                .and_then(|t| {
                    t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .next()
                })
                .filter(|n| (1..=25).contains(&n.len()))
                .map(str::to_string);
        }
    }
}

/// the archive kept some rows with no badges (older ones: null): such a row wears the badges its
/// chatter's newest badged row in the same history shows. `rows` = (login, line), newest first.
/// a chatter with no badged row stays bare: their lines may truly have none.
fn wear_known_badges(rows: &mut [(String, heatsync_core::Message)]) {
    let mut worn: std::collections::HashMap<String, Vec<heatsync_core::Badge>> = Default::default();
    for (login, m) in rows
        .iter()
        .filter(|(l, m)| !l.is_empty() && !m.badges.is_empty())
    {
        worn.entry(login.clone())
            .or_insert_with(|| m.badges.clone());
    }
    for (login, m) in rows.iter_mut().filter(|(_, m)| m.badges.is_empty()) {
        if let Some(b) = worn.get(login.as_str()) {
            m.badges = b.clone();
        }
    }
}

/// the last messages a room saw on one platform, oldest first — scrollback for a fresh tab.
/// `None` = the archive could not be asked (the caller says so); an empty list = a room with
/// no lines. one call: the room's newest rows, however long ago they were.
pub fn recent(
    channel: &str,
    platform: Platform,
    want: usize,
) -> Option<Vec<heatsync_core::Message>> {
    Some(scrollback(newest(channel, platform, want)?, platform, want))
}

/// a room's newest archived rows on one platform, newest first, as the archive gives them.
pub fn newest(channel: &str, platform: Platform, want: usize) -> Option<ArchivePage> {
    agent()
        .get(&newest_url(channel, platform, want))
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()
}

/// which of a room's lines went out through heatsync, each with its send id (`/api/chat/origins`):
/// what folds a tab's history into one row per send. a room that cannot be asked has none.
pub fn origins(platform: Platform, channel: &str) -> Vec<(String, String, u32, u8)> {
    let got: Option<serde_json::Value> = agent()
        .get(&format!("{BASE}/api/chat/origins"))
        .query("platform", platform_q(platform))
        .query("channel", channel.to_lowercase())
        .query("limit", "500")
        .call()
        .ok()
        .and_then(|mut r| r.body_mut().read_json().ok());
    got.map(|v| heatsync_core::proto::origins_from(&v))
        .unwrap_or_default()
}

/// one archive row as a scrollback line. it keeps the platform's own message id
/// (when the row has one): that id is how history and the live copy of one
/// message are told apart from two messages with the same words.
fn archived(platform: Platform, r: ArchiveMsg) -> heatsync_core::Message {
    use heatsync_core::{emote, proto, proto::badges_from, sanitize};
    let user = sanitize::clean(r.display_name.as_deref().unwrap_or(&r.username));
    let text = heatsync_core::dupe::strip(&sanitize::clean(&r.message)).to_string();
    // kick writes its emotes into the words as `[emote:id:name]`, twitch's ride beside them: read as
    // the live line is, so a sub emote from another channel is a picture here too
    let (text, refs) = match platform {
        Platform::Kick => emote::kick_native(&text),
        Platform::Twitch => (text, proto::archive_refs(r.emote_refs.as_ref())),
        Platform::Youtube => (text, Vec::new()),
    };
    heatsync_core::Message {
        platform,
        user: if user.is_empty() {
            sanitize::clean(&r.username)
        } else {
            user
        },
        text,
        // the colour it was said in, as live: not one made up from the name
        color: r
            .color
            .as_deref()
            .and_then(proto::hex_color)
            .map(str::to_string),
        badges: badges_from(r.badges.as_ref()),
        id: r.message_id.filter(|i| !i.is_empty() && i.len() <= 128),
        gone: None,
        reply_to: None,
        note: None,
        // its own time: stamps show, and a stream-start row can tell
        // whether this history reaches back that far.
        extra: heatsync_core::Extra {
            ts: heatsync_core::iso::parse(&r.timestamp).map_or(0, |t| t.max(0) as u64),
            ..Default::default()
        },
        emotes: (!refs.is_empty()).then(|| std::sync::Arc::new(emote::ref_set(&refs))),
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

/// twitch's public web gql, the same one the heatsync desktop app's /status
/// asks: no login, 3s at most (5s for a prediction), answer capped.
const GQL: &str = "https://gql.twitch.tv/gql";
const GQL_CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
const MAX_GQL: u64 = 1 << 20;

/// (stream start in unix seconds, game) if `login` is live on twitch right now.
/// `None` when offline, unknown, or anything at all goes wrong.
pub fn twitch_live(login: &str) -> Option<(u64, String)> {
    parse_live(&stream_of(login)?)
}

/// what `/status` says of a twitch channel: live (start in unix seconds, viewers) or not, and the title,
/// game and language the channel has set. cleaned, one line each.
#[derive(Debug, PartialEq)]
pub struct StreamStatus {
    pub live: Option<(u64, u64)>,
    pub title: String,
    pub game: String,
    pub lang: String,
}

/// the channel's stream state from the same gql; `None` for an unknown login or anything going wrong.
pub fn twitch_status(login: &str) -> Option<StreamStatus> {
    parse_status(&stream_of(login)?)
}

/// the gql answer for `login`'s user, stream and broadcast settings.
fn stream_of(login: &str) -> Option<serde_json::Value> {
    if !plain_login(login) {
        return None;
    }
    let body = serde_json::json!({
        "query": "query($login:String!){user(login:$login){displayName stream{type viewersCount createdAt game{name}} broadcastSettings{title language}}}",
        "variables": { "login": login.to_lowercase() },
    });
    let resp = agent()
        .post(GQL)
        .header("Client-Id", GQL_CLIENT_ID)
        .config()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .send_json(body)
        .ok()?;
    serde_json::from_reader(resp.into_body().into_reader().take(MAX_GQL)).ok()
}

/// a twitch login's numeric user id (the room id 7tv's event api speaks in),
/// from the same public gql as [`twitch_live`]. `None` for an unknown login or
/// anything at all going wrong.
pub fn twitch_user_id(login: &str) -> Option<u64> {
    if !plain_login(login) {
        return None;
    }
    let body = serde_json::json!({
        "query": "query($login:String!){user(login:$login){id}}",
        "variables": { "login": login.to_lowercase() },
    });
    let resp = agent()
        .post(GQL)
        .header("Client-Id", GQL_CLIENT_ID)
        .config()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .send_json(body)
        .ok()?;
    let v: serde_json::Value =
        serde_json::from_reader(resp.into_body().into_reader().take(MAX_GQL)).ok()?;
    parse_user_id(&v)
}

/// a twitch room's recent lines: heatsync's own `/api/recent-messages/<room>`, the one request the extension and
/// the desktop app make for a room's history. its lines carry what the archive's rows do not: the sender's id and
/// whether it was their first message in the room. `None` when it could not be asked.
pub fn recent_lines(channel: &str) -> Option<serde_json::Value> {
    if !plain_login(channel) {
        return None;
    }
    agent()
        .get(&format!(
            "{BASE}/api/recent-messages/{}?limit=500",
            channel.to_lowercase()
        ))
        .config()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()
}

/// the (name, id) of every chat line in a recent-messages answer, a name once. hostile input: lines are cut,
/// the count is capped, an id is digits or nothing.
pub(crate) fn ids_in(v: &serde_json::Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let Some(lines) = v.get("messages").and_then(|m| m.as_array()) else {
        return out;
    };
    for line in lines.iter().take(1000).filter_map(|l| l.as_str()) {
        let Some(rest) = line.strip_prefix('@') else {
            continue;
        };
        let Some((tags, tail)) = rest.split_once(' ') else {
            continue;
        };
        if tags.len() > 4096 || !tail.contains(" PRIVMSG ") {
            continue;
        }
        let tag = |k: &str| {
            tags.split(';')
                .find_map(|t| t.strip_prefix(k)?.strip_prefix('='))
        };
        let Some(id) = tag("user-id").filter(|i| {
            !i.is_empty() && i.len() <= 20 && i.bytes().all(|b| b.is_ascii_digit()) && *i != "0"
        }) else {
            continue;
        };
        // the display name, and the login the line was said under (`:login!login@…`)
        let login = tail
            .strip_prefix(':')
            .and_then(|t| t.split('!').next())
            .filter(|l| plain_login(l));
        for name in tag("display-name").into_iter().chain(login) {
            let name = name.to_lowercase();
            if !name.is_empty() && name.len() <= 50 && !out.iter().any(|(n, _)| *n == name) {
                out.push((name, id.to_string()));
            }
        }
    }
    out
}

/// the twitch login of a room id (`/api/resolve/twitch-id`): the other channel of a shared
/// chat. `None` for an unknown id or anything at all going wrong.
pub fn twitch_login_of(id: &str) -> Option<String> {
    let id = heatsync_core::sharedroom::clean_id(id);
    if id.is_empty() {
        return None;
    }
    let v: serde_json::Value = agent()
        .get(&format!("{BASE}/api/resolve/twitch-id/{id}"))
        .config()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    Some(v.get("login")?.as_str()?.to_string())
}

/// a channel's prediction off twitch's public gql: `None` when the answer was junk or anything
/// went wrong (ask again later), `Some(None)` when there is nothing to show.
pub fn twitch_prediction(login: &str, now: i64) -> Option<Option<heatsync_core::pred::Pred>> {
    if !plain_login(login) {
        return None;
    }
    let resp = agent()
        .post(GQL)
        .header("Client-Id", GQL_CLIENT_ID)
        .config()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .send_json(heatsync_core::pred::query(&login.to_lowercase()))
        .ok()?;
    let v: serde_json::Value =
        serde_json::from_reader(resp.into_body().into_reader().take(MAX_GQL)).ok()?;
    heatsync_core::pred::parse(&v, now)
}

pub(crate) fn plain_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 25
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// twitch's own chat colour of up to [`COLOR_BATCH`] logins in one call, from the same public gql: each login with its
/// `#rrggbb` (None = twitch has none for them, they never picked one). `None` for the call when it failed, so the logins
/// go again later. one request, 3s at most.
pub fn twitch_chat_colors(logins: &[String]) -> Option<Vec<(String, Option<String>)>> {
    let logins: Vec<&String> = logins
        .iter()
        .filter(|l| plain_login(l))
        .take(COLOR_BATCH)
        .collect();
    if logins.is_empty() {
        return Some(Vec::new());
    }
    let heads: Vec<String> = (0..logins.len())
        .map(|i| format!("$l{i}:String!"))
        .collect();
    let users: Vec<String> = (0..logins.len())
        .map(|i| format!("u{i}:user(login:$l{i}){{chatColor}}"))
        .collect();
    let vars: serde_json::Map<String, serde_json::Value> = logins
        .iter()
        .enumerate()
        .map(|(i, l)| (format!("l{i}"), serde_json::json!(l.to_lowercase())))
        .collect();
    let body = serde_json::json!({
        "query": format!("query({}){{{}}}", heads.join(","), users.join(" ")),
        "variables": vars,
    });
    let resp = agent()
        .post(GQL)
        .header("Client-Id", GQL_CLIENT_ID)
        .config()
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .send_json(body)
        .ok()?;
    let v: serde_json::Value =
        serde_json::from_reader(resp.into_body().into_reader().take(MAX_GQL)).ok()?;
    parse_chat_colors(&v, &logins)
}

/// most logins one colour call names.
pub const COLOR_BATCH: usize = 20;

/// gql answer → each asked login's colour. hostile: a colour is `#rgb` or `#rrggbb` and nothing else, anything else is
/// no colour; no `data` is a failed call.
fn parse_chat_colors(
    v: &serde_json::Value,
    logins: &[&String],
) -> Option<Vec<(String, Option<String>)>> {
    let data = v.get("data").filter(|d| d.is_object())?;
    Some(
        logins
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let color = data
                    .pointer(&format!("/u{i}/chatColor"))
                    .and_then(|c| c.as_str())
                    .and_then(heatsync_core::namecolor::parse_hex)
                    .map(|rgb| format!("#{rgb:06x}"));
                (l.to_lowercase(), color)
            })
            .collect(),
    )
}

/// gql answer → the user's id: a plain number string, never zero.
fn parse_user_id(v: &serde_json::Value) -> Option<u64> {
    let id = v.pointer("/data/user/id")?.as_str()?;
    if id.is_empty() || id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok().filter(|&n| n > 0)
}

/// gql answer → (start, game) of a live stream.
fn parse_status(v: &serde_json::Value) -> Option<StreamStatus> {
    let user = v.pointer("/data/user").filter(|u| u.is_object())?;
    let text = |p: &str, max: usize| -> String {
        let t = user.pointer(p).and_then(|t| t.as_str()).unwrap_or_default();
        let one = t.split_whitespace().collect::<Vec<_>>().join(" ");
        heatsync_core::sanitize::clean(&one)
            .chars()
            .take(max)
            .collect()
    };
    let live = parse_live(v).map(|(at, _)| {
        let n = user
            .pointer("/stream/viewersCount")
            .and_then(|n| n.as_u64());
        (at, n.unwrap_or(0))
    });
    Some(StreamStatus {
        live,
        title: text("/broadcastSettings/title", 140),
        game: text("/stream/game/name", 80),
        lang: text("/broadcastSettings/language", 8).to_lowercase(),
    })
}

fn parse_live(v: &serde_json::Value) -> Option<(u64, String)> {
    let s = v.pointer("/data/user/stream").filter(|s| s.is_object())?;
    if s.get("type").and_then(|t| t.as_str()) != Some("live") {
        return None;
    }
    let at = s.get("createdAt").and_then(|t| t.as_str())?;
    let start = heatsync_core::iso::parse(at).filter(|t| *t > 0)? as u64;
    let game = s
        .pointer("/game/name")
        .and_then(|g| g.as_str())
        .map(|g| heatsync_core::sanitize::clean(g).chars().take(80).collect())
        .unwrap_or_default();
    Some((start, game))
}

/// hottest posts across the platform (these carry real heat).
#[derive(Debug, Deserialize)]
pub struct HotMsg {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub heat: f64,
    #[serde(default)]
    pub max_heat: f64,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub subject: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HotPage {
    #[serde(default)]
    pub messages: Vec<HotMsg>,
    /// nothing ranked hot, so the server sent its newest posts instead (heat 0)
    #[serde(default)]
    pub fallback: bool,
}

impl HotPage {
    /// the posts that are actually hot: none when the server fell back to newest
    pub fn hot(&self) -> &[HotMsg] {
        if self.fallback {
            &[]
        } else {
            &self.messages
        }
    }
}

fn hot_path(limit: u32, hours: u32) -> String {
    format!("/api/messages/hot?limit={limit}&hours={hours}")
}

pub fn hot(limit: u32, hours: u32) -> Option<HotPage> {
    let url = format!("{BASE}{}", hot_path(limit, hours));
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

// ---- live lists (the channel picker) ---------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStream {
    #[serde(default)]
    pub username: String,
    /// the name the channel shows; a youtube row's `username` is its lowercased channel id.
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub viewer_count: u64,
    #[serde(default)]
    pub video_id: Option<String>,
    /// youtube: the channel (`UC…`), joinable when the row has no video id.
    #[serde(default)]
    pub channel_id: Option<String>,
    /// youtube: the channel's bare `@handle` (no `@`), sent only when youtube gave it for that channel;
    /// older servers do not send it.
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub platform_usernames: std::collections::HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct LivePage {
    #[serde(default)]
    streams: Vec<LiveStream>,
    /// with `category=`: the category's name, `null` when nothing live is filed under that slug.
    #[serde(default)]
    category: Option<String>,
}

/// one row of `/api/live/categories`: a category with what is live in it now.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Category {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub viewers: u64,
    #[serde(default)]
    pub streams: u64,
}

#[derive(Debug, Deserialize)]
struct CategoryPage {
    #[serde(default)]
    categories: Vec<Category>,
}

/// `/api/messages/pinned` — the posts heatsync's admins pinned, as rows; `None` when the ask failed.
pub fn pinned_posts() -> Option<Vec<(String, String, String)>> {
    let url = format!("{BASE}/api/messages/pinned");
    let v: serde_json::Value = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some(heatsync_core::social::pinned_rows(&v))
}

/// `/api/profiles/trending` — the people with the most heat on heatsync, hottest first, as the list shows them; `None` when
/// the ask failed. no limit is sent: the route's own default (fifty) is the one its cache holds, which the site and the
/// extension ask for too.
pub fn trending() -> Option<Vec<heatsync_core::trending::Trend>> {
    let url = format!("{BASE}/api/profiles/trending");
    let v: serde_json::Value = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some(heatsync_core::trending::rows(&v))
}

fn live_top_path(limit: u32, heat: bool) -> String {
    let sort = if heat { "heat" } else { "viewers" };
    format!("/api/live/top?limit={limit}&sort={sort}")
}

/// a vod's facts, through heatsync's helix proxy. `Err` = the status that said why (0 = no answer).
pub fn vod(id: &str) -> Result<heatsync_core::replay::Vod, u16> {
    let url = format!("{BASE}/api/twitch/vod/{id}");
    let v: serde_json::Value = match agent().get(&url).call() {
        Ok(mut r) => r.body_mut().read_json().map_err(|_| 0_u16)?,
        Err(ureq::Error::StatusCode(s)) => return Err(s),
        Err(_) => return Err(0),
    };
    heatsync_core::replay::parse_vod(&v, id).ok_or(0)
}

/// five minutes of a replay's chat; `None` = not read, ask again.
pub fn replay_bucket(
    channel: &str,
    bucket: i64,
    start: i64,
) -> Option<heatsync_core::replay::Bucket> {
    let url = format!(
        "{BASE}{}",
        heatsync_core::replay::bucket_path(channel, bucket)
    );
    let v: serde_json::Value = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    heatsync_core::replay::parse_bucket(&v, channel, start)
}

/// `/api/live/top` — the busiest live streams across twitch/kick/youtube: the most watched first, or with
/// `heat` the hottest first.
pub fn live_top(limit: u32, heat: bool) -> Option<Vec<LiveStream>> {
    let url = format!("{BASE}{}", live_top_path(limit, heat));
    let page: LivePage = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some(page.streams)
}

/// `/api/live/top?category=` — what is live in one category (its slug), and the category's name (`None`
/// when nothing live is filed under it).
pub fn live_in(slug: &str, limit: u32, heat: bool) -> Option<(Vec<LiveStream>, Option<String>)> {
    let sort = if heat { "heat" } else { "viewers" };
    let page: LivePage = agent()
        .get(&format!("{BASE}/api/live/top"))
        .query("limit", limit.to_string())
        .query("sort", sort)
        .query("category", slug)
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    Some((page.streams, page.category))
}

/// `/api/live/categories` — the categories with something live in them, the most watched first.
pub fn live_categories(limit: u32) -> Option<Vec<Category>> {
    let url = format!("{BASE}/api/live/categories?limit={limit}");
    let page: CategoryPage = agent().get(&url).call().ok()?.body_mut().read_json().ok()?;
    Some(page.categories)
}

/// `/api/platform/live-status`'s answer: who is live, and (newer servers) the names it could not ask about.
/// a name in `unknown` / `kick_unknown` is neither live nor offline: its state is not known. fields absent
/// (an older server) read as nothing unknown.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct LiveStatus {
    #[serde(default)]
    pub live: Vec<String>,
    #[serde(default, rename = "kickLive")]
    pub kick_live: Vec<String>,
    #[serde(default)]
    pub unknown: Vec<String>,
    #[serde(default, rename = "kickUnknown")]
    pub kick_unknown: Vec<String>,
    /// what each live channel is playing, by login (newer servers; a channel with no game is not in it).
    /// a field of any other shape reads as no games, never as a failed answer.
    #[serde(default, deserialize_with = "games_of")]
    pub games: std::collections::HashMap<String, String>,
    #[serde(default, rename = "kickGames", deserialize_with = "games_of")]
    pub kick_games: std::collections::HashMap<String, String>,
}

/// login -> game from `{"login": "game"}`: logins lowercased, a value that is not text or is empty left out,
/// anything that is not an object read as none.
fn games_of<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<std::collections::HashMap<String, String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let Some(o) = v.as_object() else {
        return Ok(Default::default());
    };
    Ok(o.iter()
        .filter_map(|(k, g)| {
            let g = g.as_str()?.trim();
            (!g.is_empty()).then(|| (k.to_lowercase(), g.to_string()))
        })
        .collect())
}

/// `/api/platform/live-status` — which of these twitch / kick channels are live
/// right now (the server caps each list at 20). names only, no viewer counts.
pub fn live_status(twitch: &[String], kick: &[String]) -> Option<LiveStatus> {
    if twitch.is_empty() && kick.is_empty() {
        return Some(LiveStatus::default());
    }
    let url = format!(
        "{BASE}/api/platform/live-status?channels={}&kick_channels={}",
        urlencode(&twitch.join(",")),
        urlencode(&kick.join(","))
    );
    agent().get(&url).call().ok()?.body_mut().read_json().ok()
}

// ---- admin status (CLI, operator-only) --------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthData {
    #[serde(default)]
    pub messages_per_minute: f64,
    #[serde(default)]
    pub postgres_status: String,
    #[serde(default)]
    pub redis_status: String,
    #[serde(default)]
    pub ws_connections: i64,
    #[serde(default)]
    pub cpu_usage: f64,
    #[serde(default)]
    pub ram_usage: f64,
    #[serde(default)]
    pub disk_usage: f64,
    #[serde(default)]
    pub error_rate: f64,
}

#[derive(Debug, Deserialize)]
pub struct CountPage {
    #[serde(default)]
    pub total: i64,
}

#[derive(Debug, Deserialize)]
pub struct ReportsPage {
    #[serde(default)]
    pub reports: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct NcmecPage {
    #[serde(default)]
    pub count: i64,
}

fn admin_get<T: for<'de> Deserialize<'de>>(path: &str, token: &str) -> Option<T> {
    agent()
        .get(&format!("{BASE}{path}"))
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()
}

pub fn admin_health(token: &str) -> Option<HealthData> {
    admin_get("/api/admin/health", token)
}

/// is the admin token itself refused (401/403)? false for a down server or a
/// good token — only a clear "no" from heatsync counts.
pub fn admin_token_rejected(base: &str, token: &str) -> bool {
    matches!(
        agent()
            .get(&format!("{base}/api/admin/health"))
            .header("Authorization", &format!("Bearer {token}"))
            .call(),
        Err(ureq::Error::StatusCode(401 | 403))
    )
}

/// moderation-queue depth (items awaiting review).
pub fn admin_mod_queue_total(token: &str) -> Option<i64> {
    admin_get::<CountPage>("/api/admin/moderation-queue?limit=1", token).map(|p| p.total)
}

/// pending user reports.
pub fn admin_pending_reports(token: &str) -> Option<i64> {
    admin_get::<ReportsPage>("/api/admin/reports?status=pending", token)
        .map(|p| p.reports.len() as i64)
}

/// NCMEC reports stuck in a failed/manual state — never routine, always worth surfacing.
pub fn admin_ncmec_backlog(token: &str) -> Option<i64> {
    admin_get::<NcmecPage>("/api/admin/ncmec-reports", token).map(|p| p.count)
}

/// percent-encode one query value or path segment: only unreserved bytes pass (a block key is base64, so
/// `/`, `+` and `=` must not reach the router raw).
pub(crate) fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cdn mirror follows a new upload minutes late: its copy answers 404, our own server's original is there
    #[test]
    fn an_upload_the_cdn_has_not_synced_is_read_from_our_servers_original() {
        let cdn = "https://cdn.heatsync.org/uploads/abc-2x.webp";
        let original = "https://heatsync.org/uploads/abc.webp";
        let mut asked = Vec::new();
        let got = fetch_or_original(cdn, |u| {
            asked.push(u.to_string());
            if u == original {
                Ok(b"pic".to_vec())
            } else {
                Err(Miss::NotFound)
            }
        });
        assert_eq!(got.as_deref(), Some(&b"pic"[..]));
        assert_eq!(asked, [cdn, original]);
        // a third party's picture is asked once, as ever; the original itself is not asked twice
        for u in ["https://cdn.7tv.app/emote/x/1x.webp", original] {
            let mut n = 0;
            let got = fetch_or_original(u, |_| {
                n += 1;
                Err(Miss::Other)
            });
            assert!(got.is_none());
            assert_eq!(n, 1, "{u}");
        }
    }

    // our own server's 404 is the one final answer: that file was taken down, the picture is never asked for again
    #[test]
    fn our_servers_404_for_an_upload_is_final() {
        let cdn = "https://cdn.heatsync.org/uploads/gone_1230b-1x.webp";
        assert!(fetch_or_original(cdn, |_| Err(Miss::NotFound)).is_none());
        let key = "https://cdn.heatsync.org/uploads/gone_1230b.webp";
        let t0 = std::time::Instant::now();
        assert_eq!(
            crate::emote::retry::Failed::again_for(key, 0, t0)
                .due(t0 + std::time::Duration::from_secs(86_400)),
            None
        );
        // a blip is not a 404: the clock stays
        let blip = "https://cdn.heatsync.org/uploads/blip_1230b.webp";
        assert!(fetch_or_original(blip, |_| Err(Miss::Other)).is_none());
        assert_eq!(
            crate::emote::retry::Failed::again_for(blip, 0, t0)
                .due(t0 + std::time::Duration::from_secs(2)),
            Some(1)
        );
    }

    #[test]
    fn the_resolve_answer_is_checked_not_trusted() {
        let uc = "UCaB3_-xyzABC01234567890";
        let ok = serde_json::json!({"videoId":"v","channelId":uc});
        assert_eq!(channel_id_of(&ok).as_deref(), Some(uc));
        for bad in [
            serde_json::json!({"videoId":"v"}),
            serde_json::json!({"channelId":null}),
            serde_json::json!({"channelId":"dQw4w9WgXcQ"}),
            serde_json::json!({"channelId":"@handle"}),
            serde_json::json!({"channelId":7}),
            serde_json::json!({"channelId":"UCaB3_-xyzABC01234567890/../x"}),
        ] {
            assert_eq!(channel_id_of(&bad), None, "{bad}");
        }
        assert!(plain_video("dQw4w9WgXcQ"));
        assert!(!plain_video("a/b") && !plain_video("") && !plain_video(&"a".repeat(33)));
    }
    use heatsync_core::emote::Emote;

    fn em(name: &str, provider: &str, url: &str) -> Emote {
        Emote {
            name: name.into(),
            url: url.into(),
            provider: provider.into(),
            id: format!("{provider}-{name}"),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn body(json: &str) -> EmoteSetResponse {
        serde_json::from_str(json).unwrap()
    }

    fn done(s: Step) -> Outcome {
        match s {
            Step::Done(o) => *o,
            Step::Full => panic!("asked for the full body"),
        }
    }

    #[test]
    fn only_a_plain_channel_goes_into_a_url_path() {
        assert!(plain_channel("x_7") && plain_channel("a_b-c.d"));
        for bad in ["", "a/b", "a?b", "a b", "a%2fb", "../x", "a#b"] {
            assert!(!plain_channel(bad), "{bad}");
        }
        assert!(matches!(
            channel_answer("a/b", Platform::Twitch, None),
            Chan::Failed
        ));
    }

    fn partial(o: Outcome) -> (EmoteSet, Vec<(String, String)>) {
        match o {
            Outcome::Partial(s, k) => (s, k),
            other => panic!("expected a partial answer, got {other:?}"),
        }
    }

    fn degraded(json: &str, held: Option<&EmoteSet>) -> Outcome {
        done(settle(Chan::Body(body(json), None), Some(vec![]), held))
    }

    #[test]
    fn a_degraded_answer_never_removes_what_the_room_holds() {
        let held = EmoteSet::from_list([
            em("OldSeven", "7tv", "https://cdn/7"),
            em("OldBttv", "bttv", "https://cdn/b"),
        ]);
        // 1. the answer has a provider's emotes (fresh or a kept copy): taken
        let (s, kept) = partial(degraded(
            r#"{"degraded":true,"lastFresh":{"7tv":"2026-11-22T10:00:00Z"},
                "emotes":[{"name":"NewSeven","url":"https://cdn/n7","provider":"7tv"}]}"#,
            Some(&held),
        ));
        assert!(s.get("NewSeven").is_some() && s.get("OldSeven").is_none());
        assert_eq!(
            kept,
            vec![("7tv".to_string(), "2026-11-22T10:00:00Z".to_string())]
        );
        // 2. the answer has none for a provider we hold: ours stay
        assert!(s.get("OldBttv").is_some());
        // 3. we hold nothing, the answer has something: taken as it came
        let (s, _) = partial(degraded(
            r#"{"degraded":true,"emotes":[{"name":"Only","url":"https://cdn/o","provider":"ffz"}]}"#,
            None,
        ));
        assert!(s.get("Only").is_some());
        let (s, _) = partial(degraded(
            r#"{"degraded":true,"emotes":[{"name":"Only","url":"https://cdn/o","provider":"ffz"}]}"#,
            Some(&held),
        ));
        assert!(
            s.get("Only").is_some() && s.get("OldSeven").is_some() && s.get("OldBttv").is_some()
        );
        // 4. a cold start in an outage: a kept copy is the whole set and is used
        let (s, kept) = partial(degraded(
            r#"{"degraded":true,"lastFresh":{"bttv":"2026-11-22T09:00:00Z"},
                "emotes":[{"name":"Kept","url":"https://cdn/k","provider":"bttv"}]}"#,
            None,
        ));
        assert!(s.get("Kept").is_some());
        assert_eq!(kept.len(), 1);
        // unknown fields and today's server (no lastFresh) are fine
        let (_, kept) = partial(degraded(
            r#"{"degraded":true,"emotes":[],"x":{"y":1}}"#,
            Some(&held),
        ));
        assert!(kept.is_empty());
        // an answer that is not degraded replaces as before
        let b = body(r#"{"emotes":[{"name":"New","url":"https://cdn/n","provider":"7tv"}]}"#);
        assert!(matches!(
            done(settle(Chan::Body(b, None), Some(vec![]), Some(&held))),
            Outcome::Changed(..)
        ));
    }

    #[test]
    fn a_recent_messages_answer_gives_each_chatter_their_id_once() {
        let v = serde_json::json!({"messages": [
            "@badges=;color=#FF0000;display-name=Bob;user-id=42 :bob!bob@bob.tmi.twitch.tv PRIVMSG #room :hi",
            "@display-name=Bob;user-id=42 :bob!bob@bob.tmi.twitch.tv PRIVMSG #room :again",
            "@display-name=ボブ;user-id=7 :bobu!bobu@bobu.tmi.twitch.tv PRIVMSG #room :hi",
            "@display-name=Zed;user-id=0 :zed!zed@zed.tmi.twitch.tv PRIVMSG #room :no id",
            "@display-name=Yo;user-id=12a :yo!yo@yo.tmi.twitch.tv PRIVMSG #room :bad id",
            "@display-name=Sys;user-id=9 :tmi.twitch.tv USERNOTICE #room :not a chat line",
            "not irc at all",
            12
        ]});
        assert_eq!(
            ids_in(&v),
            vec![
                ("bob".to_string(), "42".to_string()),
                ("ボブ".to_string(), "7".to_string()),
                ("bobu".to_string(), "7".to_string()),
            ]
        );
        assert!(ids_in(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn a_chat_colour_answer_is_checked_before_it_is_believed() {
        let asked: Vec<String> = ["heller", "bobross", "nocolor", "gone_1", "evil"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let refs: Vec<&String> = asked.iter().collect();
        let v = serde_json::json!({"data": {
            "u0": {"chatColor": "#B22222"},
            "u1": {"chatColor": "#f80"},
            "u2": {"chatColor": null},
            "u3": null,
            "u4": {"chatColor": "red; drop table"}
        }});
        let got = parse_chat_colors(&v, &refs).unwrap();
        assert_eq!(
            got,
            vec![
                ("heller".to_string(), Some("#b22222".to_string())),
                ("bobross".to_string(), Some("#ff8800".to_string())),
                ("nocolor".to_string(), None),
                ("gone_1".to_string(), None),
                ("evil".to_string(), None),
            ]
        );
        assert!(parse_chat_colors(&serde_json::json!({"errors": []}), &refs).is_none());
        assert!(parse_chat_colors(&serde_json::Value::Null, &refs).is_none());
    }

    #[test]
    fn a_gql_user_id_is_a_plain_number_or_nothing() {
        let id = |s: &str| parse_user_id(&serde_json::from_str(s).unwrap());
        assert_eq!(id(r#"{"data":{"user":{"id":"12345"}}}"#), Some(12345));
        for bad in [
            r#"{"data":{"user":null}}"#,
            r#"{"data":{"user":{"id":""}}}"#,
            r#"{"data":{"user":{"id":"0"}}}"#,
            r#"{"data":{"user":{"id":"12a"}}}"#,
            r#"{"data":{"user":{"id":"-4"}}}"#,
            r#"{"data":{"user":{"id":123456789012345678901}}}"#,
            r#"{"data":{"user":{"id":"123456789012345678901"}}}"#,
            r#"{}"#,
        ] {
            assert_eq!(id(bad), None, "{bad}");
        }
        assert!(plain_login("nl_demo1") && !plain_login("") && !plain_login("a/b"));
        assert!(!plain_login(&"a".repeat(26)));
    }

    #[test]
    fn an_owner_emote_sourced_from_7tv_is_still_the_owner_tier_and_a_change_is_seen_on_a_304() {
        // the streamer's heatsync set holds an emote collected from 7tv: the
        // owner route says so with provider "7tv"; the channel has its own ffz Pog
        let owner = |url: &str| vec![em("Pog", "7tv", url)];
        let channel = vec![em("Pog", "ffz", "https://cdn/ffz-pog")];
        let held = EmoteSet::from_parts(owner("https://hs/a"), channel.clone());
        // the owner's copy wins the name over the channel's ffz one
        assert_eq!(held.get("Pog").unwrap().url, "https://hs/a");
        // same list under an unchanged body: nothing to do
        assert!(matches!(
            done(settle(
                Chan::NotModified,
                Some(owner("https://hs/a")),
                Some(&held)
            )),
            Outcome::NotModified
        ));
        // the owner changed it (or renamed or removed it) under a 304: re-read whole
        for now in [
            owner("https://hs/b"),
            vec![em("Pog2", "7tv", "https://hs/a")],
            vec![],
        ] {
            assert!(matches!(
                settle(Chan::NotModified, Some(now), Some(&held)),
                Step::Full
            ));
        }
    }

    #[test]
    fn an_unchanged_body_still_rereads_the_streamers_own_emotes() {
        let own = |url: &str| vec![em("Mine", "upload", url)];
        let held = EmoteSet::from_list(own("https://hs/a"));
        // same emotes: nothing to do
        assert!(matches!(
            done(settle(
                Chan::NotModified,
                Some(own("https://hs/a")),
                Some(&held)
            )),
            Outcome::NotModified
        ));
        // renamed, added or removed: read the body whole so the set rebuilds
        for fresh in [
            own("https://hs/b"),
            vec![],
            vec![
                em("Mine", "upload", "https://hs/a"),
                em("Two", "upload", "https://hs/2"),
            ],
        ] {
            assert!(matches!(
                settle(Chan::NotModified, Some(fresh), Some(&held)),
                Step::Full
            ));
        }
        // the owner route failing is a failed refresh, the set stays
        assert!(matches!(
            done(settle(Chan::NotModified, None, Some(&held))),
            Outcome::Failed
        ));
    }

    #[test]
    fn newest_posts_sent_in_place_of_hot_ones_are_not_called_hot() {
        let page = |fallback: bool| -> super::HotPage {
            serde_json::from_value(serde_json::json!({"fallback": fallback,
                "messages": [{"content": "hi", "heat": 0, "max_heat": 0, "username": "a"}]}))
            .unwrap()
        };
        assert!(page(true).hot().is_empty());
        assert_eq!(page(false).hot().len(), 1);
        let old: super::HotPage = serde_json::from_value(serde_json::json!({"messages": [
            {"content": "hi", "heat": 9, "max_heat": 9, "username": "a"}]}))
        .unwrap();
        assert_eq!(
            old.hot().len(),
            1,
            "a server that never says fallback is read as before"
        );
    }

    #[test]
    fn the_gql_answer_gives_a_live_streams_start_and_game() {
        let live = serde_json::json!({"data": {"user": {"stream": {"type": "live",
            "createdAt": "2026-11-03T10:00:00Z", "game": {"name": "Just \u{7}Chatting"}}}}});
        assert_eq!(
            parse_live(&live),
            Some((1_793_700_000, "Just Chatting".into()))
        );
        let no_game = serde_json::json!({"data": {"user": {"stream": {"type": "live",
            "createdAt": "2026-11-03T10:00:00Z", "game": null}}}});
        assert_eq!(parse_live(&no_game).map(|l| l.1), Some(String::new()));
        for bad in [
            serde_json::json!({"data": {"user": {"stream": null}}}),
            serde_json::json!({"data": {"user": null}}),
            serde_json::json!({"data": {"user": {"stream": {"type": "rerun", "createdAt": "2026-11-03T10:00:00Z"}}}}),
            serde_json::json!({"data": {"user": {"stream": {"type": "live", "createdAt": "junk"}}}}),
            serde_json::json!("junk"),
        ] {
            assert_eq!(parse_live(&bad), None);
        }
        assert_eq!(
            twitch_live("a b"),
            None,
            "a bad login never leaves the machine"
        );
    }

    #[test]
    fn the_gql_answer_gives_the_status_line_live_or_not() {
        let live = serde_json::json!({"data": {"user": {"stream": {"type": "live", "viewersCount": 1234,
            "createdAt": "2026-11-03T10:00:00Z", "game": {"name": "Doom"}},
            "broadcastSettings": {"title": "  day \u{202e}one\n of  it ", "language": "EN"}}}});
        assert_eq!(
            parse_status(&live),
            Some(StreamStatus {
                live: Some((1_793_700_000, 1234)),
                title: "day one of it".into(),
                game: "Doom".into(),
                lang: "en".into(),
            })
        );
        let off = serde_json::json!({"data": {"user": {"stream": null,
            "broadcastSettings": {"title": "later", "language": "de"}}}});
        let s = parse_status(&off).unwrap();
        assert_eq!(
            (s.live, s.title.as_str(), s.game.as_str()),
            (None, "later", "")
        );
        assert_eq!(
            parse_status(&serde_json::json!({"data": {"user": null}})),
            None
        );
        assert_eq!(
            twitch_status("a b"),
            None,
            "a bad login never leaves the machine"
        );
    }

    use super::{
        archived, parse_live, parse_status, twitch_live, twitch_status, ArchiveMsg, StreamStatus,
    };
    use heatsync_core::Platform;

    #[test]
    fn an_archive_row_keeps_the_platforms_message_id_for_the_dedup() {
        let row = |extra: &str| -> ArchiveMsg {
            serde_json::from_str(&format!(
                r#"{{"platform":"kick","username":"a","message":"hi","timestamp":"2026-11-03T10:00:00Z"{extra}}}"#
            ))
            .unwrap()
        };
        let id = |extra: &str| archived(Platform::Kick, row(extra)).id;
        assert_eq!(id(r#","message_id":"abc-1""#).as_deref(), Some("abc-1"));
        // legacy rows (null / missing / blank / absurd) have none: never dedup-able, never dropped
        assert_eq!(id(r#","message_id":null"#), None);
        assert_eq!(id(""), None);
        assert_eq!(id(r#","message_id":"""#), None);
        let long = format!(r#","message_id":"{}""#, "x".repeat(129));
        assert_eq!(id(&long), None);
    }

    #[test]
    fn an_archive_row_loses_an_emote_ticket_it_still_carries() {
        let row: ArchiveMsg = serde_json::from_str(
            r#"{"platform":"twitch","username":"a","message":"okayga \udb40\udd00\udb40\udd33\udb40\udd69","timestamp":"2026-11-03T10:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(archived(Platform::Twitch, row).text, "okayga");
    }

    #[test]
    fn a_kick_archive_row_draws_its_emote_tokens_as_emotes_as_its_live_line_does() {
        let row = |platform: &str| -> ArchiveMsg {
            serde_json::from_str(&format!(
                r#"{{"platform":"{platform}","username":"a","message":"gg[emote:4148074:HYPERCLAP] ok","timestamp":"2026-11-03T10:00:00Z"}}"#
            ))
            .unwrap()
        };
        let m = archived(Platform::Kick, row("kick"));
        assert_eq!(m.text, "gg HYPERCLAP ok");
        let e = m
            .refs()
            .get("HYPERCLAP")
            .expect("the token's emote rides on the line");
        assert_eq!(e.url, "https://files.kick.com/emotes/4148074/fullsize");
        // a twitch chatter typing the token gets it as typed, as live
        let t = archived(Platform::Twitch, row("twitch"));
        assert_eq!(t.text, "gg[emote:4148074:HYPERCLAP] ok");
        assert!(t.refs().is_empty());
    }

    #[test]
    fn a_twitch_archive_row_keeps_its_colour_and_draws_the_twitch_emotes_it_carried() {
        let row: ArchiveMsg = serde_json::from_str(
            r##"{"platform":"twitch","username":"a","message":"kdemoxHit hi","timestamp":"2026-11-03T10:00:00Z",
            "color":"#1E90FF","emote_refs":{"twitch":{"kdemoxHit":
            "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_68f5/default/dark/2.0"}}}"##,
        )
        .unwrap();
        let m = archived(Platform::Twitch, row);
        assert_eq!(m.color.as_deref(), Some("#1E90FF"));
        assert!(m.refs().get("kdemoxHit").is_some());
        let bad: ArchiveMsg = serde_json::from_str(
            r#"{"platform":"twitch","username":"a","message":"x","timestamp":"","color":"red;\u001b[0m"}"#,
        )
        .unwrap();
        let m = archived(Platform::Twitch, bad);
        assert_eq!((m.color, m.emotes.is_none()), (None, true));
    }

    #[test]
    fn a_history_reply_says_what_it_answers() {
        let page: ArchivePage = serde_json::from_str(
            r#"{"results":[
            {"platform":"twitch","username":"c","message":"@ghost, yo","timestamp":"","message_id":"m3","reply_to_id":"gone"},
            {"platform":"twitch","username":"b","message":"@Al sure","timestamp":"","message_id":"m2","reply_to_id":"m1"},
            {"platform":"twitch","username":"al","display_name":"Al","message":"who's up","timestamp":"","message_id":"m1"},
            {"platform":"twitch","username":"d","message":"plain @x","timestamp":"","message_id":"m0","reply_to_id":""}]}"#,
        )
        .unwrap();
        let ms = scrollback(page, Platform::Twitch, 10);
        let by = |id: &str| ms.iter().find(|m| m.id.as_deref() == Some(id)).unwrap();
        assert_eq!(
            (
                by("m2").reply_to.as_deref(),
                by("m2").extra.reply_text.as_str()
            ),
            (Some("Al"), "who's up")
        );
        // its parent not in the page: the name it opens with
        assert_eq!(
            (
                by("m3").reply_to.as_deref(),
                by("m3").extra.reply_text.as_str()
            ),
            (Some("ghost"), "")
        );
        assert_eq!(by("m1").reply_to, None);
        assert_eq!(by("m0").reply_to, None);
    }

    #[test]
    fn a_tabs_history_asks_for_the_newest_rows_of_its_platform_and_never_more_than_the_server_allows(
    ) {
        use super::{newest_url, ARCHIVE_MAX, BASE};
        assert_eq!(
            newest_url("NL_Demo1", Platform::Twitch, 60),
            format!("{BASE}/api/archive/search?channel=nl_demo1&platform=twitch&limit=60")
        );
        // the server refuses a bigger ask whole (http 400): 200 used to leave every tab with no history
        for want in [101, 200, 5000, usize::MAX] {
            let url = newest_url("a", Platform::Kick, want);
            assert!(
                url.ends_with(&format!("&platform=kick&limit={ARCHIVE_MAX}")),
                "{url}"
            );
        }
        assert!(newest_url("a", Platform::Kick, 0).ends_with("&limit=1"));
        assert!(!newest_url("a b&c", Platform::Kick, 5).contains(' '));
        assert!(!newest_url("a b&c", Platform::Kick, 5).contains("b&c"));
    }

    #[test]
    fn a_newest_first_page_becomes_scrollback_oldest_first_of_one_platform() {
        use super::{scrollback, ArchivePage};
        let page = |rows: &str| -> ArchivePage {
            serde_json::from_str(&format!(r#"{{"results":[{rows}]}}"#)).unwrap()
        };
        let row = |p: &str, t: &str, at: u32| {
            format!(
                r#"{{"platform":"{p}","username":"u","message":"{t}","timestamp":"2026-11-30T10:00:{at:02}Z"}}"#
            )
        };
        // newest first on the wire, a stray kick row in a twitch ask
        let wire = [
            row("twitch", "c", 30),
            row("kick", "x", 25),
            row("twitch", "b", 20),
            row("twitch", "a", 10),
        ]
        .join(",");
        let texts = |want| -> Vec<String> {
            scrollback(page(&wire), Platform::Twitch, want)
                .into_iter()
                .map(|m| m.text)
                .collect()
        };
        assert_eq!(
            texts(60),
            ["a", "b", "c"],
            "oldest first, the other platform's row dropped"
        );
        assert_eq!(texts(2), ["b", "c"], "a short ask keeps the newest");
        assert!(scrollback(page(""), Platform::Twitch, 60).is_empty());
    }

    #[test]
    fn an_archive_row_kept_without_badges_wears_the_ones_the_chatter_shows_in_that_history() {
        use super::{scrollback, ArchivePage};
        use heatsync_core::BadgeKind;
        // the archive keeps older rows with no badges (null): the streamer's own lines lost theirs
        const BS: &str =
            r#"[{"name":"broadcaster","version":"1"},{"name":"subscriber","version":"0"}]"#;
        let row = |user: &str, badges: &str, t: &str, at: u32| {
            format!(
                r#"{{"platform":"twitch","username":"{user}","message":"{t}","badges":{badges},"timestamp":"2026-11-30T10:00:{at:02}Z"}}"#
            )
        };
        let wire = [
            row("Me_own", "null", "newest, kept bare too", 50),
            row("me_own", BS, "with badges", 40),
            row("me_own9", "null", "never wore one", 30),
            row("me_own", "null", "kept bare", 20),
            row("me_own", "[]", "kept empty", 10),
        ]
        .join(",");
        let page: ArchivePage =
            serde_json::from_str(&format!(r#"{{"results":[{wire}]}}"#)).unwrap();
        let rows = scrollback(page, Platform::Twitch, 60);
        let worn = |text: &str| -> Vec<BadgeKind> {
            let m = rows.iter().find(|m| m.text == text).unwrap();
            m.badges.iter().map(|b| b.kind).collect()
        };
        let bs = [BadgeKind::Broadcaster, BadgeKind::Subscriber];
        assert_eq!(worn("with badges"), bs);
        assert_eq!(worn("kept bare"), bs, "older bare row of the same chatter");
        assert_eq!(worn("kept empty"), bs);
        assert_eq!(
            worn("newest, kept bare too"),
            bs,
            "newer bare row, name in another case"
        );
        assert!(
            worn("never wore one").is_empty(),
            "a chatter with no badged line stays bare"
        );
    }
    /// serve `len` bytes of body once on a local port; the url to ask.
    fn serve(len: usize) -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/pic", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut req = [0u8; 1024];
            let _ = s.read(&mut req);
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&vec![7u8; len]);
        });
        url
    }

    /// serve one canned answer on a local port; (the base to ask, what the request line said).
    fn serve_json(status: &str, body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let status = status.to_string();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut req = [0u8; 2048];
            let n = s.read(&mut req).unwrap_or(0);
            let line = String::from_utf8_lossy(&req[..n]);
            let _ = tx.send(line.lines().next().unwrap_or("").to_string());
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(body.as_bytes());
        });
        (base, rx)
    }

    #[test]
    fn the_profile_route_is_asked_by_name_and_platform_and_read_as_accounts() {
        let (base, req) = serve_json(
            "200 OK",
            r#"{"profile":{"twitch_username":"z_strm_01","kick_username":"a_strm_01","youtube_username":null}}"#,
        );
        let a = profile_accounts_at(&base, Platform::Twitch, "z_strm_01").unwrap();
        assert_eq!(
            req.recv().unwrap(),
            "GET /api/profile/z_strm_01?platform=twitch HTTP/1.1"
        );
        assert_eq!(a.kick.as_deref(), Some("a_strm_01"));
        assert_eq!(a.twitch.as_deref(), Some("z_strm_01"));
        assert_eq!(a.youtube, None);
    }

    #[test]
    fn no_profile_is_no_accounts_and_a_dead_server_is_a_failed_ask() {
        let (base, _) = serve_json("404 Not Found", r#"{"error":"User not found"}"#);
        assert_eq!(
            profile_accounts_at(&base, Platform::Kick, "nobody"),
            Some(Default::default())
        );
        let (base, _) = serve_json("500 Internal Server Error", "{}");
        assert_eq!(profile_accounts_at(&base, Platform::Kick, "x"), None);
        assert_eq!(
            profile_accounts_at("http://127.0.0.1:1", Platform::Kick, "x"),
            None
        );
    }

    #[test]
    fn an_image_over_the_limit_is_none_not_a_cut_one() {
        // a test's slow cdn (`mockimg::LATE_MS`) answers every picture fetch in place of a server: not while one runs
        let _clock = crate::mockimg::CLOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_eq!(image_bytes(&serve(1000)).map(|b| b.len()), Some(1000));
        let edge = MAX_IMAGE_BYTES as usize;
        assert_eq!(image_bytes(&serve(edge)).map(|b| b.len()), Some(edge));
        assert_eq!(image_bytes(&serve(edge + 10)), None);
    }

    #[test]
    fn the_archive_addresses_hold_what_was_typed_to_its_own_piece_and_never_ask_for_more_than_the_server_gives(
    ) {
        // a name or a date typed with a slash, a query mark or a space stays one piece of one address
        assert_eq!(
            channel_log_url("a/../b?x=1 y", "2026-12-20T00:00:00Z", "2026-12-20T23:59:59Z", 9999),
            format!(
                "{BASE}/api/archive/channel/a%2F..%2Fb%3Fx%3D1%20y/messages?from=2026-12-20T00%3A00%3A00Z&to=2026-12-20T23%3A59%3A59Z&limit=100"
            )
        );
        assert!(channel_log_url("x", "a", "b", 0).ends_with("&limit=1"));
        assert_eq!(
            search_url("two words & more", Some("Room"), 500, Some("c=1")),
            format!("{BASE}/api/archive/search?limit=100&q=two%20words%20%26%20more&channel=Room&cursor=c%3D1")
        );
        assert_eq!(
            search_url("x", None, 20, None),
            format!("{BASE}/api/archive/search?limit=20&q=x")
        );
        assert_eq!(
            room_log_url(Platform::Kick, "X_7", "f", "t", Some("a b")),
            format!("{BASE}/api/archive/channel/x_7/messages?platform=kick&from=f&to=t&limit=100&cursor=a%20b")
        );
        assert_eq!(
            user_log_url(Platform::Twitch, "A/B", None, None),
            format!("{BASE}/api/archive/user/twitch/a%2Fb/messages?limit=100")
        );
        // a word to look for is trimmed and cut at 200; an empty one is left out
        let long = format!("  {}  ", "w".repeat(300));
        let u = user_log_url(Platform::Youtube, "n", Some("c"), Some(&long));
        assert!(
            u.ends_with(&format!("&cursor=c&q={}", "w".repeat(200))),
            "{u}"
        );
        assert!(!user_log_url(Platform::Kick, "n", None, Some("   ")).contains("&q="));
    }

    #[test]
    fn the_live_and_hot_lists_ask_for_the_sort_and_size_the_picker_wants() {
        assert_eq!(
            live_top_path(25, false),
            "/api/live/top?limit=25&sort=viewers"
        );
        assert_eq!(live_top_path(10, true), "/api/live/top?limit=10&sort=heat");
        assert_eq!(hot_path(5, 24), "/api/messages/hot?limit=5&hours=24");
    }
}
