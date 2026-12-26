//! a sender's picks, told to the room while their line is on its way (`chat:refs`, `emote:broadcast`):
//! the line draws the picture they picked over the room's emote of the same word, as any pick does.
//! the frame comes down heatsync's socket and the line down the platform's, and neither waits for the
//! other, so each is kept for the other (bounded, memory only) and a line already drawn is changed.
//! `chat:refs` names the line by its message id; `emote:broadcast` names no line, only who said the word,
//! and is one send's worth: the first line of theirs that names the word takes it.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{Channel, Platform};

use crate::app::App;
use crate::ticketread::with;

/// lines whose picks came before the line did.
const HELD: usize = 300;
/// senders with a word waiting, and words waiting per sender.
const SENDERS: usize = 500;
const PER_SENDER: usize = 20;
/// how long a sender's word waits for its line.
const WAIT: Duration = Duration::from_secs(90);
/// a word told for a line already on screen reaches back this far.
const LATE_MS: u64 = 15_000;
/// picks told ahead of a line wait this long for it, and this many are held at once.
const AHEAD_WAIT: Duration = Duration::from_secs(30);
const AHEAD: usize = 200;

#[derive(Default)]
pub(crate) struct LivePicks {
    by_line: HashMap<String, Arc<[Emote]>>,
    /// the order `by_line` was filled in, oldest first.
    order: VecDeque<String>,
    /// lowercase login → words waiting for their sender's next line.
    waiting: HashMap<String, Vec<(Instant, Emote)>>,
    /// picks told ahead of a line by its sender's login and the hash of its exact text: platform/room:user:hash.
    ahead: HashMap<String, (Instant, Arc<[Emote]>)>,
    /// the order `ahead` was filled in, oldest first.
    ahead_order: VecDeque<String>,
}

fn key(platform: Platform, room: &str, id: &str) -> String {
    format!("{}/{}:{id}", platform.id(), room.to_ascii_lowercase())
}

fn ahead_key(platform: Platform, room: &str, user: &str, th: &str) -> String {
    format!(
        "{}/{}:{}:{th}",
        platform.id(),
        room.to_ascii_lowercase(),
        user.to_ascii_lowercase()
    )
}

/// `text` holds `word` as a whole word, exact case.
fn names(text: &str, word: &str) -> bool {
    text.split(' ').any(|w| w == word)
}

impl LivePicks {
    #[cfg(test)]
    pub(crate) fn lines(&self) -> usize {
        self.by_line.len()
    }

    fn note(&mut self, platform: Platform, room: &str, id: &str, picks: Vec<Emote>) {
        let k = key(platform, room, id);
        if self.by_line.insert(k.clone(), picks.into()).is_some() {
            self.order.retain(|o| *o != k);
        }
        self.order.push_back(k);
        while self.order.len() > HELD {
            if let Some(old) = self.order.pop_front() {
                self.by_line.remove(&old);
            }
        }
    }

    /// a pick told ahead of its line: kept for it (30s, bounded), the newest telling of a line replacing the old.
    fn note_ahead(&mut self, k: String, picks: Vec<Emote>, now: Instant) {
        if self.ahead.insert(k.clone(), (now, picks.into())).is_some() {
            self.ahead_order.retain(|o| *o != k);
        }
        self.ahead_order.push_back(k);
        while self.ahead_order.len() > AHEAD {
            if let Some(old) = self.ahead_order.pop_front() {
                self.ahead.remove(&old);
            }
        }
    }

    /// the picks told ahead for this very line (room, sender, exact words), or none.
    fn ahead_for(
        &self,
        platform: Platform,
        room: &str,
        user: &str,
        text: &str,
        now: Instant,
    ) -> Option<&Arc<[Emote]>> {
        if self.ahead.is_empty() {
            return None;
        }
        heatsync_core::proto::pending_keys_of(text)
            .iter()
            .find_map(|th| self.ahead.get(&ahead_key(platform, room, user, th)))
            .filter(|(t, _)| now.duration_since(*t) < AHEAD_WAIT)
            .map(|(_, p)| p)
    }

