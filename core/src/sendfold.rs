//! one send is one row. a line posted from any heatsync app lands on every feed it was sent
//! to; here the copies a tab hears (a twitch line, a kick line, a youtube poll line) fold into
//! the one row they stand for, so every viewer sees the line once, whatever order the copies
//! and the server's word about them arrive in. the law is pinned as data by the site's
//! `send-fold.vectors.json` (vendored under core/tests).
//!
//! a row is a heatsync send when it carries [`Sent`]. what makes copies one send:
//! - a send id on the copy (a youtube poll tag, a twitch nonce this device minted, or the id
//!   the server filed for that platform message in a `chat:origin`): folds at any distance
//!   while the row is on screen;
//! - your own copy with no id: folds only inside [`OWN_WINDOW_MS`] and only into the one open
//!   send that still lacks that platform. two open sends make it a guess, and a guess never
//!   folds;
//! - nothing else: a stranger's copies, and two sends with the same words, stay separate.

use std::collections::{HashMap, VecDeque};

use crate::{Channel, Message, Platform};

/// twitch refuses an identical line from one account inside 30s, so your own same words inside
/// this window are one send.
pub const OWN_WINDOW_MS: u64 = 30_000;
/// how far apart two copies may be for a send id that arrives late to still find the plain row.
const TWIN_WINDOW_MS: u64 = 5_000;
/// ids the book remembers: the server's word about which platform message is which send.
const BOOK_CAP: usize = 4096;
/// announced sends and minted nonces are few and short lived.
const SMALL_CAP: usize = 64;

/// what makes a row a heatsync send: its id, the feeds that have answered, and the platform
/// messages it stands for (what a delete or ban aimed at one copy finds the row by).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sent {
    pub id: String,
    pub legs: Vec<Platform>,
    pub copies: Vec<(Platform, String)>,
    /// how many chats the server says the send went to (`legs` on its origin frames; 0 = not told). the
    /// most it has said, never fewer.
    pub told: u32,
    /// the platforms the server names for the send (`chats` on its origin frames), as [`chat_bit`]s: each once,
    /// whatever the number of channels. empty = not named (an older server).
    pub named: u8,
}

/// a platform's bit in a `named` set.
pub fn chat_bit(p: Platform) -> u8 {
    match p {
        Platform::Twitch => 1,
        Platform::Kick => 2,
        Platform::Youtube => 4,
    }
}

/// the platforms in a `named` set, in twitch, kick, youtube order.
pub fn chats_in(named: u8) -> Vec<Platform> {
    [Platform::Twitch, Platform::Kick, Platform::Youtube]
        .into_iter()
        .filter(|p| named & chat_bit(*p) != 0)
        .collect()
}

/// what a tab has been told about sends: the server's origins, the nonces this device minted,
/// and the words another device announced.
#[derive(Clone, Debug, Default)]
pub struct Book {
    origins: HashMap<(Platform, String), (String, u32, u8)>,
    order: VecDeque<(Platform, String)>,
    nonces: VecDeque<(String, String)>,
    tags: VecDeque<(String, String, u64)>,
}

impl Book {
    fn file(&mut self, p: Platform, id: &str, sid: &str, legs: u32, chats: u8) {
        let key = (p, id.to_string());
        let (had, named) = self.origins.get(&key).map_or((0, 0), |(_, n, c)| (*n, *c));
        if self
            .origins
            .insert(key.clone(), (sid.to_string(), legs.max(had), chats | named))
            .is_none()
        {
            self.order.push_back(key);
            if self.order.len() > BOOK_CAP {
                if let Some(old) = self.order.pop_front() {
                    self.origins.remove(&old);
                }
            }
        }
    }
}

fn push_small<T>(q: &mut VecDeque<T>, v: T) {
    q.push_back(v);
    if q.len() > SMALL_CAP {
        q.pop_front();
    }
}

fn key_of(m: &Message) -> String {
    if m.extra.mine {
        "\0self".into()
    } else {
        m.user.to_ascii_lowercase()
    }
}

fn holds(m: &Message, p: Platform, id: &str) -> bool {
    m.platform == p && m.id.as_deref() == Some(id)
        || m.extra
            .sent
            .as_ref()
            .is_some_and(|s| s.copies.iter().any(|(q, i)| *q == p && i == id))
}

/// the platform copy `m` is, for a row to remember.
fn copy(m: &Message) -> Option<(Platform, String)> {
    m.id.clone()
        .filter(|i| !i.is_empty() && !i.starts_with("local-"))
        .map(|i| (m.platform, i))
}

