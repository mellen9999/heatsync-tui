//! the live state of the youtube tabs named by handle or channel id (not by video).
//! the server answers each subscribe with a `youtube:status`: connected (and which
//! video the name resolved to), not live, chat off, ended. this keeps the last answer
//! per tab and does the three things that need it:
//!   - a status line shows once per spell (a handle that is offline says so once, however often the
//!     socket comes back; after its stream was up it says so again);
//!   - a tab that is not live is asked again now and then, so it lights up by itself
//!     when its next stream starts (and after one ends);
//!   - a send or a leave names the video the handle is showing right now.
//!
//! a tab named by a video id needs none of it and is never tracked.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use heatsync_core::ytname::{kind, Kind};

/// how long a tab that is not live waits before the server is asked again. the server
/// allows 5 subscribes a minute a socket; this stays far under.
const RETRY: Duration = Duration::from_secs(90);
/// after this many asks that found nothing, a tab is asked about this rarely.
const GIVE_UP_AFTER: u32 = 10;
const SLOW: Duration = Duration::from_secs(300);
/// at most one re-ask across all tabs this often (the server allows 5 a minute a socket,
/// and a typed join or a reconnect shares that).
const GAP: Duration = Duration::from_secs(20);
/// tabs tracked at most.
const MAX: usize = 64;
/// statuses remembered per tab (the server has fewer).
const MAX_SAID: usize = 8;

struct Slot {
    status: String,
    /// the statuses already said since the stream was last up.
    said: Vec<String>,
    video: Option<String>,
    at: Instant,
    /// asks since it was last live that found nothing.
    misses: u32,
}

#[derive(Default)]
pub(crate) struct YtLive {
    by: HashMap<String, Slot>,
    last_ask: Option<Instant>,
}

fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn waiting(status: &str) -> bool {
    matches!(
        status,
        "not-live" | "ended" | "chat-off" | "error" | "no-slot"
    )
}

impl YtLive {
    /// the socket is new: no tab has a video until the server answers for it again.
    pub(crate) fn reconnect(&mut self) {
        for s in self.by.values_mut() {
            s.video = None;
        }
    }

    /// a status arrived for the tab `name`. true = it is news, so its line is shown.
    /// a status with no line (`no-slot`) is remembered all the same, for the retry.
    pub(crate) fn note(&mut self, name: &str, video: &str, status: &str, now: Instant) -> bool {
        if kind(name) == Kind::Video {
            return true;
        }
        let k = key(name);
        if !self.by.contains_key(&k) && self.by.len() >= MAX {
            return true;
        }
        // an upcoming broadcast's waiting room is a chat the tab is in: a send or a leave names its video
        let video = (!video.is_empty() && matches!(status, "connected" | "upcoming"))
            .then(|| video.to_string());
        let (mut said, misses, was) = match self.by.remove(&k) {
            Some(s) => (s.said, s.misses, Some(s.status)),
            None => (Vec::new(), 0, None),
        };
        let news = if status == "connected" {
            said.clear();
            was.as_deref() != Some(status)
        } else {
            let new = !said.iter().any(|s| s == status);
            if new {
                // a waiting room is a stream that came up: what was said before it may be said again
                if status == "upcoming" {
                    said.clear();
                }
                if said.len() < MAX_SAID {
                    said.push(status.to_string());
                }
            }
            new
        };
        let misses = if video.is_some() { 0 } else { misses };
        self.by.insert(
            k,
            Slot {
                status: status.to_string(),
                said,
                video,
                at: now,
                misses,
            },
        );
        news
    }

    /// the video this tab is showing now. a video-id tab is its own.
    pub(crate) fn video<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        if kind(name) == Kind::Video {
            return Some(name);
        }
        self.by.get(&key(name))?.video.as_deref()
    }

    /// a tab was left: forget it, and say which video to stop (none = nothing to stop).
    pub(crate) fn leave(&mut self, name: &str) -> Option<String> {
        if kind(name) == Kind::Video {
            return Some(name.to_string());
        }
        self.by.remove(&key(name))?.video
    }

    /// the one tab to ask again now, among those open (names as typed), if any. a tab is
    /// asked every [`RETRY`], every [`SLOW`] once ten asks found nothing; never two within
    /// [`GAP`] across tabs; a closed tab is never asked.
    pub(crate) fn due(&mut self, open: &[&str], now: Instant) -> Option<String> {
        if self.last_ask.is_some_and(|t| now.duration_since(t) < GAP) {
            return None;
        }
        for name in open {
            if let Some(s) = self.by.get_mut(&key(name)) {
                let wait = if s.misses >= GIVE_UP_AFTER {
                    SLOW
                } else {
                    RETRY
                };
                if waiting(&s.status) && now.duration_since(s.at) >= wait {
                    s.at = now;
                    s.misses += 1;
                    self.last_ask = Some(now);
                    return Some((*name).to_string());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