    fn hold(&mut self, login: &str, pick: Emote, now: Instant) {
        if self.waiting.len() >= SENDERS && !self.waiting.contains_key(login) {
            self.waiting
                .retain(|_, v| v.iter().any(|(t, _)| now.duration_since(*t) < WAIT));
            if self.waiting.len() >= SENDERS {
                let oldest = self
                    .waiting
                    .iter()
                    .min_by_key(|(_, v)| v.iter().map(|(t, _)| *t).max())
                    .map(|(k, _)| k.clone());
                if let Some(k) = oldest {
                    self.waiting.remove(&k);
                }
            }
        }
        let held = self.waiting.entry(login.to_string()).or_default();
        held.retain(|(t, _)| now.duration_since(*t) < WAIT);
        if held.len() >= PER_SENDER {
            held.remove(0);
        }
        held.push((now, pick));
    }

    /// the words waiting for a line `login` just said: one per word the line names, each taken once. a
    /// word the line does not hold stays waiting.
    fn take(&mut self, login: &str, text: &str, now: Instant) -> Vec<Emote> {
        let Some(held) = self.waiting.get_mut(login) else {
            return Vec::new();
        };
        held.retain(|(t, _)| now.duration_since(*t) < WAIT);
        let mut out: Vec<Emote> = Vec::new();
        let mut i = 0;
        while i < held.len() {
            let name = held[i].1.name.as_str();
            if out.iter().all(|p| p.name != name) && names(text, name) {
                out.push(held.remove(i).1);
            } else {
                i += 1;
            }
        }
        if held.is_empty() {
            self.waiting.remove(login);
        }
        out
    }

    /// a line about to be drawn: its refs plus what was told for it before it came.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn born(
        &mut self,
        platform: Platform,
        room: &str,
        id: Option<&str>,
        user: &str,
        text: &str,
        refs: Option<Arc<EmoteSet>>,
        now: Instant,
    ) -> Option<Arc<EmoteSet>> {
        let mut refs = refs;
        if let Some(p) = id
            .filter(|_| !self.by_line.is_empty())
            .and_then(|id| self.by_line.get(&key(platform, room, id)))
        {
            refs = with(refs, p);
        }
        if let Some(p) = self.ahead_for(platform, room, user, text, now) {
            refs = with(refs, p);
        }
        if !self.waiting.is_empty() {
            let said = self.take(&user.to_ascii_lowercase(), text, now);
            refs = with(refs, &said);
        }
        refs
    }
}

/// the rooms' tabs that hold `platform`'s `room`: is there one?
fn held(channels: &[Channel], platform: Platform, room: &str) -> bool {
    channels.iter().any(|c| c.matches(platform, room))
}

/// `chat:refs`: these are the picks line `id` of `room` was sent with. kept for the line if it is not
/// drawn yet, put on it if it is. only for a room a tab here holds.
pub(crate) fn refs(app: &mut App, platform: Platform, room: &str, id: &str, picks: Vec<Emote>) {
    if !held(&app.channels, platform, room) {
        return;
    }
    for ch in app
        .channels
        .iter_mut()
        .filter(|c| c.matches(platform, room))
    {
        for m in ch
            .messages
            .iter_mut()
            .filter(|m| m.platform == platform && m.id.as_deref() == Some(id))
        {
            m.emotes = with(m.emotes.take(), &picks);
        }
    }
    app.livepicks.note(platform, room, id, picks);
}

/// `chat:refs` with no message id: the picks of the exact words `th` hashes, which `user` is sending to `room` now.
/// kept for the line if it is not drawn yet; on it, once, if it is. only for a room a tab here holds.
pub(crate) fn pending(
    app: &mut App,
    platform: Platform,
    room: &str,
    user: &str,
    th: &str,
    picks: Vec<Emote>,
) {
    if !held(&app.channels, platform, room) {
        return;
    }
    let since =
        (crate::clock::now_ms().unsigned_abs()).saturating_sub(AHEAD_WAIT.as_millis() as u64);
    for ch in app
        .channels
        .iter_mut()
        .filter(|c| c.matches(platform, room))
    {
        for m in ch.messages.iter_mut().rev().take(60) {
            let at = match m.extra.said_ms {
                0 => m.extra.ts.saturating_mul(1000),
                ms => ms,
            };
            if at >= since
                && m.platform == platform
                && m.note.is_none()
                && m.user.eq_ignore_ascii_case(user)
                && heatsync_core::proto::pending_keys_of(&m.text)
                    .iter()
                    .any(|k| k == th)
            {
                m.emotes = with(m.emotes.take(), &picks);
                break;
            }
        }
    }
    app.livepicks
        .note_ahead(ahead_key(platform, room, user, th), picks, Instant::now());
}