/// make `row` stand for `copy` too: its leg, its id, and whatever the row lacks.
fn absorb(row: &mut Message, copy: &Message) {
    let c = copy.extra.sent.as_ref();
    let own = copy.extra.sent.is_none().then_some(copy.platform);
    let sent = row.extra.sent.get_or_insert_with(Sent::default);
    sent.told = sent.told.max(c.map_or(0, |c| c.told));
    sent.named |= c.map_or(0, |c| c.named);
    for p in c
        .map(|c| c.legs.clone())
        .unwrap_or_default()
        .into_iter()
        .chain(own)
    {
        if !sent.legs.contains(&p) {
            sent.legs.push(p);
        }
    }
    let theirs: Vec<(Platform, String)> = match c {
        Some(c) => c.copies.clone(),
        None => self::copy(copy).into_iter().collect(),
    };
    for t in theirs {
        if !sent.copies.contains(&t) {
            sent.copies.push(t);
        }
    }
    // the row's own id is its own platform's; another feed's copy is kept in `copies` only
    if row.id.is_none() && row.platform == copy.platform {
        row.id = copy.id.clone();
        row.uid = copy.uid.clone();
    }
    if row.badges.is_empty() && !copy.badges.is_empty() {
        row.badges = copy.badges.clone();
        if copy.color.is_some() {
            row.color = copy.color.clone();
        }
    }
    if row.emotes.is_none() {
        row.emotes = copy.emotes.clone();
    }
    if row.reply_to.is_none() {
        row.reply_to = copy.reply_to.clone();
    }
}

/// how many chats this row is one send to: the legs a fan-out still waits on, the feeds that have
/// answered it, the platform messages it stands for (two rooms of one platform count twice), and what the
/// server says (`legs`). one chat that heatsync merely named, with or without a send id, is one.
pub fn legs_of(m: &Message) -> usize {
    let held = m.extra.send_legs.len();
    let (feeds, copies) = m
        .extra
        .sent
        .as_ref()
        .map_or((0, 0), |s| (s.legs.len(), s.copies.len()));
    let told = m.extra.sent.as_ref().map_or(0, |s| s.told as usize);
    let named = m
        .extra
        .sent
        .as_ref()
        .map_or(0, |s| s.named.count_ones() as usize);
    held.max(feeds).max(copies).max(told).max(named)
}

/// the row is one message sent to two or more chats: what wears each chat's mark.
pub fn multi(m: &Message) -> bool {
    legs_of(m) >= 2
}

/// a plain row becomes the send `sid`; a send the server had not named yet learns its id.
fn promote(row: &mut Message, sid: &str) {
    if let Some(sent) = row.extra.sent.as_mut() {
        sent.id = sid.into();
        return;
    }
    let leg = row.platform;
    let copy = self::copy(row);
    row.extra.sent = Some(Sent {
        id: sid.into(),
        legs: vec![leg],
        copies: copy.into_iter().collect(),
        told: 0,
        named: 0,
    });
}

/// the server's count of the chats a send went to and the platforms it names, kept on its row: the count at the
/// most it has said, the names only ever added to.
fn tell(row: &mut Message, (told, named): (u32, u8)) {
    if let Some(s) = row.extra.sent.as_mut() {
        s.told = s.told.max(told);
        s.named |= named;
    }
}

/// feed `copy`, a platform's echo of the send `row` stands for, into it.
pub fn join(row: &mut Message, copy: &Message) {
    absorb(row, copy);
}

/// `echo` takes the place of the stand-in `old`: it keeps being the send, now with this feed's
/// leg answered.
pub fn took(old: Option<Sent>, echo: &mut Message) {
    let Some(mut sent) = old else { return };
    if !sent.legs.contains(&echo.platform) {
        sent.legs.push(echo.platform);
    }
    if let Some(c) = copy(echo) {
        if !sent.copies.contains(&c) {
            sent.copies.push(c);
        }
    }
    echo.extra.sent = Some(sent);
}

impl Channel {
    /// a line you just sent: the stand-in row for send `sid`, with the nonce twitch will echo
    /// back on it. it stands for no feed until a copy answers.
    pub fn stand(&mut self, mut msg: Message, sid: &str, nonce: &str) {
        msg.extra.sent = Some(Sent {
            id: sid.into(),
            ..Sent::default()
        });
        if !nonce.is_empty() {
            push_small(&mut self.fold.nonces, (nonce.into(), sid.into()));
        }
        self.system(msg);
    }

    /// another device of this account sent `words` as send `sid`: its twitch copy carries a
    /// nonce this device cannot read, so the words and the time stand in for it.
    pub fn announce(&mut self, sid: &str, words: &str, at_ms: u64) {
        push_small(
            &mut self.fold.tags,
            (sid.into(), words.trim().into(), at_ms),
        );
    }

    /// the server filed platform message `id` as part of send `sid`. a row already holding
    /// that message becomes (or joins) the send; one not here yet is folded when it lands.
    pub fn filed(&mut self, p: Platform, id: &str, sid: &str) {
        self.filed_legs(p, id, sid, 0);
    }

    /// as [`filed`](Self::filed), with the chats the server says the send went to (`legs`, 0 = it did
    /// not say). the most it has ever said holds: a later copy's re-announce raises the count of every
    /// row of the send on screen, and a late lower number never takes it back.
    pub fn filed_legs(&mut self, p: Platform, id: &str, sid: &str, legs: u32) {
        self.filed_chats(p, id, sid, legs, 0);
    }

