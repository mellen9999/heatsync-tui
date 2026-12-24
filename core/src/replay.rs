//! a twitch vod's chat, played against a clock of our own (the site's replay screen). the vod's facts come
//! from heatsync's helix proxy, the lines from its archive in five-minute buckets. this is the pure half:
//! what was typed, what the server said, the clock, and which lines belong on screen. every byte of an
//! answer is hostile.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;

use crate::i18n::trf;
use crate::{emote, iso, proto, sanitize, Extra, Message, Note, NoteKind, Platform, Tag, TagKind};

pub const BUCKET_MS: i64 = 5 * 60_000;
/// lines shown at once after a jump.
pub const CATCH_UP: usize = 50;
pub const SPEEDS: [f64; 4] = [0.5, 1.0, 2.0, 4.0];
const PREFETCH_MS: i64 = 90_000;
const KEEP: usize = 6;
/// how many buckets back a jump looks for its lines.
const LOOKBACK: usize = 3;
const RETRY_MS: [i64; 3] = [3_000, 8_000, 20_000];
const MAX_LINES: usize = 6000;
const MAX_EVENTS: usize = 500;
const MAX_TEXT: usize = 2000;
const MAX_NAME: usize = 100;
const MAX_DURATION_S: i64 = 7 * 24 * 3600;

