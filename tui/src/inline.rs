//! inline rows: news that is not the room's lands as a row in the chat tabs too, so it is seen where you
//! are looking. one door (`put`) for every kind, switched by the account's `inlineNotifs` map (the
//! extension's, the site's retired one): `op` / `mop` / `re` for feed posts (the tags `[OP]` red, the
//! thread starter's `[OP]` magenta, `[RE]` cyan) and `dm` for a whisper or dm.
//!
//! a row here is a copy that carries no room id (`id` is none), so no action meant for the room's own
//! lines (delete, pin, copy link, a timeout) can reach the room with it. a feed post's copy names its post
//! in `extra.post`: `r` on it answers that post on the feed, not the room.

use crate::app::App;
use heatsync_core::emote::EmoteSet;
use heatsync_core::tabsets::TabSets;
use heatsync_core::{Message, TabKind, TagKind};

/// the switches of the account's `inlineNotifs` map the terminal reads, by config key and option name.
/// (`moment` is the spike row's `event_spike`: `events.rs`, not here.)
pub(crate) const KEYS: [(&str, &str); 4] = [
    ("inline_op", "op"),
    ("inline_mop", "mop"),
    ("inline_re", "re"),
    ("inline_dm", "dm"),
];

/// which kinds of inline row are on. the extension's defaults: posts on, dms off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inline {
    /// a new top-level post
    pub(crate) op: bool,
    /// a reply by the post's own author in their thread (its tag is the thread starter's `[OP]`)
    pub(crate) mop: bool,
    /// a reply from anyone else
    pub(crate) re: bool,
    /// a dm or whisper
    pub(crate) dm: bool,
}

impl Default for Inline {
    fn default() -> Self {
        Inline {
            op: true,
            mop: true,
            re: true,
            dm: false,
        }
    }
}

impl Inline {
    pub(crate) fn get(&self, key: &str) -> Option<bool> {
        Some(match key {
            "inline_op" => self.op,
            "inline_mop" => self.mop,
            "inline_re" => self.re,
            "inline_dm" => self.dm,
            _ => return None,
        })
    }

    /// false = not one of the four keys.
    pub(crate) fn set(&mut self, key: &str, on: bool) -> bool {
        match key {
            "inline_op" => self.op = on,
            "inline_mop" => self.mop = on,
            "inline_re" => self.re = on,
            "inline_dm" => self.dm = on,
            _ => return false,
        }
        true
    }
}

/// where a row goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// the chat on screen (a dm: private, so only where you are reading)
    Focused,
    /// every chat tab (the feed is news for all of them, the extension's and the desktop app's way)
    Every,
}

/// put a quiet copy of `m` in the chat tabs `scope` names: never news there (no unread, no heat), never
/// logged, no room id. someone you muted or blocked gets none. a copy of a feed post a tab already holds
/// is not made twice.
pub(crate) fn put(app: &mut App, m: &Message, scope: Scope) {
    let now = crate::clock::now_secs();
    if app.people.is_muted(m.platform, &m.user, now as i64)
        || app.people.is_blocked(m.platform, &m.user)
    {
        return;
    }
    let mut row = m.clone();
    row.id = None;
    row.extra.local = true;
    row.extra.ts = now;
    let focus = app.focus;
    for (i, ch) in app.channels.iter_mut().enumerate() {
        if ch.kind != TabKind::Channel || (scope == Scope::Focused && i != focus) {
            continue;
        }
        let held = !row.extra.post.is_empty()
            && ch.messages.iter().any(|x| x.extra.post == row.extra.post);
        if !held {
            ch.system(row.clone());
        }
    }
}

/// a dm or whisper that lands while a chat tab is on screen: a cyan copy goes in that chat, always (it is how
/// one is shown: no popup, no switch). it reads `name ► you: words` (the row draws the arrow after the name, so
/// its tag has no text of its own) and keeps its kind, so `r` on it answers in private. a group's line keeps
/// its group tag, which names the group.
pub(crate) fn dm(app: &mut App, whispers: usize, m: &Message) {
    if app.focus == whispers {
        return;
    }
    let mut row = m.clone();
    for t in &mut row.tags {
        if matches!(t.kind, TagKind::Whisper | TagKind::Dm) {
            t.text.clear();
        }
    }
    put(app, &row, Scope::Focused);
}