    /// as [`filed_legs`](Self::filed_legs), with the platforms the server names for the send (`chats`, as
    /// [`chat_bit`]s, 0 = it named none). the names are only ever added to, on every row of the send on screen.
    pub fn filed_chats(&mut self, p: Platform, id: &str, sid: &str, legs: u32, chats: u8) {
        self.fold.file(p, id, sid, legs, chats);
        if let Some(at) = self.messages.iter().position(|m| holds(m, p, id)) {
            self.file_row(at, sid);
        }
        if legs >= 2 || chats != 0 {
            for m in &mut self.messages {
                if let Some(s) = m.extra.sent.as_mut().filter(|s| s.id == sid) {
                    s.told = s.told.max(legs);
                    s.named |= chats;
                }
            }
        }
    }

    fn file_row(&mut self, at: usize, sid: &str) {
        if self.messages[at]
            .extra
            .sent
            .as_ref()
            .is_some_and(|s| s.id == sid)
        {
            return;
        }
        let home = self
            .messages
            .iter()
            .position(|m| m.extra.sent.as_ref().is_some_and(|s| s.id == sid));
        match home {
            Some(h) if h != at => {
                let Some(copy) = self.remove_line(at) else {
                    return;
                };
                let h = if at < h { h - 1 } else { h };
                absorb(&mut self.messages[h], &copy);
            }
            Some(_) => {}
            None => promote(&mut self.messages[at], sid),
        }
    }

    /// meet a line before it is drawn: the row it joins takes it (None back), or it is a row
    /// of its own (handed back, marked as a send when something says it is one).
    pub fn meet(&mut self, mut msg: Message) -> Option<Message> {
        let sid = self.send_id_of(&msg);
        if let Some(sid) = sid {
            let told = self.told_of(&msg);
            if let Some(row) = self
                .messages
                .iter_mut()
                .find(|m| m.extra.sent.as_ref().is_some_and(|s| s.id == sid))
            {
                absorb(row, &msg);
                tell(row, told);
                return None;
            }
            if let Some(i) = self.twin(&msg) {
                promote(&mut self.messages[i], &sid);
                absorb(&mut self.messages[i], &msg);
                tell(&mut self.messages[i], told);
                return None;
            }
            promote(&mut msg, &sid);
            tell(&mut msg, told);
            return Some(msg);
        }
        if msg.extra.mine {
            let open: Vec<usize> = self
                .messages
                .iter()
                .enumerate()
                .filter(|(_, m)| m.extra.mine && is_open(m, &msg))
                .map(|(i, _)| i)
                .collect();
            if let [i] = open[..] {
                absorb(&mut self.messages[i], &msg);
                return None;
            }
        }
        Some(msg)
    }

    /// the chats the server said this copy's send went to (0 = nothing said), and the platforms it named.
    fn told_of(&self, m: &Message) -> (u32, u8) {
        m.id.as_deref()
            .and_then(|i| self.fold.origins.get(&(m.platform, i.to_string())))
            .map_or((0, 0), |(_, n, c)| (*n, *c))
    }

    /// the send a copy belongs to, as far as anything says: the id it carries, the nonce this
    /// device minted, what the server filed for it, the words another device announced.
    fn send_id_of(&self, m: &Message) -> Option<String> {
        let x = &m.extra;
        if !x.sid.is_empty() {
            return Some(x.sid.clone());
        }
        if let Some((_, sid)) = self
            .fold
            .nonces
            .iter()
            .find(|(n, _)| !x.nonce.is_empty() && *n == x.nonce)
        {
            return Some(sid.clone());
        }
        if let Some(sid) =
            m.id.as_deref()
                .and_then(|i| self.fold.origins.get(&(m.platform, i.to_string())))
                .map(|(sid, ..)| sid)
        {
            return Some(sid.clone());
        }
        if x.mine && m.platform == Platform::Twitch {
            let words = m.text.trim();
            return self
                .fold
                .tags
                .iter()
                .find(|(_, w, at)| w == words && at.abs_diff(x.said_ms) <= OWN_WINDOW_MS)
                .map(|(sid, _, _)| sid.clone());
        }
        None
    }

    /// the one plain row this copy is the other half of, when its send id arrived second.
    fn twin(&self, m: &Message) -> Option<usize> {
        let near = |r: &Message| {
            r.text.trim() == m.text.trim()
                && key_of(r) == key_of(m)
                && r.extra.said_ms.abs_diff(m.extra.said_ms) <= TWIN_WINDOW_MS
        };
        let mut hits = self
            .messages
            .iter()
            .enumerate()
            .filter(|(_, r)| r.extra.sent.is_none() && r.platform != m.platform && near(r));
        let first = hits.next()?;
        hits.next().is_none().then_some(first.0)
    }
}

/// `row` is a send still waiting for `m`'s platform, with the same words, close enough.
fn is_open(row: &Message, m: &Message) -> bool {
    row.extra
        .sent
        .as_ref()
        .is_some_and(|s| !s.legs.contains(&m.platform))
        && row.text.trim() == m.text.trim()
        && row.extra.said_ms.abs_diff(m.extra.said_ms) <= OWN_WINDOW_MS
}