/// `emote:broadcast`: `login` said this word as this picture. it goes on their lines of the last moments
/// that hold the word, else waits for their next one. never for your own (those wear their picks already).
pub(crate) fn sender(app: &mut App, login: &str, pick: Emote) {
    if app.me.iter().any(|m| m.eq_ignore_ascii_case(login)) {
        return;
    }
    let since = (crate::clock::now_ms().unsigned_abs()).saturating_sub(LATE_MS);
    let mut hit = false;
    for ch in app.channels.iter_mut() {
        for m in ch.messages.iter_mut().rev().take(60) {
            let at = match m.extra.said_ms {
                0 => m.extra.ts.saturating_mul(1000),
                ms => ms,
            };
            if at >= since
                && m.note.is_none()
                && m.user.eq_ignore_ascii_case(login)
                && names(&m.text, &pick.name)
            {
                m.emotes = with(m.emotes.take(), std::slice::from_ref(&pick));
                hit = true;
            }
        }
    }
    if !hit {
        app.livepicks.hold(login, pick, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::{msg_ref, RefKind};

    fn pick(name: &str, id: &str) -> Emote {
        let mut e = msg_ref(
            name,
            &format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "7tv",
            false,
        )
        .unwrap();
        e.kind = RefKind::Pick;
        e
    }

    fn has(refs: &Option<Arc<EmoteSet>>, name: &str) -> bool {
        refs.as_deref().is_some_and(|r| r.get(name).is_some())
    }

    #[test]
    fn a_line_born_after_its_picks_carries_them_and_one_born_without_does_not() {
        let mut l = LivePicks::default();
        let now = Instant::now();
        l.note(Platform::Twitch, "X_7", "m1", vec![pick("Pog", "a")]);
        let with_id = |l: &mut LivePicks, room: &str, id: &str| {
            l.born(Platform::Twitch, room, Some(id), "amy", "hi Pog", None, now)
        };
        assert!(
            has(&with_id(&mut l, "x_7", "m1"), "Pog"),
            "the room's case is not the key"
        );
        assert!(!has(&with_id(&mut l, "x_7", "m2"), "Pog"), "another line");
        assert!(!has(&with_id(&mut l, "ex_p5", "m1"), "Pog"), "another room");
        assert!(!has(
            &l.born(Platform::Kick, "x_7", Some("m1"), "amy", "Pog", None, now),
            "Pog"
        ));
        assert!(!has(
            &l.born(Platform::Twitch, "x_7", None, "amy", "Pog", None, now),
            "Pog"
        ));
    }

    #[test]
    fn the_lines_held_are_bounded_and_the_oldest_is_forgotten() {
        let mut l = LivePicks::default();
        for i in 0..HELD + 5 {
            l.note(
                Platform::Twitch,
                "x_7",
                &format!("m{i}"),
                vec![pick("Pog", "a")],
            );
        }
        assert_eq!(l.by_line.len(), HELD);
        let now = Instant::now();
        assert!(!has(
            &l.born(Platform::Twitch, "x_7", Some("m0"), "a", "Pog", None, now),
            "Pog"
        ));
        let last = format!("m{}", HELD + 4);
        assert!(has(
            &l.born(Platform::Twitch, "x_7", Some(&last), "a", "Pog", None, now),
            "Pog"
        ));
    }

    #[test]
    fn a_senders_word_waits_for_the_line_that_names_it_and_is_taken_once() {
        let mut l = LivePicks::default();
        let t = Instant::now();
        l.hold("bob", pick("KEKW", "a"), t);
        assert!(
            l.take("bob", "hello there", t).is_empty(),
            "a line without the word leaves it waiting"
        );
        assert!(
            l.take("carol", "KEKW", t).is_empty(),
            "someone else's word is not bob's"
        );
        assert!(
            l.take("bob", "kekw KEKWW", t).is_empty(),
            "a whole word, exact case"
        );
        assert_eq!(l.take("bob", "so KEKW KEKW", t).len(), 1);
        assert!(
            l.take("bob", "KEKW", t).is_empty(),
            "one word told is one send"
        );
        assert!(l.waiting.is_empty());
    }

    #[test]
    fn a_word_that_waits_too_long_expires_and_the_store_is_bounded() {
        let mut l = LivePicks::default();
        let t = Instant::now();
        l.hold("bob", pick("KEKW", "a"), t);
        assert!(l.take("bob", "KEKW", t + WAIT).is_empty());
        for i in 0..SENDERS + 50 {
            l.hold(
                &format!("u{i}"),
                pick("KEKW", "a"),
                t + Duration::from_millis(i as u64),
            );
        }
        assert!(l.waiting.len() <= SENDERS);
        assert!(
            l.waiting.contains_key(&format!("u{}", SENDERS + 49)),
            "the newest is kept"
        );
        for i in 0..PER_SENDER + 5 {
            l.hold("flood", pick(&format!("E{i}"), "a"), t);
        }
        assert_eq!(l.waiting["flood"].len(), PER_SENDER);
    }

    #[test]
    fn a_senders_word_in_the_line_that_comes_is_a_pick_and_never_replaces_the_lines_own() {
        let mut l = LivePicks::default();
        let t = Instant::now();
        l.hold("bob", pick("KEKW", "told"), t);
        let own = Arc::new(heatsync_core::emote::ref_set(&[pick("KEKW", "own")]));
        let got = l.born(Platform::Twitch, "x_7", None, "Bob", "KEKW", Some(own), t);
        let e = got.as_deref().unwrap().get("KEKW").unwrap();
        assert!(e.url.contains("own"), "what the line itself carries stays");
    }

    #[test]
    fn a_pick_told_ahead_is_kept_for_the_exact_line_of_its_sender_and_for_30_seconds() {
        let mut l = LivePicks::default();
        let t = Instant::now();
        let th = heatsync_core::proto::pending_text_key("hi Pog");
        l.note_ahead(
            ahead_key(Platform::Twitch, "X_7", "Amy", &th),
            vec![pick("Pog", "a")],
            t,
        );
        let born = |l: &mut LivePicks, room: &str, user: &str, text: &str, at: Instant| {
            l.born(Platform::Twitch, room, Some("m9"), user, text, None, at)
        };
        assert!(
            has(&born(&mut l, "x_7", "AMY", "hi Pog", t), "Pog"),
            "the first picture is the pick"
        );
        assert!(
            has(&born(&mut l, "x_7", "amy", "@ex_p5 hi Pog", t), "Pog"),
            "a reply is the typed body"
        );
        assert!(
            !has(&born(&mut l, "x_7", "bob", "hi Pog", t), "Pog"),
            "another sender"
        );
        assert!(
            !has(&born(&mut l, "x_7", "amy", "hi Pog!", t), "Pog"),
            "other words"
        );
        assert!(
            !has(&born(&mut l, "ex_p5", "amy", "hi Pog", t), "Pog"),
            "another room"
        );
        assert!(
            !has(&born(&mut l, "x_7", "amy", "hi Pog", t + AHEAD_WAIT), "Pog"),
            "an old pick"
        );
    }

    #[test]
    fn the_picks_told_ahead_are_bounded_and_the_oldest_is_forgotten() {
        let mut l = LivePicks::default();
        let t = Instant::now();
        for i in 0..AHEAD + 5 {
            l.note_ahead(format!("k{i}"), vec![pick("Pog", "a")], t);
        }
        assert_eq!((l.ahead.len(), l.ahead_order.len()), (AHEAD, AHEAD));
        assert!(!l.ahead.contains_key("k0") && l.ahead.contains_key(&format!("k{}", AHEAD + 4)));
    }
}