/// `h:mm:ss`, `m:ss`, bare seconds, or twitch's own `1h2m3s`, as seconds.
pub fn offset(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() || s.len() > 16 {
        return None;
    }
    let num = |p: &str| {
        (!p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse::<i64>().ok())?
    };
    if s.ends_with(['h', 'm', 's']) {
        let (mut total, mut from, mut last) = (0, 0, i64::MAX);
        for (i, c) in s.char_indices().filter(|(_, c)| !c.is_ascii_digit()) {
            let unit = match c {
                'h' => 3600,
                'm' => 60,
                's' => 1,
                _ => return None,
            };
            if unit >= last {
                return None;
            }
            total += num(&s[from..i])? * unit;
            (from, last) = (i + 1, unit);
        }
        return (from == s.len()).then_some(total);
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.iter().try_fold(0, |a, p| Some(a * 60 + num(p)?))
}

pub fn clock_text(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `123456`, `v123456` or a twitch.tv/videos link: the vod's id, and where the link's `?t=` starts.
pub fn vod_ref(text: &str) -> Option<(String, Option<i64>)> {
    let text = text.trim();
    let id = |s: &str| {
        (!s.is_empty() && s.len() <= 15 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.to_string())
    };
    if let Some(v) = id(text.strip_prefix('v').unwrap_or(text)) {
        return Some((v, None));
    }
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let rest = rest
        .strip_prefix("www.")
        .or_else(|| rest.strip_prefix("m."))
        .unwrap_or(rest);
    let rest = rest.strip_prefix("twitch.tv/videos/")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let query = rest
        .split_once('?')
        .map_or("", |(_, q)| q.split('#').next().unwrap_or(""));
    let at = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("t="))
        .and_then(offset);
    Some((id(&rest[..end])?, at))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vod {
    pub id: String,
    pub channel: String,
    /// unix ms of the video's first frame.
    pub start: i64,
    pub duration: i64,
    /// a past broadcast: highlights and uploads have no chat of their own.
    pub broadcast: bool,
}

pub fn parse_vod(v: &Value, id: &str) -> Option<Vod> {
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let channel = s("channel_login")
        .or_else(|| s("channel"))?
        .to_ascii_lowercase();
    let plain = (1..=25).contains(&channel.len())
        && channel
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let start = s("created_at")
        .or_else(|| s("started_at"))
        .and_then(iso::parse)
        .filter(|t| *t > 0)?;
    let secs = v.get("duration_seconds").and_then(Value::as_i64);
    Some(Vod {
        id: id.to_string(),
        channel: plain.then_some(channel)?,
        start: start * 1000,
        duration: secs.unwrap_or(0).clamp(0, MAX_DURATION_S) * 1000,
        broadcast: !matches!(s("type"), Some("highlight" | "upload")),
    })
}

pub fn bucket_start(ms: i64) -> i64 {
    ms.div_euclid(BUCKET_MS) * BUCKET_MS
}

/// `/api/replay/twitch/<channel>/<2026-12-22T15:40Z>`
pub fn bucket_path(channel: &str, bucket: i64) -> String {
    let at = iso::format(bucket);
    format!("/api/replay/twitch/{channel}/{}Z", &at[..16])
}

/// a line and when it was said (unix ms).
#[derive(Clone, Debug)]
pub struct Said {
    pub t: i64,
    pub msg: Message,
}

#[derive(Clone, Debug, Default)]
pub struct Bucket {
    /// oldest first.
    pub lines: Vec<Said>,
    /// the archive kept something of this channel that day.
    pub saved: bool,
}

fn text(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn short(s: &str, max: usize) -> String {
    sanitize::clean(&s.chars().take(max).collect::<String>())
}

fn row(user: String, body: String, note: Option<Note>, at: String) -> Message {
    Message {
        platform: Platform::Twitch,
        user,
        text: body,
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note,
        extra: Extra::default(),
        emotes: None,
        tags: vec![Tag {
            text: at,
            kind: TagKind::Origin,
        }],
        heat: 0.0,
        uid: None,
    }
}

/// one wire line: `[t_ms, user, display, color, badges, text, emote_refs, reply_to, flags, id]`.
fn line(r: &Value, channel: &str, start: i64) -> Option<Said> {
    let r = r.as_array()?;
    let t = r.first()?.as_i64().filter(|t| *t > 0)?;
    let login = text(r.get(1))?;
    let raw = text(r.get(5))?;
    let (raw, action) = match raw.strip_prefix("\u{1}ACTION ") {
        Some(b) => (b.trim_end_matches('\u{1}'), true),
        None => (raw, false),
    };
    let body = crate::dupe::strip(&short(raw, MAX_TEXT)).to_string();
    let name = short(text(r.get(2)).unwrap_or(login), MAX_NAME);
    let mut m = row(name, body, None, clock_text(t - start));
    m.color = text(r.get(3))
        .and_then(proto::hex_color)
        .map(str::to_string);
    m.badges = proto::badges_from(r.get(4));
    m.id = text(r.get(9))
        .filter(|i| i.len() <= 128)
        .map(str::to_string);
    let refs = proto::archive_refs(r.get(6));
    m.emotes = (!refs.is_empty()).then(|| Arc::new(emote::ref_set(&refs)));
    // the archive's bits (server lib/archive-flags.ts): first line, highlighted, redeemed
    let bits = r.get(8).and_then(Value::as_u64).unwrap_or(0);
    m.extra.first = bits & 1 != 0;
    m.extra.highlight = bits & 6 != 0;
    m.extra.action = action;
    m.extra.channel = channel.to_string();
    Some(Said { t, msg: m })
}

/// one wire event: `[t_ms, kind, actor, shown, text, message, amount]`.
fn event(e: &Value, start: i64) -> Option<Said> {
    let e = e.as_array()?;
    let t = e.first()?.as_i64().filter(|t| *t > 0)?;
    let shown = short(
        text(e.get(3)).or_else(|| text(e.get(2))).unwrap_or(""),
        MAX_NAME,
    );
    let words = short(text(e.get(4))?, MAX_TEXT);
    let (kind, mut said) = match text(e.get(1))? {
        "redeem" => {
            let cost = e
                .get(6)
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .map(|n| format!(" ({n})"))
                .unwrap_or_default();
            let said = trf("replay.redeem", &[("name", &shown), ("what", &words)]);
            (NoteKind::Redeem, format!("{said}{cost}"))
        }
        "raid" => (NoteKind::Raid, words),
        "announcement" => (NoteKind::Notice, words),
        "kicks" => (NoteKind::Cheer, words),
        "milestone" => (NoteKind::Milestone, words),
        _ => (NoteKind::Sub, words),
    };
    if let Some(extra) = text(e.get(5)) {
        said.push_str(" — ");
        said.push_str(&short(extra, MAX_TEXT));
    }
    let note = Note { kind, what: said };
    Some(Said {
        t,
        msg: row(
            String::new(),
            String::new(),
            Some(note),
            clock_text(t - start),
        ),
    })
}

/// `None` = the archive could not be read just now: asked again, never taken as "no chat".
pub fn parse_bucket(v: &Value, channel: &str, start: i64) -> Option<Bucket> {
    if v.get("v").and_then(Value::as_u64) != Some(1)
        || v.get("unavailable").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let mut lines: Vec<Said> = v
        .get("lines")?
        .as_array()?
        .iter()
        .take(MAX_LINES)
        .filter_map(|r| line(r, channel, start))
        .collect();
    let events = v
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    lines.extend(events.take(MAX_EVENTS).filter_map(|e| event(e, start)));
    lines.sort_by_key(|s| s.t);
    let saved = v
        .get("saved")
        .and_then(|s| s.get("day"))
        .and_then(Value::as_bool)
        == Some(true);
    Some(Bucket { lines, saved })
}

/// what a tick asks of the app.
#[derive(Debug, Default)]
pub struct Step {
    pub ask: Vec<i64>,
    /// the view is cleared first: a jump.
    pub reset: bool,
    pub lines: Vec<Message>,
}

/// why the part under the clock shows nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Loading,
    Unread,
    NotSaved,
}

#[derive(Clone, Debug)]
pub struct Replay {
    pub vod: Vod,
    /// ms into the video, true at `at` while playing.
    pos: i64,
    at: Option<i64>,
    speed: usize,
    /// the wall ms drawn up to; `None` = draw from scratch.
    cursor: Option<i64>,
    loaded: BTreeMap<i64, Bucket>,
    asked: Vec<i64>,
    failed: BTreeMap<i64, (usize, i64)>,
    /// the gap the status line last said.
    pub said: Option<Gap>,
}

impl Replay {
    pub fn new(vod: Vod, at_s: i64, now: i64) -> Self {
        let pos = at_s.saturating_mul(1000).clamp(0, vod.duration.max(0));
        Replay {
            vod,
            pos,
            at: Some(now),
            speed: 1,
            cursor: None,
            loaded: BTreeMap::new(),
            asked: Vec::new(),
            failed: BTreeMap::new(),
            said: None,
        }
    }

    pub fn playing(&self) -> bool {
        self.at.is_some()
    }

    pub fn rate(&self) -> f64 {
        SPEEDS[self.speed]
    }

    pub fn pos(&self, now: i64) -> i64 {
        let run = self
            .at
            .map_or(0, |a| ((now - a).max(0) as f64 * self.rate()) as i64);
        (self.pos + run).min(self.vod.duration)
    }

    fn settle(&mut self, now: i64) {
        self.pos = self.pos(now);
        if self.at.is_some() {
            self.at = Some(now);
        }
    }

    pub fn toggle(&mut self, now: i64) {
        self.settle(now);
        self.at = match self.at {
            Some(_) => None,
            None => {
                // play at the end starts over
                if self.pos >= self.vod.duration {
                    self.pos = 0;
                    self.cursor = None;
                }
                Some(now)
            }
        };
    }

    pub fn seek_to(&mut self, ms: i64, now: i64) {
        self.settle(now);
        self.pos = ms.clamp(0, self.vod.duration);
        self.cursor = None;
    }

    pub fn seek_by(&mut self, ms: i64, now: i64) {
        let to = self.pos(now).saturating_add(ms);
        self.seek_to(to, now);
    }

    pub fn speed_by(&mut self, by: i32, now: i64) {
        self.settle(now);
        self.speed = (self.speed as i32 + by).clamp(0, SPEEDS.len() as i32 - 1) as usize;
    }

    pub fn landed(&mut self, bucket: i64, got: Option<Bucket>, now: i64) {
        self.asked.retain(|b| *b != bucket);
        match got {
            Some(b) => {
                self.failed.remove(&bucket);
                self.loaded.insert(bucket, b);
                let here = bucket_start(self.vod.start + self.pos(now));
                while self.loaded.len() > KEEP {
                    let far = self.loaded.keys().copied().max_by_key(|k| (k - here).abs());
                    far.and_then(|k| self.loaded.remove(&k));
                }
            }
            None => {
                let n = self.failed.get(&bucket).map_or(0, |f| f.0);
                let wait = RETRY_MS[n.min(RETRY_MS.len() - 1)];
                self.failed.insert(bucket, (n + 1, now + wait));
            }
        }
    }

    pub fn gap(&self, now: i64) -> Option<Gap> {
        let b = bucket_start(self.vod.start + self.pos(now));
        match self.loaded.get(&b) {
            Some(k) if !k.saved => Some(Gap::NotSaved),
            Some(_) => None,
            None if self.failed.contains_key(&b) => Some(Gap::Unread),
            None => Some(Gap::Loading),
        }
    }

    fn want(&mut self, bucket: i64, now: i64, out: &mut Vec<i64>) {
        let waits = self.failed.get(&bucket).is_some_and(|f| now < f.1);
        if !self.loaded.contains_key(&bucket) && !self.asked.contains(&bucket) && !waits {
            self.asked.push(bucket);
            out.push(bucket);
        }
    }

    /// the last lines at or before `wall`; `Err` = the earlier bucket to read first.
    fn before(&self, wall: i64) -> Result<Vec<Message>, i64> {
        let mut out: Vec<&Said> = Vec::new();
        let mut b = bucket_start(wall);
        for _ in 0..LOOKBACK {
            let Some(k) = self.loaded.get(&b) else {
                if self.failed.contains_key(&b) {
                    break;
                }
                return Err(b);
            };
            let room = CATCH_UP - out.len();
            out.extend(k.lines.iter().rev().filter(|s| s.t <= wall).take(room));
            b -= BUCKET_MS;
            if out.len() >= CATCH_UP || b + BUCKET_MS <= self.vod.start {
                break;
            }
        }
        Ok(out.into_iter().rev().map(|s| s.msg.clone()).collect())
    }

    pub fn tick(&mut self, now: i64) -> Step {
        let mut step = Step::default();
        let pos = self.pos(now);
        if self.at.is_some() && pos >= self.vod.duration {
            (self.pos, self.at) = (pos, None);
        }
        let wall = self.vod.start + pos;
        let here = bucket_start(wall);
        self.want(here, now, &mut step.ask);
        if here + BUCKET_MS - wall < PREFETCH_MS
            && here + BUCKET_MS < self.vod.start + self.vod.duration
        {
            self.want(here + BUCKET_MS, now, &mut step.ask);
        }
        // a move past two buckets is a jump, whoever made it (a slept laptop)
        match self
            .cursor
            .filter(|c| *c <= wall && wall - c <= 2 * BUCKET_MS)
        {
            None => {
                if self.loaded.contains_key(&here) {
                    match self.before(wall) {
                        Ok(lines) => {
                            self.cursor = Some(wall);
                            step.reset = true;
                            step.lines = lines;
                        }
                        Err(b) => self.want(b, now, &mut step.ask),
                    }
                }
            }
            Some(from) => {
                // never past a bucket that is not here: its lines would be skipped
                let mut upto = from;
                let mut b = bucket_start(from);
                while b <= wall {
                    let Some(k) = self.loaded.get(&b) else {
                        self.want(b, now, &mut step.ask);
                        break;
                    };
                    upto = wall.min(b + BUCKET_MS - 1);
                    let crossed = k.lines.iter().filter(|s| s.t > from && s.t <= upto);
                    step.lines.extend(crossed.map(|s| s.msg.clone()));
                    b += BUCKET_MS;
                }
                self.cursor = Some(upto.max(from));
            }
        }
        step
    }
}

#[cfg(test)]
mod tests;
