//! the live mark on a tab (the extension's and the desktop app's live dot): heatsync's public live-status
//! for the open twitch and kick channels, asked every 90s and a moment after the open set changes, on its
//! own thread; a go-live or sign-off from the socket moves it at once. a youtube tab is live while its
//! feed says `connected` (the socket's word, never a line: a replayed backlog is not a stream), off when it
//! says ended, not live or chat off. a failed answer keeps the marks it had. the ask names only the channels already open here, to the address the `o` picker already asks;
//! no login is needed or sent.

use crate::picker::Live as Names;
use heatsync_core::livedots::{askable, Live};
use heatsync_core::{Channel, Platform, TabKind};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(90);
/// the open set changed (a tab opened): ask this soon after the last ask, not sooner.
const SOON: Duration = Duration::from_secs(2);
/// the most names of a platform one round asks about (the picker's own cap).
const MAX: usize = 100;

/// what one round asked, and what it learned (None = nothing could be learned).
type Answer = (Names, Option<Names>);

pub(crate) struct LiveTabs {
    live: Live,
    /// the names the last round asked about, and when.
    asked: Option<(Instant, Names)>,
    inflight: bool,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    /// `--mock`: nothing is asked.
    mock: bool,
    /// the youtube feeds (lowercase) the socket said are off the air (not live, ended): their chip is struck. a feed
    /// that has not answered, or is connected or waiting in its room, is not in it.
    off_air: std::collections::HashSet<String>,
}

impl Default for LiveTabs {
    fn default() -> Self {
        let (tx, rx) = channel();
        LiveTabs {
            live: Live::default(),
            asked: None,
            inflight: false,
            tx,
            rx,
            mock: false,
            off_air: Default::default(),
        }
    }
}

/// the twitch and kick names open in any channel tab (a merged tab's legs too), lowercase, once each.
fn open(channels: &[Channel]) -> Names {
    let mut out: Names = Default::default();
    for (p, n) in channels
        .iter()
        .filter(|c| c.kind == TabKind::Channel)
        .flat_map(Channel::subs)
    {
        let n = n.to_lowercase();
        let into = match p {
            Platform::Twitch => &mut out.0,
            Platform::Kick => &mut out.1,
            Platform::Youtube => continue,
        };
        if askable(p, &n) && !into.contains(&n) && into.len() < MAX {
            into.push(n);
        }
    }
    out.0.sort();
    out.1.sort();
    out
}

/// the youtube names open in any channel tab, lowercase: what a feed's `connected` may mark.
fn open_yt(channels: &[Channel]) -> Vec<String> {
    channels
        .iter()
        .filter(|c| c.kind == TabKind::Channel)
        .flat_map(Channel::subs)
        .filter(|(p, _)| *p == Platform::Youtube)
        .map(|(_, n)| n.to_lowercase())
        .collect()
}

impl LiveTabs {
    /// `--mock`: these are live, and nothing is asked.
    pub(crate) fn seeded(live: &[(Platform, String)]) -> LiveTabs {
        let mut t = LiveTabs {
            mock: true,
            ..LiveTabs::default()
        };
        for (p, n) in live {
            t.live.set(*p, n, true);
        }
        t
    }

    /// is any of the tab's channels live?
    pub(crate) fn has(&self, ch: &Channel) -> bool {
        ch.kind == TabKind::Channel && ch.subs().any(|(p, n)| self.live.has(p, n))
    }

    /// does the dot say this one channel is live now?
    pub(crate) fn is_on(&self, p: Platform, name: &str) -> bool {
        self.live.has(p, name)
    }

    /// did the socket say this youtube feed is off the air (not live, or its stream ended)?
    pub(crate) fn is_off_air(&self, name: &str) -> bool {
        self.off_air.contains(&name.to_lowercase())
    }

    /// the socket's word on a youtube feed: off the air, or not (a `connected` or `upcoming`).
    pub(crate) fn mark_off_air(&mut self, name: &str, off: bool) -> bool {
        let k = name.to_lowercase();
        if off {
            self.off_air.insert(k)
        } else {
            self.off_air.remove(&k)
        }
    }

    /// the leg of this tab to play: the first one the dot says is live, else the first leg (a stream the dot has
    /// not caught yet is still worth trying). a virtual tab has none.
    pub(crate) fn watch_leg<'a>(&self, ch: &'a Channel) -> Option<(Platform, &'a str)> {
        ch.subs()
            .find(|(p, n)| self.live.has(*p, n))
            .or_else(|| ch.subs().next())
    }

    /// the socket said so: now, not at the next ask. true when a mark moved.
    pub(crate) fn mark(&mut self, p: Platform, name: &str, on: bool) -> bool {
        self.live.set(p, name, on)
    }

    /// land an answer, drop the marks of closed tabs, and ask when one is due. true when a mark moved.
    pub(crate) fn tick(&mut self, channels: &[Channel], at: Instant) -> bool {
        self.tick_with(channels, at, crate::http::live_status)
    }

    fn tick_with(
        &mut self,
        channels: &[Channel],
        at: Instant,
        ask: fn(&[String], &[String]) -> Option<crate::http::LiveStatus>,
    ) -> bool {
        let mut changed = false;
        while let Ok((asked, got)) = self.rx.try_recv() {
            self.inflight = false;
            if let Some((tw, kk)) = got {
                changed |= self.live.answer(Platform::Twitch, &asked.0, &tw);
                changed |= self.live.answer(Platform::Kick, &asked.1, &kk);
            }
        }
        let now = open(channels);
        let yt = open_yt(channels);
        changed |= self.live.keep(|p, n| match p {
            Platform::Twitch => now.0.iter().any(|o| o == n),
            Platform::Kick => now.1.iter().any(|o| o == n),
            Platform::Youtube => yt.iter().any(|o| o == n),
        });
        self.off_air.retain(|n| yt.iter().any(|o| o == n));
        let due = match &self.asked {
            None => true,
            Some((t, names)) => {
                let since = at.saturating_duration_since(*t);
                since >= EVERY || (*names != now && since >= SOON)
            }
        };
        if self.mock || self.inflight || !due || (now.0.is_empty() && now.1.is_empty()) {
            return changed;
        }
        self.inflight = true;
        self.asked = Some((at, now.clone()));
        let before = (
            self.live.names(Platform::Twitch),
            self.live.names(Platform::Kick),
        );
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (got, _) = crate::picker::live_batched(&now.0, &now.1, &before, ask);
            let _ = tx.send((now, got));
        });
        changed
    }
}

#[cfg(test)]
mod tests;