/// a whisper or dm you just sent from a chat tab, told back there: `you ► name: words`, cyan, the way one that
/// came to you lands (`dm`). it goes in the tab it was typed in and no other (the whispers tab has the real
/// row, which the server's own echo draws, so this is the only copy a chat gets). called only once the send
/// went through: one that failed never reaches here. it keeps its kind, so `r` on it answers that person.
pub(crate) fn told(app: &mut App, to: &heatsync_core::social::Contact, t: &crate::social::Told) {
    let Some((platform, name)) = &t.from else {
        return;
    };
    let kind = if to.dm { TagKind::Dm } else { TagKind::Whisper };
    let who = if to.name.is_empty() {
        &to.login
    } else {
        &to.name
    };
    let mut row = crate::special::row(
        *platform,
        heatsync_core::i18n::tr("social.you"),
        &None,
        &t.text,
        vec![heatsync_core::Tag::new("", kind)],
        0.0,
        None,
        None,
    );
    row.extra.local = true;
    row.extra.ts = crate::clock::now_secs();
    row.extra.whisper_to = who.clone();
    if let Some(ch) = app
        .channels
        .iter_mut()
        .find(|c| c.kind == TabKind::Channel && c.platform == *platform && c.name == *name)
    {
        ch.system(row);
    }
}

/// the set a row's words read against in a tab: a whisper or dm has no room, so its copy told in a chat tab reads
/// the globals the whispers tab reads, never that channel's set (a plain "hey" would draw as the channel's emote).
/// the row's own refs still draw over it, as anywhere.
pub(crate) fn row_set<'a>(tab: &'a TabSets, globals: &'a EmoteSet, m: &Message) -> &'a EmoteSet {
    if crate::quiet::private(m) {
        globals
    } else {
        tab.for_row(m)
    }
}

/// is the heatsync account `id` one whose posts you follow: the account's list when signed in, this
/// machine's with no login (the same lists the feed's `following` view reads).
pub(crate) fn followed(app: &App, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    if crate::talk::client(app).is_some() {
        app.special.follow_ids.contains(id)
    } else {
        app.special.local_follows.has(id)
    }
}

/// a feed post the feed tab just took live: a row in every chat tab when it is from someone you follow
/// (or you), and its kind is on. the caller has already held back a view that is not the live feed.
pub(crate) fn feed(app: &mut App, m: &Message) {
    let on = |k: &str| app.inline.get(k).unwrap_or(false);
    let kind = m.tags.iter().find_map(|t| match t.kind {
        TagKind::ThreadOp => Some("inline_mop"),
        TagKind::Op => Some("inline_op"),
        TagKind::Reply => Some("inline_re"),
        _ => None,
    });
    let (Some(kind), Some(post)) = (kind, m.id.as_deref()) else {
        return;
    };
    if m.extra.anon {
        return;
    }
    // your own post is a receipt, not news: it shows whatever the switches say (the extension's way)
    let mine = !m.extra.author.is_empty() && app.special.my_id.as_deref() == Some(&m.extra.author);
    let shown = mine || (on(kind) && followed(app, &m.extra.author));
    if !shown {
        return;
    }
    let mut row = m.clone();
    // the tag says what it is; the heat and edit marks belong to the feed tab
    row.tags
        .retain(|t| matches!(t.kind, TagKind::Op | TagKind::ThreadOp | TagKind::Reply));
    row.heat = 0.0;
    row.extra.post = post.to_string();
    put(app, &row, Scope::Every);
}

/// is `id` a feed post the chat on screen holds a row of: what makes a reply started on that row a feed
/// post's answer. a room's own ids are never this short shape, and the row must be there.
pub(crate) fn is_post_row(app: &App, id: &str) -> bool {
    heatsync_core::feedact::post_id(id)
        && app.channels.get(app.focus).is_some_and(|c| {
            c.kind == TabKind::Channel && c.messages.iter().any(|m| m.extra.post == id)
        })
}
