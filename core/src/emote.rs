//! emote resolution. same order as the extension: a channel's set is
//! ffz > 7tv > bttv (the law ranks every collision, so the order the server's
//! list comes in never matters), globals are 7tv > bttv > ffz > twitch
//! (from_global_list ranks them), and a twitch/kick token always beats a
//! same-name set emote. message text is word-matched against the result.
//! modifiers (BTTV `w!`-style prefixes / FFZ `ffzX`-style effect words) are
//! parsed here into per-layer [`Effect`] lists; the pixel work happens at render.

use serde::Deserialize;

use crate::complete::{Alt, Ask, ColonOrder, Ranked};
use crate::law::{self, Index, Own, Platform, Ref, Room, RoomLists};
use std::collections::HashMap;
use std::sync::Arc;

#[path = "emote_browse.rs"]
mod browse;
pub use browse::{Row, Section, Shelf};
#[path = "emote_source.rs"]
pub mod source;
use std::sync::atomic::{AtomicBool, Ordering};

/// the viewer's "case-insensitive emotes" setting (the site's `caseInsensitiveEmotes`, off by default): a
/// word that is no emote's exact name falls back to the one whose name differs only in case. one switch
/// for the whole process, set at start and by the settings screen; a draw reads it every time.
static FOLD: AtomicBool = AtomicBool::new(false);

pub fn set_fold(on: bool) {
    FOLD.store(on, Ordering::Relaxed);
}

pub fn fold_on() -> bool {
    FOLD.load(Ordering::Relaxed)
}

/// the viewer's "show heatsync emotes" setting (the site's `renderInventoryEmotes`, on by default): off, no
/// picture that came through heatsync draws — a sender's picks and inventory, a room owner's own uploads.
/// the platforms' own marks, the rooms' third-party emotes, globals and 7tv personal emotes stay. one switch
/// for the whole process, read by every draw.
static INVENTORY: AtomicBool = AtomicBool::new(true);

pub fn set_inventory(on: bool) {
    INVENTORY.store(on, Ordering::Relaxed);
}

pub fn inventory_on() -> bool {
    INVENTORY.load(Ordering::Relaxed)
}

/// the most refs one dm line carries: what the server keeps (`MAX_REFS`).
const DM_REFS_MAX: usize = 48;
/// the longest name a dm ref is filed under.
const DM_REF_NAME_MAX: usize = 100;

/// one emote as the HeatSync emote API returns it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Emote {
    pub name: String,
    pub url: String,
    pub provider: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub animated: bool,
    #[serde(rename = "zeroWidth", default)]
    pub zero_width: bool,
    /// came from the pooled global set (/api/emotes) rather than a channel's
    /// own set — channel emotes of the same name override it. never serialized.
    #[serde(skip)]
    pub global: bool,
    /// what kind of per-message ref this is (see [`RefKind`]); a set's own
    /// emotes are the default kind and it means nothing for them. never serialized.
    #[serde(skip)]
    pub kind: RefKind,
    /// the season a 7tv uploader tagged it with. absent = untagged.
    #[serde(default)]
    pub season: Option<crate::seasons::Season>,
    /// how many channels carry it, as heatsync's emote search says (`core::catalog` reads it, by hand). a
    /// room's own rows never say: 0. never read off the wire here, so a row that grows a field of this name
    /// cannot fail a whole set.
    #[serde(skip)]
    pub pop: u64,
    /// the picture's own name, set only on a device entry that carries a private alias (`name` is the
    /// alias): a line that sends it ships this name, never the alias. none on room, global and account
    /// emotes. never serialized.
    #[serde(skip)]
    pub real: Option<String>,
}

/// what a line's own emote ref is. the law reads them in different tiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefKind {
    /// the sender's inventory emote the relay matched to a word (`hsEmotes`) —
    /// a server guess: it sits below the room's own emote of that name.
    #[default]
    Sender,
    /// what the line itself carries: a platform's own mark (twitch's tag,
    /// kick's `[emote:…]`) or a pick the sender's app shipped (`emote_refs`).
    /// it owns its word, so nothing the room or a global has outranks it.
    Pick,
    /// a pick that was taken down: the word is plain text, never a look-alike.
    Gone,
    /// the sender's own 7tv personal emote: read where a [`RefKind::Sender`] is, but it never came through
    /// heatsync, so "show heatsync emotes" off keeps it.
    Personal,
}

/// a typed line as it ships ([`EmoteSet::ship`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// the text that goes out
    pub sent: String,
    /// the pictures its words are, filed under the word they carry in `sent`
    pub refs: Vec<(String, Emote)>,
}

impl Emote {
    /// mark as what the line itself carries (see [`RefKind::Pick`]).
    pub fn into_pick(mut self) -> Emote {
        self.kind = RefKind::Pick;
        self
    }

    /// a taken-down pick of `name`: nothing to draw, and nothing else may.
    pub fn gone(name: &str) -> Option<Emote> {
        let mut e = msg_ref(name, "https://gone.invalid/", "", false)?;
        e.url.clear();
        e.kind = RefKind::Gone;
        Some(e)
    }
}

/// the law's view of an emote. the picture is `provider:id`; an emote with no
/// id of its own (a platform token, an owner upload) is its url.
impl crate::law::Pic for Emote {
    fn provider(&self) -> &str {
        &self.provider
    }
    fn id(&self) -> &str {
        if self.id.is_empty() {
            &self.url
        } else {
            &self.id
        }
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn zero_width(&self) -> bool {
        self.zero_width
    }
    fn pop(&self) -> u64 {
        self.pop
    }
    fn real(&self) -> Option<&str> {
        self.real.as_deref()
    }
    /// the picture the address names, a size, a format and a host aside.
    fn pic(&self) -> String {
        if self.url.is_empty() {
            return law::key_of(self);
        }
        picture_of(&self.url)
    }
    /// the season this emote is drawn for, if it is one of the seasonal ones.
    fn season(&self) -> Option<crate::seasons::Season> {
        self.season
    }
    /// one of our own uploads is its hash under any host. an upload's id is its hash.
    fn hash(&self) -> Option<&str> {
        matches!(
            self.provider.as_str(),
            "hs" | "heatsync" | "upload" | "inventory"
        )
        .then_some(self.id.as_str())
        .filter(|h| !h.is_empty())
    }
}

/// the picture behind a url. one emote is met at several: a size, a format, the
/// still of an animation. where the address names the picture's id (the three
/// addon cdns, twitch, kick) the id says which picture it is; anywhere else the
/// url does. the site's `pictureOf`, so a favorite or a tile means the same
/// picture in every client.
pub fn picture_of(url: &str) -> String {
    // the id sits between `prefix` and the next `/`, and must pass `ok`
    let id = |prefix: &str, ok: fn(&str) -> bool| -> Option<String> {
        let rest = url.strip_prefix(prefix)?;
        let id = &rest[..rest.find('/')?];
        ok(id).then(|| id.to_string())
    };
    let alnum =
        |s: &str| (24..=26).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let hex = |s: &str| s.len() == 24 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let digits = |s: &str| (1..=9).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let own = |s: &str| !s.is_empty() && !s.contains(['?', '#']);
    if let Some(i) = id("https://cdn.7tv.app/emote/", alnum) {
        return format!("7tv:{i}");
    }
    if let Some(i) = id("https://cdn.betterttv.net/emote/", hex) {
        return format!("bttv:{i}");
    }
    for prefix in [
        "https://cdn.frankerfacez.com/emote/",
        "https://cdn.frankerfacez.com/emoticon/",
    ] {
        if let Some(i) = id(prefix, digits) {
            return format!("ffz:{i}");
        }
    }
    for (host, prefix) in [
        (
            "static-cdn.jtvnw.net",
            "https://static-cdn.jtvnw.net/emoticons/v2/",
        ),
        ("files.kick.com", "https://files.kick.com/emotes/"),
    ] {
        if let Some(i) = id(prefix, own) {
            return format!("{host}:{i}");
        }
    }
    url.to_string()
}

/// the /api/channel/:c/emotes envelope (only the bits we need).
#[derive(Debug, Deserialize)]
pub struct EmoteSetResponse {
    /// flagged rows never get this far: [`crate::cw`] drops them as the answer is read.
    #[serde(default, deserialize_with = "crate::cw::emotes")]
    pub emotes: Vec<Emote>,
    /// the server could not reach a provider and sent what it had: the list is
    /// missing that provider's emotes, so it must not replace a good set.
    /// anything else the server adds to the answer is ignored.
    #[serde(default)]
    pub degraded: bool,
    /// providers (`7tv`, `bttv`, `ffz`) the server answered from a kept copy,
    /// with when that copy was last fresh (ISO). absent when all are fresh.
    #[serde(default, rename = "lastFresh")]
    pub last_fresh: std::collections::BTreeMap<String, String>,
    /// the room's 7tv emote set id: what its live edits are heard by. absent on a degraded answer.
    #[serde(default, rename = "seventvEmoteSetId", deserialize_with = "any_str")]
    pub seventv_set: Option<String>,
}

/// a field read as text when it is text, and as nothing when it is anything else: one odd field never
/// fails a whole answer.
fn any_str<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().map(str::to_string))
}

/// a degraded answer never removes what a room already holds: per provider
/// (7tv, bttv, ffz), take the answer's emotes when it has any for it (fresh or
/// a kept copy), else keep the held ones; what the answer has for a provider
/// the room holds nothing of is taken as it came. everything else (the owner's,
/// the platform's own) is the answer's.
pub fn degraded_merge(answer: Vec<Emote>, held: Option<&EmoteSet>) -> Vec<Emote> {
    let mut out = answer;
    let Some(held) = held else { return out };
    for p in ["7tv", "bttv", "ffz"] {
        if !out.iter().any(|e| e.provider == p) {
            out.extend(held.channel.iter().filter(|e| e.provider == p).cloned());
        }
    }
    out
}

/// a room's emotes and the pooled globals, each one emote per exact name.
/// the two stay apart because the law puts the sender's own emotes BETWEEN
/// them: the room first, then the sender's, then a global.
#[derive(Clone, Debug)]
pub struct EmoteSet {
    room: Room<Emote>,
    globals: Index<Emote>,
    /// the rows the owner route gave, as given: the owner tier is "came from the
    /// owner route", whatever the emote's own source says.
    owner: Vec<Emote>,
    /// the rows the channel route gave, as given: what a degraded answer keeps a
    /// provider's slice from (including a copy that lost a name collision).
    channel: Vec<Emote>,
    /// what twitch itself lets this person use in the room (their sub and follower emotes, twitch's
    /// own): the law's native list. empty until a login says; shared, so a rebuilt set takes it back whole.
    native: Arc<[Emote]>,
    /// the room without the owner's own uploads, built the first time a draw asks with "show heatsync
    /// emotes" off (see [`set_inventory`]); emptied by anything that changes the room.
    bare: std::sync::OnceLock<Room<Emote>>,
    /// the room's 7tv emote set id (see [`EmoteSet::stv`]).
    stv: Option<Arc<str>>,
}

impl Default for EmoteSet {
    fn default() -> Self {
        EmoteSet {
            // the platform is only read by the send and native-tier rules, which
            // a pooled set never uses; completion and drawing look at names.
            room: Room {
                platform: Platform::Twitch,
                channel: String::new(),
                loaded: true,
                names: Index::new(),
            },
            globals: Index::new(),
            owner: Vec::new(),
            channel: Vec::new(),
            native: Arc::from(Vec::new()),
            bare: std::sync::OnceLock::new(),
            stv: None,
        }
    }
}

/// a row on the channel route that is a third party's or the platform's own.
fn is_channel_source(e: &Emote) -> bool {
    matches!(
        e.provider.as_str(),
        "ffz" | "7tv" | "bttv" | "twitch" | "kick"
    )
}

/// the owner rows as the law builds them: one emote per name, sorted.
fn owner_sig(rows: &[Emote]) -> Vec<(String, String)> {
    let lists = RoomLists {
        owner: rows,
        third: &[],
        native: &[],
    };
    let mut v: Vec<(String, String)> = law::build_room(Platform::Twitch, "", lists, true)
        .names
        .into_values()
        .map(|e| (e.name, e.url))
        .collect();
    v.sort_unstable();
    v
}

/// the channel owner's own heatsync emotes (`/api/emotes/user/<channel>`) →
/// emotes. lenient per row: a flagged row becomes a hidden placeholder, one with no name or url is dropped, a missing
/// provider is an upload, a root-relative url is anchored on `base`.
pub fn owner_list(v: &serde_json::Value, base: &str) -> Vec<Emote> {
    let Some(rows) = v.get("emotes").and_then(|e| e.as_array()) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|r| {
            if crate::cw::flagged(r) {
                return crate::cw::hidden(r);
            }
            let s = |k: &str| r.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty());
            let name = s("name")?;
            let url = s("url")?;
            let url = if url.starts_with('/') && !url.starts_with("//") {
                format!("{base}{url}")
            } else if url.starts_with("https://") {
                url.to_string()
            } else {
                return None;
            };
            Some(Emote {
                name: name.to_string(),
                url,
                provider: s("provider").unwrap_or("upload").to_string(),
                id: s("hash").unwrap_or_default().to_string(),
                animated: false,
                zero_width: false,
                global: false,
                kind: Default::default(),
                season: None,
                pop: 0,
                real: None,
            })
        })
        .collect()
}

/// the tile is the season's fetched picture of its name: a search-tier copy of a name the room holds,
/// and the very picture `variants` keeps for it.
fn is_variant(c: &law::Candidate<Emote>, variants: Option<&law::VariantFn<Emote>>) -> bool {
    c.tier == law::Tier::Catalog
        && variants
            .and_then(|f| f(&c.emote.name))
            .is_some_and(|v| law::key_of(v) == law::key_of(c.emote))
}

/// what an offer reads besides what a room holds.
#[derive(Default)]
struct Pool<'a> {
    /// heatsync's emote search answers: not loaded anywhere yet
    found: &'a [Emote],
    /// the shortcodes that hold the word
    emoji: &'a [Emote],
    ask: Ask,
    /// the season's fetched picture of a name: what the app has kept, never waited for
    variants: Option<&'a law::VariantFn<'a, Emote>>,
    /// the person's pins, in their order: they lead their tier, a pin nothing here holds is offered
    favorites: &'a [Emote],
}

impl EmoteSet {
    pub fn new() -> EmoteSet {
        EmoteSet::default()
    }

    /// the shared empty set — "no per-message refs" without allocating one.
    pub fn none() -> &'static EmoteSet {
        static NONE: std::sync::OnceLock<EmoteSet> = std::sync::OnceLock::new();
        NONE.get_or_init(EmoteSet::new)
    }

    /// build from a channel API list. the law decides every collision, so the
    /// order of the list never matters: the owner's own emotes, then ffz, 7tv,
    /// bttv, then the platform's channel emotes; two of a name in one source
    /// keep the lower id.
    pub fn from_list(list: impl IntoIterator<Item = Emote>) -> EmoteSet {
        let (owner, channel): (Vec<Emote>, Vec<Emote>) =
            list.into_iter().partition(|e| !is_channel_source(e));
        EmoteSet::build(owner, channel, None)
    }

    /// build from the two routes. the owner route's rows are the owner tier
    /// whatever their source (a streamer's 7tv-sourced heatsync emote is still
    /// theirs); the channel route's rows rank by source.
    pub fn from_parts(owner: Vec<Emote>, channel: Vec<Emote>) -> EmoteSet {
        let given = owner.clone();
        EmoteSet::build(owner, channel, Some(given))
    }

    fn build(owner: Vec<Emote>, channel: Vec<Emote>, given: Option<Vec<Emote>>) -> EmoteSet {
        let (mut owner, mut third, mut native) = (owner, Vec::new(), Vec::new());
        for e in &channel {
            match e.provider.as_str() {
                "ffz" | "7tv" | "bttv" => third.push(e.clone()),
                _ if is_channel_source(e) => native.push(e.clone()),
                // a stray non-third-party row on the channel route is the owner tier too
                _ => owner.push(e.clone()),
            }
        }
        let lists = RoomLists {
            owner: &owner,
            third: &third,
            native: &native,
        };
        EmoteSet {
            room: law::build_room(Platform::Twitch, "", lists, true),
            globals: Index::new(),
            owner: given.unwrap_or(owner),
            channel,
            native: Arc::from(Vec::new()),
            bare: std::sync::OnceLock::new(),
            stv: None,
        }
    }

    /// the room's 7tv emote set id, as heatsync's channel route named it (`seventvEmoteSetId`): what its live
    /// edits are heard by. None for a set it did not name.
    pub fn stv(&self) -> Option<&str> {
        self.stv.as_deref()
    }

    /// name the room's 7tv set (a checked id only).
    pub fn set_stv(&mut self, id: Option<&str>) {
        self.stv = id.filter(|i| crate::entitle::valid_id(i)).map(Arc::from);
    }

    /// the room with a live 7tv edit made (see [`crate::stvlive`]), and what the room says of it, read from
    /// the set before. None when the edit changes nothing here (heard twice, or not this room's emotes).
    pub fn stv_edited(
        &self,
        d: &crate::stvlive::Delta,
    ) -> Option<(EmoteSet, Vec<crate::stvlive::Change>)> {
        let said = crate::stvlive::changes(&self.channel, d);
        let mut channel = self.channel.clone();
        if !crate::stvlive::apply(&mut channel, d) {
            return None;
        }
        let mut out = EmoteSet::build(self.owner.clone(), channel, Some(self.owner.clone()));
        out.globals = self.globals.clone();
        out.native = self.native.clone();
        out.stv = self.stv.clone();
        out.room.platform = self.room.platform;
        out.room.channel = self.room.channel.clone();
        out.room.loaded = self.room.loaded;
        Some((out, said))
    }

    /// the room a word reads: whole, or without the owner's own uploads while "show heatsync emotes" is off.
    /// a name the owner's upload took from a third party reads as the third party's again.
    fn room_read(&self, all: bool) -> &Room<Emote> {
        if all {
            return &self.room;
        }
        self.bare.get_or_init(|| {
            let (mut third, mut native) = (Vec::new(), Vec::new());
            for e in self.channel.iter().filter(|e| is_channel_source(e)) {
                match e.provider.as_str() {
                    "ffz" | "7tv" | "bttv" => third.push(e.clone()),
                    _ => native.push(e.clone()),
                }
            }
            let lists = RoomLists {
                owner: &[],
                third: &third,
                native: &native,
            };
            let mut room = law::build_room(
                self.room.platform,
                &self.room.channel,
                lists,
                self.room.loaded,
            );
            let owned: std::collections::HashSet<String> =
                self.owner.iter().map(law::key_of).collect();
            // what a merge added stays, an owner upload does not
            for (n, e) in &self.room.names {
                if !owned.contains(&law::key_of(e)) && law::Pic::hash(e).is_none() {
                    room.names.entry(n.clone()).or_insert_with(|| e.clone());
                }
            }
            room
        })
    }

    /// the emotes twitch lets this person use here: they join the offer as the law's native list.
    pub fn set_native(&mut self, list: Arc<[Emote]>) {
        self.native = list;
    }

    /// the list [`Self::set_native`] gave (the same allocation, so a caller can tell it is current).
    pub fn native(&self) -> &Arc<[Emote]> {
        &self.native
    }

    /// the twitch emotes `text` names that twitch itself lets this person use here (the native list), as
    /// refs, once per word: what twitch will draw on a line sent as typed, so the line shown before its echo
    /// comes can draw them too. a word the room's public list holds is left to it.
    pub fn native_refs(&self, text: &str) -> Vec<Emote> {
        let mut out: Vec<Emote> = Vec::new();
        for w in text.split_whitespace() {
            if out.len() >= 64 || out.iter().any(|o| o.name == w) {
                continue;
            }
            let Some(n) = self.native.iter().find(|n| n.name == w) else {
                continue;
            };
            if n.provider == "twitch" {
                push_ref(&mut out, twitch_ref(w, &n.id));
            }
        }
        out
    }

    /// the law's own emotes for this room: yours, and what twitch lets you use.
    /// the person's own decayed use of a name, by the picture it means here: the room's or a global's, else
    /// the one in `mine` (a saved emote under an alias of yours is no word of the room).
    fn used_by<'a>(
        &'a self,
        usage: Option<(&'a crate::usage::Usage, u64)>,
        mine: &'a [Emote],
    ) -> impl Fn(&str) -> f64 + 'a {
        move |name: &str| {
            usage.map_or(0.0, |(u, now)| {
                self.get(name)
                    .or_else(|| mine.iter().find(|e| e.name == name))
                    .map_or(0.0, |e| u.score(&law::key_of(e), now))
            })
        }
    }

    fn own_for(&self, mine: &[Emote]) -> law::Own<Emote> {
        let native = [(Platform::Twitch, self.native.to_vec())];
        law::build_own(
            mine,
            &[],
            if self.native.is_empty() { &[] } else { &native },
        )
    }

    /// build from the pooled global list (`/api/emotes`), stamped global. its
    /// row order says nothing about providers, so the law ranks them: 7tv >
    /// bttv > ffz > twitch > heatsync.
    pub fn from_global_list(list: impl IntoIterator<Item = Emote>) -> EmoteSet {
        let list: Vec<Emote> = list.into_iter().collect();
        let mut set = EmoteSet::new();
        set.globals = law::build_globals(&list);
        set.mark_global();
        set
    }

    /// fold another set in, first-wins — a merged (multi-platform) tab pools
    /// its sources' emotes into one lookup. rooms and globals stay in their own
    /// tiers, so a channel emote beats a pooled global of the same name
    /// whichever arrived first — globals fetch in parallel with channel sets,
    /// so arrival order can't be the precedence rule.
    pub fn merge(&mut self, other: EmoteSet) {
        self.bare = std::sync::OnceLock::new();
        for (k, v) in other.room.names {
            self.room.names.entry(k).or_insert(v);
        }
        for (k, v) in other.globals {
            self.globals.entry(k).or_insert(v);
        }
    }

    /// stamp every entry as coming from the pooled global set, and file the
    /// room's entries under the globals tier.
    pub fn mark_global(&mut self) {
        self.bare = std::sync::OnceLock::new();
        for (k, mut e) in std::mem::take(&mut self.room.names) {
            e.global = true;
            self.globals.entry(k).or_insert(e);
        }
        for e in self.globals.values_mut() {
            e.global = true;
        }
    }

    /// does the streamer's own list differ from the one this set was built from?
    /// compared as built (one emote per name), so a duplicate row is not a change.
    pub fn owner_differs(&self, owner: &[Emote]) -> bool {
        owner_sig(&self.owner) != owner_sig(owner)
    }

    /// the emote a word means in this set: the room's, else a global.
    /// a flagged emote holds its word: the answer is none, and a flagged room emote never lets the
    /// global of that name through in its place (core::cw).
    pub fn get(&self, name: &str) -> Option<&Emote> {
        match self.room.names.get(name) {
            Some(e) => shown(e),
            None => self.global_get(name),
        }
    }

    /// every emote of this room's own set, a-z: what a person can save from it.
    pub fn room_emotes(&self) -> Vec<Emote> {
        let mut all: Vec<Emote> = self
            .room
            .names
            .values()
            .filter_map(|e| shown(e))
            .cloned()
            .collect();
        all.sort_by(|a, b| law::cmp_cp(&a.name, &b.name));
        all
    }

    /// the word is a flagged emote's here (the room's, else a global's): no tile may carry it.
    fn held_back(&self, name: &str) -> bool {
        self.room
            .names
            .get(name)
            .or_else(|| self.globals.get(name))
            .is_some_and(|e| e.kind == RefKind::Gone)
    }

    /// how many emotes the room's own set holds: a size to watch for a change, with no walk.
    pub fn room_len(&self) -> usize {
        self.room.names.len()
    }

    /// how many pooled globals this set holds: a size to watch for a change, with no walk.
    pub fn global_len(&self) -> usize {
        self.globals.len()
    }

    /// the pooled globals (never the room's), in no order; a flagged one's placeholder is not here.
    pub fn globals_shown(&self) -> impl Iterator<Item = &Emote> {
        self.globals.values().filter(|e| shown(e).is_some())
    }

    /// every emote this set draws, the room's and the globals': in no order, no copy.
    pub fn each_shown(&self) -> impl Iterator<Item = &Emote> {
        let room = self.room.names.values();
        room.chain(self.globals.values())
            .filter(|e| shown(e).is_some())
    }

    /// the pooled global of this name (never the room's).
    pub fn global_get(&self, name: &str) -> Option<&Emote> {
        self.globals.get(name).and_then(shown)
    }

    /// what tab offers for `typed`, in the law's order: the exact name and the
    /// room's emotes (`first` — the people go after these), then globals and the
    /// rest. inside each, starts-with, word-start, inside, then shorter, then
    /// a-z. blocked emotes are left out.
    pub fn offer(&self, typed: &str) -> Ranked {
        self.offer_with(typed, None, &[], None)
    }

    /// [`Self::offer`] with this person's own usage (`(usage, now)`): a name they use
    /// jumps ahead of the room only when what was typed STARTS the name — typing
    /// `pog` does not pull a used `MegaPog` over the room's `PogU`. inside its own
    /// tier a used name still leads. usage is by picture, so it follows the
    /// emote the name means here.
    pub fn offer_with(
        &self,
        typed: &str,
        usage: Option<(&crate::usage::Usage, u64)>,
        mine: &[Emote],
        season: Option<crate::seasons::Season>,
    ) -> Ranked {
        self.offer_ask(typed, usage, mine, season, Ask::Word, None)
    }

    /// [`Self::offer_with`] for the list that asks: after a colon the emoji of that name join, last, and
    /// the `:` list lifts the one named exactly what was typed (the law's `emoji_exact`). an emoji comes
    /// back as its glyph, with its shortcode in `glyphs`.
    pub fn offer_ask(
        &self,
        typed: &str,
        usage: Option<(&crate::usage::Usage, u64)>,
        mine: &[Emote],
        season: Option<crate::seasons::Season>,
        ask: Ask,
        variants: Option<&crate::variants::Variants>,
    ) -> Ranked {
        self.offer_pinned(typed, usage, mine, season, ask, variants, &[])
    }

    /// [`Self::offer_ask`] with the person's pins (`favorites`, in their order): a pinned name that starts
    /// with what was typed leads its tier, as on the site.
    #[allow(clippy::too_many_arguments)]
    pub fn offer_pinned(
        &self,
        typed: &str,
        usage: Option<(&crate::usage::Usage, u64)>,
        mine: &[Emote],
        season: Option<crate::seasons::Season>,
        ask: Ask,
        variants: Option<&crate::variants::Variants>,
        favorites: &[Emote],
    ) -> Ranked {
        let own = self.own_for(mine);
        let emoji = if ask.emoji() {
            crate::shortcode::pool(typed)
        } else {
            Vec::new()
        };
        let used = self.used_by(usage, mine);
        let usage_fn: &dyn Fn(&str) -> f64 = &used;
        let mut out = Ranked::default();
        let kept = season.zip(variants);
        let get = |n: &str| kept.and_then(|(s, v)| v.get(s, n));
        let fetched: Option<&law::VariantFn<Emote>> = kept.map(|_| &get as _);
        // the season's picture of a name is held until the plain copy it stands before comes by
        let mut waiting: Option<Emote> = None;
        let tiles = self.tiles(
            typed,
            &own,
            usage.map(|_| usage_fn),
            season,
            Pool {
                emoji: &emoji,
                ask,
                variants: fetched,
                favorites,
                ..Pool::default()
            },
        );
        for c in tiles {
            if is_variant(&c, fetched) {
                waiting = Some(c.emote.clone());
                continue;
            }
            // the people go after what leads: the exact name, a used name that
            // starts with the typed word, and the room's own emotes
            let jumped = c.matched == law::BUCKET_PREFIX && used(&c.emote.name) > 0.0;
            // an emoji stands with the exact name only when the `:` list lifts it (the law's emoji_exact)
            let lifted =
                c.matched == law::BUCKET_EXACT && (c.tier != law::Tier::Emoji || ask.exact_emoji());
            // "emoji first" keeps every emoji ahead of the emotes the people lead with
            let led = ask.order() != ColonOrder::Emotes && c.tier == law::Tier::Emoji;
            let first = lifted || led || c.tier == law::Tier::Room || jumped;
            if c.tier == law::Tier::Emoji {
                // two names of one glyph are one row: the better ranked name labels it
                let Some(g) = crate::shortcode::glyph(&c.emote.name)
                    .filter(|g| !out.glyphs.iter().any(|(h, _)| h == g))
                else {
                    continue;
                };
                out.glyphs.push((g.to_string(), c.emote.name.clone()));
                let side = if first { &mut out.first } else { &mut out.rest };
                side.push(g.to_string());
                continue;
            }
            if let Some(v) = waiting.take_if(|v| v.name == c.emote.name) {
                let side = if first { &mut out.first } else { &mut out.rest };
                out.alts.push(Alt {
                    first,
                    at: side.len(),
                    emote: v.clone(),
                });
                side.push(v.name);
            }
            let side = if first { &mut out.first } else { &mut out.rest };
            side.push(c.emote.name.clone());
        }
        // a picture whose plain copy is not in the offer (held back, blocked) stands last
        if let Some(v) = waiting {
            out.alts.push(Alt {
                first: false,
                at: out.rest.len(),
                emote: v.clone(),
            });
            out.rest.push(v.name);
        }
        out
    }

    /// the names heatsync's emote search adds to what tab offers for `typed` (`found`: `catalog::parse`),
    /// in the law's order: they go after everything held here, the exact name first, then the more carried.
    /// a name that already means an emote here (the room's, yours, a global, one held back) is never one
    /// of them: typing it sends the copy held here, so a search look-alike is not offered under it. a
    /// blocked picture is left out.
    pub fn found(
        &self,
        typed: &str,
        mine: &[Emote],
        season: Option<crate::seasons::Season>,
        found: &[Emote],
    ) -> Vec<String> {
        if found.is_empty() {
            return Vec::new();
        }
        let own = self.own_for(mine);
        self.tiles(
            typed,
            &own,
            None,
            season,
            Pool {
                found,
                ..Pool::default()
            },
        )
        .into_iter()
        .filter(|c| c.tier == law::Tier::Catalog && c.matched != law::BUCKET_NONE)
        .map(|c| c.emote.name.clone())
        .collect()
    }

    /// the law's offer for `typed` as tiles: one name, one picture, one tile.
    /// a picture the room's send of that name does not carry (your saved copy
    /// under the room's own name, a global your set covers) is not offered, and
    /// a blocked emote is left out. the seam between what leads and the rest is
    /// drawn from what is left, so a dropped copy leaves no hole on either side.
    fn tiles<'a>(
        &'a self,
        typed: &str,
        own: &'a Own<Emote>,
        usage: Option<&'a dyn Fn(&str) -> f64>,
        season: Option<crate::seasons::Season>,
        from: Pool<'a>,
    ) -> Vec<law::Candidate<'a, Emote>> {
        let Pool {
            found,
            emoji,
            ask,
            variants,
            favorites,
        } = from;

        let ctx = law::OfferCtx {
            room: Some(&self.room),
            own,
            globals: &self.globals,
            catalog: found,
            emoji,
            usage,
            pop: None,
            blocked: None,
            suggest_own: true,
            favorites,
            emoji_first: ask.order() == ColonOrder::Emoji,
            emoji_only: ask.order() == ColonOrder::EmojiOnly,
            emoji_exact: ask.exact_emoji(),
            season,
            variants,
        };
        // the box a tab press writes in: this room, no draft picks, nothing of
        // the platform's own to send (a tab word is typed text)
        let send = law::SendCtx {
            room: Some(&self.room),
            legs: &[],
            own,
            globals: &self.globals,
            picks: None,
            fold: false,
            // a tab word is typed text: the room's own copy is what it sends, so no tile is a pin
            season: None,
        };
        law::offer(typed, &ctx, None)
            .into_iter()
            .filter(|c| {
                !crate::block::is_blocked(c.emote)
                    && (c.tier == law::Tier::Emoji || !self.held_back(&c.emote.name))
                    && (is_variant(c, variants) || crate::mark::offered(&send, c.emote))
            })
            .collect()
    }

    /// the refs a heatsync dm ships for `text`, as the server keeps them: `{name: {url, provider, zeroWidth?,
    /// animated?}}`. a dm has no room, so the law's roomless send answers it: your own emotes (`mine`), then
    /// the pooled globals; a channel emote only typed stays text. a platform's own emote is never one (twitch
    /// and kick draw theirs, and a dm reaches neither). the first [`DM_REFS_MAX`] words, in line order.
    pub fn dm_refs(
        &self,
        text: &str,
        mine: &[Emote],
    ) -> serde_json::Map<String, serde_json::Value> {
        self.dm_ship(text, mine).1
    }

    /// [`Self::dm_refs`] and the text that ships with them: a saved emote under a private alias of yours is
    /// sent as its picture's own name (law v9), and the refs are filed under that name. the text is `text`
    /// itself when nothing was rewritten.
    pub fn dm_ship(
        &self,
        text: &str,
        mine: &[Emote],
    ) -> (String, serde_json::Map<String, serde_json::Value>) {
        let own = law::build_own(mine, &[], &[]);
        let ctx = law::SendCtx {
            room: None,
            legs: &[],
            own: &own,
            globals: &self.globals,
            picks: None,
            fold: fold_on(),
            season: None,
        };
        let shipped = law::send_line(text, &ctx);
        let mut out = serde_json::Map::new();
        for w in shipped.sent.split(law::is_space).filter(|w| !w.is_empty()) {
            if out.len() >= DM_REFS_MAX {
                break;
            }
            // a word is filed under its name; `name0` (an overlay) under `name`
            let key = if shipped.refs.contains_key(w) {
                w
            } else {
                w.strip_suffix('0').unwrap_or(w)
            };
            let Some(Ref::Pic(e)) = shipped.refs.get(key) else {
                continue;
            };
            // the provider the picture really is (its address says it, not the claim an inventory kind
            // makes): heatsync's only when heatsync hosts it, an addon's own for a saved copy of its emote
            let provider = match source::provider_of(e) {
                Some(p @ ("heatsync" | "7tv" | "bttv" | "ffz")) => p,
                _ => continue,
            };
            let ok_url = e.url.len() <= 512
                && e.url.starts_with("https://")
                && !e.url.chars().any(|c| c.is_whitespace() || c.is_control());
            if !ok_url || key.chars().count() > DM_REF_NAME_MAX || out.contains_key(key) {
                continue;
            }
            let mut r = serde_json::json!({ "url": e.url, "provider": provider });
            if e.zero_width {
                r["zeroWidth"] = serde_json::json!(true);
            }
            if e.animated {
                r["animated"] = serde_json::json!(true);
            }
            out.insert(key.to_string(), r);
        }
        (shipped.sent, out)
    }

    /// what a line typed in this room ships, by the law's one send: `sent` is the text that goes out (a saved
    /// emote under a private alias of yours is its picture's own name there, law v9) and `refs` the pictures
    /// its words are, each once, filed under the word they carry in `sent`, in line order. `picked` are the
    /// pictures put in the line on purpose. a platform's own emote is the platform's to mark: no ref.
    pub fn ship(&self, text: &str, mine: &[Emote], picked: &[Emote]) -> Line {
        let own = self.own_for(mine);
        let picks: Index<Emote> = picked.iter().map(|e| (e.name.clone(), e.clone())).collect();
        let ctx = law::SendCtx {
            room: Some(&self.room),
            legs: &[],
            own: &own,
            globals: &self.globals,
            picks: (!picks.is_empty()).then_some(&picks),
            fold: fold_on(),
            season: None,
        };
        let shipped = law::send_line(text, &ctx);
        let mut refs: Vec<(String, Emote)> = Vec::new();
        for w in shipped.sent.split(law::is_space).filter(|w| !w.is_empty()) {
            let key = if shipped.refs.contains_key(w) {
                w
            } else {
                w.strip_suffix('0').unwrap_or(w)
            };
            if let Some(Ref::Pic(e)) = shipped.refs.get(key) {
                if !refs.iter().any(|(k, _)| k == key) {
                    refs.push((key.to_string(), (*e).clone()));
                }
            }
        }
        Line {
            sent: shipped.sent,
            refs,
        }
    }

    /// the text kick receives for `text`: kick draws its own emotes only from
    /// `[emote:id:name]`, so a word that means one of this room's kick emotes
    /// goes out in that form. a line that would not fit with them (kick's
    /// 500-character cap) goes out as the plain words it was typed as. a kick
    /// emote with no numeric id (or a name with `]`, `:` or a space in it) can't
    /// be written that way and stays a word.
    pub fn kick_wire(&self, text: &str) -> String {
        let names: Index<Emote> = self
            .room
            .names
            .iter()
            .filter(|(n, e)| {
                // a token is `[emote:id:name]`: the id must be kick's numeric one
                // and the name must not be able to end or split it
                e.provider != "kick"
                    || (!e.id.is_empty()
                        && e.id.bytes().all(|b| b.is_ascii_digit())
                        && !n.contains([']', ':'])
                        && !n.chars().any(char::is_whitespace))
            })
            .map(|(n, e)| (n.clone(), e.clone()))
            .collect();
        let room = Room {
            platform: Platform::Kick,
            channel: String::new(),
            loaded: true,
            names,
        };
        let own = Own::default();
        let ctx = law::SendCtx {
            room: Some(&room),
            legs: &[],
            own: &own,
            globals: &self.globals,
            picks: None,
            fold: fold_on(),
            season: None,
        };
        law::send_line(text, &ctx)
            .wire
            .remove(&Platform::Kick)
            .unwrap_or_else(|| text.to_string())
    }

    pub fn len(&self) -> usize {
        self.room.names.len()
            + self
                .globals
                .keys()
                .filter(|k| !self.room.names.contains_key(*k))
                .count()
    }

    pub fn is_empty(&self) -> bool {
        self.room.names.is_empty() && self.globals.is_empty()
    }
}

/// a pixel effect on an emote layer. BTTV `w!`-style words and FFZ effect words
/// share this vocabulary (the extension's HS_FX). the stretch, mirror and quarter
/// turn add up whatever order they were typed in; the colour looks and the moves
/// keep the order typed (see [`Layer`]); the render half is tui/src/emote/fx.rs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    RotateL, // l!
    RotateR, // r!
    FlipX,   // h! x! / ffzX
    FlipY,   // v! y! / ffzY
    Wide,    // w! / ffzW ffzWide — double width
    Tall,    // ffzTall — double height
    Cursed,  // c! / ffzCursed — grayscale, darker, hard contrast
    Hyper,   // ffzHyper — burnt colour + a fast jitter
    Party,   // p! — half sepia, more colour, the hue going round
    Rainbow, // ffzRainbow — the hue going round
    Shake,   // s! — jitter
    Bounce,  // ffzBounce — squash on the bottom edge
    Jam,     // ffzJam — a wobble
    Slide,   // ffzSlide — side to side
    Arrive,  // ffzArrive — grows in from the left
    Leave,   // ffzLeave — shrinks off to the right
    Spin,    // ffzSpin
}

/// one-letter stack-key codes (stable — keys are cache identities).
const CODES: [(Effect, char); 17] = [
    (Effect::RotateL, 'l'),
    (Effect::RotateR, 'r'),
    (Effect::FlipX, 'x'),
    (Effect::FlipY, 'y'),
    (Effect::Wide, 'w'),
    (Effect::Tall, 't'),
    (Effect::Cursed, 'c'),
    (Effect::Hyper, 'H'),
    (Effect::Party, 'p'),
    (Effect::Rainbow, 'R'),
    (Effect::Shake, 's'),
    (Effect::Bounce, 'b'),
    (Effect::Jam, 'j'),
    (Effect::Slide, 'd'),
    (Effect::Arrive, 'a'),
    (Effect::Leave, 'e'),
    (Effect::Spin, 'o'),
];

/// a modifier word's meaning: an effect, or `z!` (betterttv's zero-space: the
/// extension's overlay reads it as a modifier and draws nothing for it).
#[derive(Clone, Copy)]
enum Tok {
    Fx(Effect),
    Zero,
}

/// the shared word table, the extension's HS_MOD_TOKENS. a word whose second
/// byte is `!` is BTTV-shaped (binds forward); the rest are FFZ (bind backward).
const TOKENS: [(&str, Tok); 25] = [
    ("w!", Tok::Fx(Effect::Wide)),
    ("h!", Tok::Fx(Effect::FlipX)),
    ("v!", Tok::Fx(Effect::FlipY)),
    ("z!", Tok::Zero),
    ("c!", Tok::Fx(Effect::Cursed)),
    ("l!", Tok::Fx(Effect::RotateL)),
    ("r!", Tok::Fx(Effect::RotateR)),
    ("p!", Tok::Fx(Effect::Party)),
    ("s!", Tok::Fx(Effect::Shake)),
    ("x!", Tok::Fx(Effect::FlipX)),
    ("y!", Tok::Fx(Effect::FlipY)),
    ("ffzX", Tok::Fx(Effect::FlipX)),
    ("ffzY", Tok::Fx(Effect::FlipY)),
    ("ffzW", Tok::Fx(Effect::Wide)),
    ("ffzWide", Tok::Fx(Effect::Wide)),
    ("ffzTall", Tok::Fx(Effect::Tall)),
    ("ffzCursed", Tok::Fx(Effect::Cursed)),
    ("ffzHyper", Tok::Fx(Effect::Hyper)),
    ("ffzRainbow", Tok::Fx(Effect::Rainbow)),
    ("ffzBounce", Tok::Fx(Effect::Bounce)),
    ("ffzJam", Tok::Fx(Effect::Jam)),
    ("ffzSlide", Tok::Fx(Effect::Slide)),
    ("ffzArrive", Tok::Fx(Effect::Arrive)),
    ("ffzLeave", Tok::Fx(Effect::Leave)),
    ("ffzSpin", Tok::Fx(Effect::Spin)),
];

/// scales clamp to ±this (extension HS_MOD_MAX_SCALE).
const MAX_SCALE: i32 = 4;
/// colour looks and moves kept per layer, in the order typed. past this a line
/// changes nothing a reader could see (a ninth `c!` on the same emote), and the
/// stack key stays bounded.
const MAX_LOOKS: usize = 8;

impl Effect {
    /// one-letter code used in stack keys.
    pub fn code(self) -> char {
        CODES.iter().find(|(e, _)| *e == self).map_or('?', |c| c.1)
    }

    fn from_code(c: char) -> Option<Effect> {
        CODES.iter().find(|(_, k)| *k == c).map(|c| c.0)
    }

    /// the stretch, mirror and quarter turns: these add up ([`compose`]), the
    /// order they were typed in does not matter.
    pub fn is_geometry(self) -> bool {
        self <= Effect::Tall
    }

    /// motion effects synthesize frames over time, after color.
    pub fn is_motion(self) -> bool {
        self >= Effect::Shake
    }
}

/// composed geometry of a layer's effects, per hsModComposeAll: scale factors
/// multiply and clamp to ±4 (negative = mirrored), rotations add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub sx: i32,
    pub sy: i32,
    /// clockwise degrees, always a multiple of 90 in 0..360.
    pub rot: u32,
}

pub fn compose(fx: &[Effect]) -> Geometry {
    let (mut sx, mut sy, mut rot) = (1i32, 1i32, 0i32);
    for f in fx {
        match f {
            Effect::Wide => sx = sx.saturating_mul(2),
            Effect::Tall => sy = sy.saturating_mul(2),
            Effect::FlipX => sx = -sx,
            Effect::FlipY => sy = -sy,
            Effect::RotateL => rot -= 90,
            Effect::RotateR => rot += 90,
            _ => {}
        }
    }
    Geometry {
        sx: sx.clamp(-MAX_SCALE, MAX_SCALE),
        sy: sy.clamp(-MAX_SCALE, MAX_SCALE),
        rot: rot.rem_euclid(360) as u32,
    }
}

/// hue (degrees) of a 3- or 6-digit hex color, rounded — hsModHexToHue.
fn hex_hue(hex: &str) -> Option<u16> {
    let v: Vec<f64> = match hex.len() {
        3 => hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| (d * 17) as f64 / 255.0))
            .collect::<Option<_>>()?,
        6 => (0..3)
            .map(|i| {
                u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16)
                    .ok()
                    .map(|b| b as f64 / 255.0)
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let (r, g, b) = (v[0], v[1], v[2]);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let mut h = 0.0;
    if d > 0.0 {
        h = if max == r {
            ((g - b) / d) % 6.0
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } * 60.0;
        if h < 0.0 {
            h += 360.0;
        }
    }
    Some(h.round() as u16 % 360)
}

/// a `c!#hex` color token at the start of `s`: (hue, bytes consumed). 6 digits
/// preferred over 3, the `#` optional — the extension's peel regex.
fn color_prefix(s: &str) -> Option<(u16, usize)> {
    let rest = s.strip_prefix("c!")?;
    let (hash, rest) = match rest.strip_prefix('#') {
        Some(r) => (1, r),
        None => (0, rest),
    };
    for n in [6, 3] {
        if let Some(h) = rest
            .get(..n)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Some((hex_hue(h)?, 2 + hash + n));
        }
    }
    None
}

/// longest table token that starts `s`.
fn tok_prefix(s: &str) -> Option<(&'static str, Tok)> {
    TOKENS
        .iter()
        .filter(|(k, _)| s.starts_with(k))
        .max_by_key(|(k, _)| k.len())
        .map(|t| (t.0, t.1))
}

/// a modifier word, read: what it adds and which way it binds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModWord {
    /// the effects in the order typed (`z!` adds none).
    pub fx: Vec<Effect>,
    /// a `c!#hex` tint as a hue turn in degrees; the last one typed wins.
    pub hue: Option<u16>,
    /// BTTV-shaped (its second byte is `!`: `w!`, a tint, a chain led by one):
    /// changes the emote after it first. FFZ words change the one before.
    pub forward: bool,
}

/// a word read as modifiers (hsModClassify): a table token, a tint, or a chain
/// of them with nothing left over (`w!h!ffzX`, `w!c!#888h!`). case is exact and
/// there is no prefix guessing; None for an ordinary word.
pub fn modifier(word: &str) -> Option<ModWord> {
    let b = word.as_bytes();
    if b.len() < 2 || !(b[1] == b'!' || word.starts_with("ffz")) {
        return None;
    }
    let mut m = ModWord {
        forward: b[1] == b'!',
        ..ModWord::default()
    };
    let mut rem = word;
    while !rem.is_empty() {
        if let Some((hue, n)) = color_prefix(rem) {
            m.hue = Some(hue);
            rem = &rem[n..];
        } else if let Some((k, t)) = tok_prefix(rem) {
            if let Tok::Fx(f) = t {
                m.fx.push(f);
            }
            rem = &rem[k.len()..];
        } else {
            return None;
        }
    }
    Some(m)
}

/// a word of a line, as the binding rule sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// nothing there (two spaces in a row).
    Gap,
    Text,
    Emote,
    /// a picture a modifier typed after it changes but one before it never
    /// reaches: an emoji, or a word with a modifier glued on (`Kappaw!`).
    Picture,
    /// a modifier word; `emote`: the room also has an emote of this name.
    Mod {
        emote: bool,
    },
}

/// which emote each modifier word of a line changes: for word i, the index of
/// that emote's word, or None when it stays as typed (a word, or the emote of
/// its name). the extension's hsModSide: a BTTV-shaped word takes the emote
/// after it, an FFZ word the emote before; the other side is the fallback. only
/// modifiers may stand between a modifier and its emote: it never reaches over
/// text. the rule is the site's emote-mods.vectors.json.
pub fn bind(line: &[(Word, &str)]) -> Vec<Option<usize>> {
    let mut out = vec![None; line.len()];
    // the picture a word reaching back would change
    let mut last = None;
    for (i, &(kind, word)) in line.iter().enumerate() {
        match kind {
            Word::Gap => {}
            Word::Text => last = None,
            Word::Emote | Word::Picture => last = Some(i),
            Word::Mod { emote } => {
                let next = (i + 1..line.len())
                    .find(|&j| !matches!(line[j].0, Word::Gap | Word::Mod { .. }))
                    .filter(|&j| line[j].0 == Word::Emote);
                let forward = word.as_bytes().get(1) == Some(&b'!');
                out[i] = if forward {
                    next.or(last)
                } else {
                    last.or(next)
                };
                // unbound, it is what was typed: the emote of its name, or a word
                if out[i].is_none() {
                    last = emote.then_some(i);
                }
            }
        }
    }
    out
}

/// one drawable layer of a stack: an emote image plus ITS OWN effects — a
/// modifier binds to one emote, so `Kappa RainTime w!` widens RainTime only.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub url: String,
    /// the quarter turns, mirrors and stretches as they add up (the turn first,
    /// then mirrors, then doublings), then the colour looks and moves in the
    /// order typed, repeats kept, at most `MAX_LOOKS` of them.
    pub fx: Vec<Effect>,
    /// `c!#hex` tint as a hue-rotate in degrees.
    pub hue: Option<u16>,
}

/// `fx` as one layer keeps it: its geometry added up, then the rest as typed.
fn canonical(fx: &[Effect]) -> Vec<Effect> {
    let g = compose(fx);
    // three quarter turns right are one left
    let mut out = match g.rot / 90 {
        3 => vec![Effect::RotateL],
        n => vec![Effect::RotateR; n as usize],
    };
    if g.sx < 0 {
        out.push(Effect::FlipX);
    }
    if g.sy < 0 {
        out.push(Effect::FlipY);
    }
    let doublings = |s: i32| s.unsigned_abs().trailing_zeros() as usize;
    out.extend(std::iter::repeat_n(Effect::Wide, doublings(g.sx)));
    out.extend(std::iter::repeat_n(Effect::Tall, doublings(g.sy)));
    out.extend(
        fx.iter()
            .copied()
            .filter(|f| !f.is_geometry())
            .take(MAX_LOOKS),
    );
    out
}

impl Layer {
    fn new(url: impl Into<String>) -> Layer {
        Layer {
            url: url.into(),
            fx: Vec::new(),
            hue: None,
        }
    }

    /// one more modifier word on this layer: its effects after the ones already
    /// here, its tint (if any) over the one before.
    fn apply(&mut self, fx: &[Effect], hue: Option<u16>) {
        let mut all = std::mem::take(&mut self.fx);
        all.extend_from_slice(fx);
        self.fx = canonical(&all);
        if hue.is_some() {
            self.hue = hue;
        }
    }

    /// `#codes@hue` key line, if the layer has any effect.
    fn code_line(&self) -> Option<String> {
        if self.fx.is_empty() && self.hue.is_none() {
            return None;
        }
        let mut s = String::from("#");
        s.extend(self.fx.iter().map(|f| f.code()));
        if let Some(h) = self.hue {
            s.push('@');
            s.push_str(&h.to_string());
        }
        Some(s)
    }

    fn set_codes(&mut self, line: &str) {
        let (codes, hue) = match line.split_once('@') {
            Some((c, h)) => (c, h.parse::<u16>().ok().map(|h| h % 360)),
            None => (line, None),
        };
        let fx: Vec<Effect> = codes.chars().filter_map(Effect::from_code).collect();
        self.fx = canonical(&fx);
        self.hue = hue;
    }
}

/// a renderable emote stack: base emote + zero-width overlays, each with its
/// own effects. the key doubles as the render cache identity — each layer's
/// url on its own line, followed by an optional `#codes@hue` line ('\n' and
/// '#'-first lines can't appear in a real url, so the parse back is
/// unambiguous).
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub base: String, // base emote name — the text fallback while loading
    pub layers: Vec<Layer>,
    /// the overlay words typed after the base, as typed (`RainTime`, `fog0`), in order: what a screen with no
    /// pictures says after the base so the line still reads whole. never part of the key.
    pub overlays: Vec<String>,
}

impl Stack {
    fn new(base: &str, layer: Layer) -> Stack {
        Stack {
            base: base.to_string(),
            layers: vec![layer],
            overlays: Vec::new(),
        }
    }

    /// the stack renders at least double width (overlays resize onto the base,
    /// so only the base layer's geometry sets the footprint).
    pub fn wide(&self) -> bool {
        self.layers
            .first()
            .is_some_and(|l| compose(&l.fx).sx.abs() >= 2)
    }

    pub fn key(&self) -> String {
        let mut k = String::new();
        for (i, l) in self.layers.iter().enumerate() {
            if i > 0 {
                k.push('\n');
            }
            k.push_str(&l.url);
            if let Some(c) = l.code_line() {
                k.push('\n');
                k.push_str(&c);
            }
        }
        k
    }
}

/// split a stack key back into its layers (render side).
pub fn split_key(key: &str) -> Vec<Layer> {
    let mut layers: Vec<Layer> = Vec::new();
    for line in key.split('\n') {
        match line.strip_prefix('#') {
            Some(codes) => {
                if let Some(l) = layers.last_mut() {
                    l.set_codes(codes);
                }
            }
            None => layers.push(Layer::new(line)),
        }
    }
    layers
}

/// the emote refs one message carries: its own name → url bindings, built from
/// the relay's `hsEmotes`, twitch's `emotes` tag and kick's `[emote:id:name]`
/// tokens. outrank the channel set when parsed (see [`segments_with`]).
pub fn ref_set(refs: &[Emote]) -> EmoteSet {
    EmoteSet::from_list(refs.iter().cloned())
}

impl EmoteSet {
    /// the refs this set was built from, as given: a line's own, to keep with it (the mentions log).
    pub fn refs_list(&self) -> Vec<Emote> {
        self.owner.iter().chain(&self.channel).cloned().collect()
    }

    /// a line's ref set plus more refs (a sender's 7tv personal emotes, which
    /// arrive after the line did). a name the line already carries keeps its
    /// own ref, so what the sender's app shipped is never replaced.
    pub fn with_refs(&self, extra: impl IntoIterator<Item = Emote>) -> EmoteSet {
        let mut all: Vec<Emote> = self.owner.iter().chain(&self.channel).cloned().collect();
        for e in extra {
            if !all.iter().any(|o| o.name == e.name) {
                all.push(e);
            }
        }
        EmoteSet::from_list(all)
    }

    /// a line's ref set plus the picks another set holds (the stand-in of a line you sent holds the
    /// emotes picked in it, and its echo keeps them): [`Self::with_picks`] of them. `None` when `other`
    /// holds no pick, so a line with none is left as it came.
    pub fn with_picks_of(&self, other: &EmoteSet) -> Option<EmoteSet> {
        let picks: Vec<Emote> = other
            .owner
            .iter()
            .chain(&other.channel)
            .filter(|e| e.kind == RefKind::Pick)
            .cloned()
            .collect();
        (!picks.is_empty()).then(|| self.with_picks(&picks))
    }

    /// a line's ref set plus its sender's picks, filed apart from the line (an emote ticket's): a pick
    /// takes its word from a server guess ([`RefKind::Sender`]), never from what the line itself carries.
    pub fn with_picks(&self, picks: &[Emote]) -> EmoteSet {
        let mut all: Vec<Emote> = self
            .owner
            .iter()
            .chain(&self.channel)
            .filter(|o| {
                !matches!(o.kind, RefKind::Sender | RefKind::Personal)
                    || !picks.iter().any(|p| p.name == o.name)
            })
            .cloned()
            .collect();
        for e in picks {
            if !all.iter().any(|o| o.name == e.name) {
                all.push(e.clone());
            }
        }
        EmoteSet::from_list(all)
    }
}

/// one per-message ref, or None when the name can't be a chat word or the url
/// isn't a plain https link — this is the trust boundary for relay-supplied
/// emotes (a url ends up fetched by the renderer).
pub fn msg_ref(name: &str, url: &str, provider: &str, zero_width: bool) -> Option<Emote> {
    let name = crate::sanitize::clean(name);
    let ok_url = url.len() <= 512
        && url.starts_with("https://")
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if name.is_empty() || name.chars().any(char::is_whitespace) || !ok_url {
        return None;
    }
    Some(Emote {
        name,
        url: url.to_string(),
        provider: crate::sanitize::clean(provider),
        id: String::new(),
        animated: false,
        zero_width,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    })
}

fn push_ref(out: &mut Vec<Emote>, e: Option<Emote>) {
    if let Some(e) = e {
        if !out.iter().any(|o| o.name == e.name) {
            out.push(e);
        }
    }
}

/// twitch's IRC `emotes` tag (`id:start-end,start-end/id2:…`) → refs, naming
/// each emote by the text it covers. positions count unicode code points, not
/// bytes or utf-16 units. a span that is out of range or crosses a space (the
/// relay altered the text under the positions) is skipped, never guessed.
pub fn twitch_native(tag: &str, text: &str) -> Vec<Emote> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    for part in tag.split('/') {
        let Some((id, pos)) = part.split_once(':') else {
            continue;
        };
        let Some((s, e)) = pos
            .split(',')
            .next()
            .and_then(|p| p.split_once('-'))
            .and_then(|(s, e)| Some((s.parse::<usize>().ok()?, e.parse::<usize>().ok()?)))
        else {
            continue;
        };
        if s > e || e >= chars.len() {
            continue;
        }
        let name: String = chars[s..=e].iter().collect();
        push_ref(&mut out, twitch_ref(&name, id));
    }
    out
}

/// twitch's own emote `id`, named `name` on a line: a pick drawn from twitch's cdn. None for an id
/// that is not alnum / `_` (v2 ids like `emotesv2_abc`): anything else would smuggle path or query
/// bits into the url.
pub fn twitch_ref(name: &str, id: &str) -> Option<Emote> {
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let url = format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0");
    msg_ref(name, &url, "twitch", false).map(Emote::into_pick)
}

/// kick's inline `[emote:ID:name]` tokens → the text with each token replaced
/// by its name (spaced off from neighbors so they read as words) + refs to
/// kick's cdn. a malformed token is left as typed.
pub fn kick_native(text: &str) -> (String, Vec<Emote>) {
    const OPEN: &str = "[emote:";
    let mut out = String::with_capacity(text.len());
    let mut refs = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(OPEN) {
        out.push_str(&rest[..i]);
        let after = &rest[i + OPEN.len()..];
        let token = after.split_once(']').and_then(|(body, tail)| {
            let (id, name) = body.split_once(':')?;
            let url = format!("https://files.kick.com/emotes/{id}/fullsize");
            let ok = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
            ok.then(|| {
                msg_ref(name, &url, "kick", false).map(|mut e| {
                    // the id is what a send writes back into the token
                    e.id = id.to_string();
                    (e.into_pick(), tail)
                })
            })?
        });
        match token {
            Some((e, tail)) => {
                if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                    out.push(' ');
                }
                out.push_str(&e.name);
                if tail.chars().next().is_some_and(|c| !c.is_whitespace()) {
                    out.push(' ');
                }
                push_ref(&mut refs, Some(e));
                rest = tail;
            }
            None => {
                out.push_str(OPEN);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, refs)
}

/// youtube's image-only emoji (its own and a channel's member emoji): the relay writes each into the
/// text as its `:shortcut:` and lists `(shortcut, picture url)` beside the line. each becomes a ref by
/// its shortcut, spaced off from its neighbours so it reads as a word. an entry that is not a
/// `:shortcut:` with a plain https picture stays text. standard emoji come as their own characters.
/// the list says which shortcuts are in the line, not where: a shortcut is one picture (the first
/// listed), and the same letters typed as text draw as it too.
pub fn yt_emoji(text: &str, list: &[(String, String)]) -> (String, Vec<Emote>) {
    let mut refs = Vec::new();
    let mut text = text.to_string();
    for (alt, url) in list {
        let shortcut =
            alt.len() > 2 && alt.len() <= 100 && alt.starts_with(':') && alt.ends_with(':');
        let Some(e) = msg_ref(alt, url, "youtube", false).filter(|_| shortcut) else {
            continue;
        };
        if refs.iter().any(|r: &Emote| r.name == e.name) {
            continue;
        }
        text = word_off(&text, &e.name);
        refs.push(e.into_pick());
    }
    (text, refs)
}

/// `text` with every `name` in it a word of its own: a space put between it and a neighbour that
/// touches it.
fn word_off(text: &str, name: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(i) = rest.find(name) {
        out.push_str(&rest[..i]);
        if !out.is_empty() && !out.ends_with(char::is_whitespace) {
            out.push(' ');
        }
        out.push_str(name);
        rest = &rest[i + name.len()..];
        if rest.chars().next().is_some_and(|c| !c.is_whitespace()) {
            out.push(' ');
        }
    }
    out.push_str(rest);
    out
}

/// a laid-out chunk of a message: literal text, or an emote stack.
#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    Text(String),
    Stack(Stack),
}

/// a line's own refs, sorted into the law's tiers: what the line carries (a
/// platform's mark, a shipped pick, a taken-down pick) and what the relay
/// matched from the sender's inventory.
struct LineView<'a> {
    picks: HashMap<String, Ref<'a, Emote>>,
    sender: Own<Emote>,
    /// "show heatsync emotes" (see [`set_inventory`]): false reads the room without its owner's uploads
    all: bool,
}

impl<'a> LineView<'a> {
    fn new(refs: &'a EmoteSet, all: bool) -> LineView<'a> {
        let mut picks = HashMap::new();
        let mut sender = Own::default();
        // "show heatsync emotes" off: of what the line carries, only the platform's own marks and the
        // sender's 7tv personal emotes; a word with nothing left reads from the room and the globals
        for e in refs.room.names.values().chain(refs.globals.values()) {
            match e.kind {
                RefKind::Pick
                    if all || matches!(e.provider.as_str(), "twitch" | "kick" | "youtube") =>
                {
                    picks.insert(e.name.clone(), Ref::Pic(e));
                }
                RefKind::Gone if all => {
                    picks.insert(e.name.clone(), Ref::Gone);
                }
                RefKind::Sender if all => {
                    sender.inventory.insert(e.name.clone(), e.clone());
                }
                RefKind::Personal => {
                    sender.inventory.insert(e.name.clone(), e.clone());
                }
                RefKind::Pick | RefKind::Gone | RefKind::Sender => {}
            }
        }
        LineView { picks, sender, all }
    }
}

/// name → emote by the emote law, for one line: its own picks and platform
/// marks, then the room's emote, then the sender's inventory emote, then a
/// global. a loading room is empty and borrows nothing. every word goes
/// through `law::read_word`; there is no second order here.
struct Lookup<'a> {
    set: &'a EmoteSet,
    view: &'a LineView<'a>,
    /// the case-insensitive reading is on (see [`set_fold`]).
    fold: bool,
}

impl<'a> Lookup<'a> {
    fn ctx(&self) -> law::ReadCtx<'a, 'a, Emote> {
        let (set, view): (&'a EmoteSet, &'a LineView<'a>) = (self.set, self.view);
        law::ReadCtx {
            room: Some(set.room_read(view.all)),
            refs: Some(&view.picks),
            sender: Some(&view.sender),
            globals: &set.globals,
            fold: self.fold,
        }
    }

    /// one exact spelling (no overlay reading): what the modifier scans and the
    /// block keys ask. a taken-down pick has no emote to give.
    fn get(&self, name: &str) -> Option<&'a Emote> {
        law::read_exact(name, &self.ctx(), false)
            .and_then(|(e, _)| e)
            .and_then(shown)
    }
}

/// an emote word resolved to a layer's worth of data.
struct Resolved<'a> {
    emote: &'a Emote,
    /// stacks onto the previous emote instead of starting a new one.
    overlay: bool,
    /// a modifier glued onto the word (`Kappaw!`, `Kappac!#888`).
    glued: ModWord,
}

/// word → emote by the law: a literal name always wins, then the 7tv `Name0`
/// overlay convention (only when no emote is literally named `Name0`).
fn resolve<'a>(word: &str, look: &Lookup<'a>) -> Option<Resolved<'a>> {
    // a taken-down pick is plain text and nothing else.
    let hit = law::read_word(word, &look.ctx())?;
    hit.emote.and_then(shown).map(|emote| Resolved {
        emote,
        overlay: hit.overlay,
        glued: ModWord::default(),
    })
}

/// a word that is no emote but an emote with one modifier glued on, the space
/// eaten by whatever sent it (the extension's inline suffix): `Kappaw!`,
/// `KappaffzX`, `Kappac!#888`. one table token (the longest that fits first)
/// or one tint, never a chain, and the name before it is at least two letters
/// and an emote by the law.
fn glued<'a>(word: &str, look: &Lookup<'a>) -> Option<Resolved<'a>> {
    // every modifier spelling has a `!` or an `ffz` — skip the scans for the
    // (vast majority) plain words.
    if !word.contains('!') && !word.contains("ffz") {
        return None;
    }
    let with = |base: &str, glued: ModWord| {
        let e = look.get(base)?;
        Some(Resolved {
            emote: e,
            overlay: e.zero_width,
            glued,
        })
    };
    let mut toks: Vec<&(&str, Tok)> = TOKENS.iter().collect();
    toks.sort_by_key(|t| std::cmp::Reverse(t.0.len()));
    for &&(k, t) in &toks {
        let Some(base) = word.strip_suffix(k).filter(|b| b.chars().count() >= 2) else {
            continue;
        };
        let fx = match t {
            Tok::Fx(f) => vec![f],
            Tok::Zero => Vec::new(),
        };
        if let Some(r) = with(
            base,
            ModWord {
                fx,
                ..ModWord::default()
            },
        ) {
            return Some(r);
        }
    }
    // `name` + `c!` + an optional `#` + three or six hex digits, the shortest name first
    for (i, _) in word.char_indices().skip(1) {
        let (base, rest) = word.split_at(i);
        let Some((hue, _)) = color_prefix(rest).filter(|(_, n)| *n == rest.len()) else {
            continue;
        };
        let tint = ModWord {
            hue: Some(hue),
            ..ModWord::default()
        };
        // the extension reads the first split whose tail is a whole tint, and only that one
        return with(base, tint);
    }
    None
}

/// an emote to draw: a hidden placeholder ([`crate::cw::hidden`], a taken-down pick) is a word held, not a picture.
fn shown(e: &Emote) -> Option<&Emote> {
    (e.kind != RefKind::Gone).then_some(e)
}

/// the emotes a line names by their literal word (refs first, then the set) —
/// blocked ones included, so a block key can still be aimed at them. in order,
/// each exact emote once.
pub fn emotes_in(content: &str, set: &EmoteSet, refs: &EmoteSet) -> Vec<Emote> {
    let view = LineView::new(refs, inventory_on());
    let look = Lookup {
        set,
        view: &view,
        fold: false,
    };
    let mut out: Vec<Emote> = Vec::new();
    for w in content.split_whitespace() {
        if let Some(e) = look.get(w) {
            if !out.iter().any(|o| o.url == e.url) {
                out.push(e.clone());
            }
        }
    }
    out
}

/// an emoji with the emoji laid on it (`🔥 🌐0`: the globe on the fire), as the row stacks them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiStack {
    pub base: String,
    pub over: Vec<String>,
}

/// the emoji stacks of a line: an emoji with `0` overlays glued after emoji that follow it, in order. an
/// overlay with no emoji before it is drawn inline as an emoji and makes no stack, and a base is an emoji
/// only (an emote's overlay is a [`Stack`]'s layer). the row draws a stack as the pair side by side.
pub fn emoji_stacks(content: &str) -> Vec<EmojiStack> {
    let mut out: Vec<EmojiStack> = Vec::new();
    // the base the next overlay lands on
    let mut cur: Option<EmojiStack> = None;
    let mut flush = |cur: &mut Option<EmojiStack>| {
        if let Some(s) = cur.take().filter(|s| !s.over.is_empty()) {
            out.push(s);
        }
    };
    for w in content.split_whitespace() {
        if let Some(e) = crate::only::emoji_overlay(w) {
            match cur.as_mut() {
                Some(s) => s.over.push(e.to_string()),
                // a lone overlay is the base of the next
                None => {
                    cur = Some(EmojiStack {
                        base: e.to_string(),
                        over: Vec::new(),
                    })
                }
            }
        } else if crate::only::emoji_run(w).is_some() {
            flush(&mut cur);
            cur = Some(EmojiStack {
                base: w.to_string(),
                over: Vec::new(),
            });
        } else {
            flush(&mut cur);
        }
    }
    flush(&mut cur);
    out
}

/// parse message text into text + emote-stack segments, the way the
/// extension's overlay draws a line:
///   - zero-width emotes overlay the preceding base (`GAMBA notL`), and so does
///     the `Name0` overlay convention
///   - modifier words change the emote [`bind`] names and leave the line:
///     BTTV-shaped words (`w!`, `c!#hex`, a chain led by one) the next emote,
///     FFZ words (`ffzX`) the last layer of the stack before them (an overlay,
///     not the base), each falling back to the other side; never over text
///   - an emoji takes a modifier typed after it (the word leaves the line; a
///     text cell has no picture to change), and is never reached for ahead
///   - a modifier glued onto an emote's name (`Kappaw!`, `Kappac!#888`)
///
/// a modifier with no emote on either side is what was typed: the emote of that
/// name (betterttv's own `p!` picture, a room's `ffzX`), else a word. adjacent
/// text words coalesce single-spaced. input is assumed already sanitized.
pub fn segments(content: &str, set: &EmoteSet) -> Vec<Segment> {
    segments_with(content, set, &EmoteSet::new())
}

/// a word of a line, read once.
enum Read<'a> {
    /// a modifier word, and the emote of its name if the line has one.
    Mod(ModWord, Option<Resolved<'a>>),
    Emote(Resolved<'a>),
    Glued(Resolved<'a>),
    Emoji,
    Text,
}

/// [`segments`] with a per-message ref set that outranks `set` — see `Lookup`.
pub fn segments_with(content: &str, set: &EmoteSet, refs: &EmoteSet) -> Vec<Segment> {
    segments_fold(content, set, refs, fold_on())
}

/// [`segments_with`] with the case reading given, not read from the setting.
pub fn segments_fold(content: &str, set: &EmoteSet, refs: &EmoteSet, fold: bool) -> Vec<Segment> {
    segments_read(content, set, refs, fold, inventory_on())
}

/// [`segments_fold`] with "show heatsync emotes" given (`all`), not read from the switch.
pub fn segments_read(
    content: &str,
    set: &EmoteSet,
    refs: &EmoteSet,
    fold: bool,
    all: bool,
) -> Vec<Segment> {
    read_ranged(content, set, refs, fold, all)
        .into_iter()
        .map(|(seg, _)| seg)
        .collect()
}

/// the stacks of a line with the bytes of `content` each one stands on: its base word, the words bound
/// to it (a modifier before or after) and every overlay laid on it. the box draws a stack in place of
/// exactly these bytes. in order, and each range is whole words.
pub fn stack_ranges(
    content: &str,
    set: &EmoteSet,
    refs: &EmoteSet,
) -> Vec<(std::ops::Range<usize>, Stack)> {
    read_ranged(content, set, refs, fold_on(), inventory_on())
        .into_iter()
        .filter_map(|(seg, at)| match seg {
            Segment::Stack(s) => Some((at, s)),
            Segment::Text(_) => None,
        })
        .collect()
}

/// [`segments_read`] with the bytes each segment stands on (a text segment's are empty).
fn read_ranged(
    content: &str,
    set: &EmoteSet,
    refs: &EmoteSet,
    fold: bool,
    all: bool,
) -> Vec<(Segment, std::ops::Range<usize>)> {
    let view = LineView::new(refs, all);
    let look = Lookup {
        set,
        view: &view,
        fold,
    };
    let words: Vec<&str> = content.split_whitespace().collect();
    // where each word stands in `content`
    let at: Vec<std::ops::Range<usize>> = words
        .iter()
        .map(|w| {
            let from = w.as_ptr() as usize - content.as_ptr() as usize;
            from..from + w.len()
        })
        .collect();
    let reads: Vec<Read> = words
        .iter()
        .map(|&w| {
            if let Some(m) = modifier(w) {
                Read::Mod(m, resolve(w, &look))
            } else if let Some(r) = resolve(w, &look) {
                Read::Emote(r)
            } else if let Some(r) = glued(w, &look) {
                Read::Glued(r)
            } else if crate::only::emoji_run(w).is_some() || crate::only::emoji_overlay(w).is_some()
            {
                Read::Emoji
            } else {
                Read::Text
            }
        })
        .collect();
    let kinds: Vec<(Word, &str)> = reads
        .iter()
        .zip(&words)
        .map(|(r, &w)| {
            let kind = match r {
                Read::Mod(_, e) => Word::Mod { emote: e.is_some() },
                Read::Emote(_) => Word::Emote,
                Read::Glued(_) | Read::Emoji => Word::Picture,
                Read::Text => Word::Text,
            };
            (kind, w)
        })
        .collect();
    let to = bind(&kinds);

    let mut out: Vec<(Segment, std::ops::Range<usize>)> = Vec::new();
    let mut text = String::new();
    let push_text = |text: &mut String, w: &str| {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(w);
    };
    // the last word drawn was an emoji: a `0` overlay after it lays on it
    let mut on_emoji = false;
    // the last emoji word's place: the base an overlay may lay on
    let mut emoji_at = 0..0;
    for (i, (read, &word)) in reads.iter().zip(&words).enumerate() {
        // the word just before this one was an emoji: an overlay emote lays on it as it does on an emote
        let after_emoji = on_emoji;
        if !matches!(read, Read::Emoji) {
            on_emoji = false;
        }
        let r = match read {
            // a bound modifier changed its emote: it is not on the line
            Read::Mod(..) if to[i].is_some() => continue,
            Read::Mod(_, Some(r)) | Read::Emote(r) | Read::Glued(r) => r,
            Read::Mod(_, None) | Read::Text => {
                push_text(&mut text, word);
                continue;
            }
            // an emoji with a 0 glued after it is drawn as the emoji (the overlay marker is not a word); on
            // an emoji base it sits against it, for a cell can hold one glyph and the pair reads as laid on
            Read::Emoji => {
                let over = crate::only::emoji_overlay(word);
                if over.is_some() && on_emoji && !text.is_empty() {
                    text.push_str(over.unwrap_or(word));
                } else {
                    push_text(&mut text, over.unwrap_or(word));
                }
                on_emoji = true;
                emoji_at = at[i].clone();
                continue;
            }
        };
        // a blocked emote is hidden outright: its word, and the modifiers that
        // changed it, vanish — the exact emote only, never the name.
        if crate::block::is_blocked(r.emote) {
            continue;
        }
        let mut layer = Layer::new(r.emote.url.clone());
        layer.apply(&r.glued.fx, r.glued.hue);
        // the words bound to this one, in the order typed; the stack stands on them too
        let mut here = at[i].clone();
        for (k, _) in to.iter().enumerate().filter(|(_, t)| **t == Some(i)) {
            if let Read::Mod(m, _) = &reads[k] {
                layer.apply(&m.fx, m.hue);
                here = here.start.min(at[k].start)..here.end.max(at[k].end);
            }
        }
        if r.overlay && text.is_empty() {
            if let Some((Segment::Stack(s), span)) = out.last_mut() {
                s.layers.push(layer);
                s.overlays.push(word.to_string());
                *span = span.start.min(here.start)..span.end.max(here.end);
                continue;
            }
        }
        // an overlay right after one emoji lays on it: the emoji is the base of the stack, the words
        // before it stay text. two emoji glued by a `0` are not one base: the overlay draws inline
        if r.overlay && after_emoji {
            let (head, base) = text.rsplit_once(' ').unwrap_or(("", &text));
            if crate::only::emoji_run(base) == Some(1) {
                let (head, base) = (head.to_string(), base.to_string());
                text.clear();
                if !head.is_empty() {
                    out.push((Segment::Text(head), 0..0));
                }
                let mut stack = Stack::new(&base, Layer::new(crate::emoji::layer_url(&base)));
                stack.layers.push(layer);
                stack.overlays.push(word.to_string());
                let span = emoji_at.start.min(here.start)..emoji_at.end.max(here.end);
                out.push((Segment::Stack(stack), span));
                continue;
            }
        }
        if !text.is_empty() {
            out.push((Segment::Text(std::mem::take(&mut text)), 0..0));
        }
        out.push((Segment::Stack(Stack::new(&r.emote.name, layer)), here));
    }
    if !text.is_empty() {
        out.push((Segment::Text(text), 0..0));
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_differs_only_in_case_is_an_emote_only_with_the_case_reading_on() {
        let set = EmoteSet::from_list([e("Pepega")]);
        let kinds = |fold: bool| -> Vec<bool> {
            segments_fold("pepega Pepega PEPEGA", &set, &EmoteSet::new(), fold)
                .iter()
                .map(|g| matches!(g, Segment::Stack(_)))
                .collect()
        };
        // off: the exact spelling alone is the emote (the words around it coalesce as text)
        assert_eq!(kinds(false), [false, true, false]);
        // on: all three are, as the site draws them
        assert_eq!(kinds(true), [true, true, true]);
        // the setting itself starts off
        assert!(!fold_on());
    }

    #[test]
    fn a_live_7tv_edit_rebuilds_the_room_by_the_law_and_keeps_its_set_id() {
        let resp: EmoteSetResponse =
            serde_json::from_str(r#"{"emotes":[],"seventvEmoteSetId":"01SET"}"#).unwrap();
        assert_eq!(resp.seventv_set.as_deref(), Some("01SET"));
        let odd: EmoteSetResponse =
            serde_json::from_str(r#"{"emotes":[],"seventvEmoteSetId":7}"#).unwrap();
        assert!(
            odd.seventv_set.is_none(),
            "an odd field never fails the answer"
        );
        let stv = |name: &str, id: &str| Emote {
            id: id.into(),
            ..e(name)
        };
        let bttv = Emote {
            provider: "bttv".into(),
            ..e("Pog")
        };
        let stray = Emote {
            provider: "heatsync".into(),
            ..e("Stray")
        };
        let mut room = EmoteSet::from_parts(Vec::new(), vec![bttv, stv("Old", "S1"), stray]);
        room.set_stv(Some("01SET"));
        let d = crate::stvlive::Delta {
            add: vec![stv("Pog", "S2")],
            remove: vec!["S1".into()],
            ..Default::default()
        };
        let (next, said) = room.stv_edited(&d).unwrap();
        assert_eq!(said.len(), 2);
        assert_eq!(
            next.get("Pog").unwrap().provider,
            "7tv",
            "7tv outranks bttv, as the law says"
        );
        assert!(next.get("Old").is_none());
        assert!(
            next.get("Stray").is_some(),
            "a stray row stays the owner tier"
        );
        assert_eq!(next.stv(), Some("01SET"));
        assert!(next.stv_edited(&d).is_none(), "heard twice changes nothing");
        room.set_stv(Some("../x"));
        assert!(room.stv().is_none());
    }

    #[test]
    fn heatsync_emotes_off_draws_nothing_that_came_through_heatsync() {
        let from = |provider: &str, name: &str, kind: RefKind| Emote {
            provider: provider.into(),
            url: format!("https://{provider}/{name}"),
            kind,
            ..e(name)
        };
        // the owner's upload took "Pog" from the room's 7tv copy; "Mine" is the owner's only
        let room = EmoteSet::from_parts(
            vec![
                from("heatsync", "Pog", RefKind::Sender),
                from("heatsync", "Mine", RefKind::Sender),
            ],
            vec![from("7tv", "Pog", RefKind::Sender)],
        );
        let refs = EmoteSet::from_list([
            from("twitch", "Kappa", RefKind::Pick),
            from("heatsync", "Picked", RefKind::Pick),
            from("heatsync", "Guess", RefKind::Sender),
            from("7tv", "Own7tv", RefKind::Personal),
        ]);
        let text = "Pog Mine Kappa Picked Guess Own7tv";
        let urls = |all: bool| -> Vec<String> {
            segments_read(text, &room, &refs, false, all)
                .iter()
                .flat_map(|g| match g {
                    Segment::Stack(s) => vec![s.layers[0].url.clone()],
                    Segment::Text(t) => t.split_whitespace().map(|w| format!("text:{w}")).collect(),
                })
                .collect()
        };
        assert_eq!(
            urls(true),
            [
                "https://heatsync/Pog",
                "https://heatsync/Mine",
                "https://twitch/Kappa",
                "https://heatsync/Picked",
                "https://heatsync/Guess",
                "https://7tv/Own7tv"
            ]
        );
        assert_eq!(
            urls(false),
            [
                "https://7tv/Pog",
                "text:Mine",
                "https://twitch/Kappa",
                "text:Picked",
                "text:Guess",
                "https://7tv/Own7tv"
            ],
            "the room's own copy again, the platform's mark and the personal emote stay"
        );
        assert!(inventory_on(), "the switch starts on");
    }

    #[test]
    fn a_season_the_server_sends_is_read_and_absent_means_none() {
        let json = r#"{"emotes":[
            {"name":"PepeSad","url":"u","provider":"7tv","id":"a","season":"christmas"},
            {"name":"Pepe","url":"u","provider":"7tv","id":"b"},
            {"name":"Boo","url":"u","provider":"7tv","id":"c","season":null}]}"#;
        let resp: EmoteSetResponse = serde_json::from_str(json).unwrap();
        let got: Vec<_> = resp.emotes.iter().map(|e| e.season).collect();
        assert_eq!(got, [Some(crate::seasons::Season::Christmas), None, None]);
    }

    #[test]
    fn a_season_leads_inside_the_bucket_and_off_changes_nothing() {
        use crate::seasons::Season;
        let mut tagged = e("PepeSad");
        tagged.season = Some(Season::Christmas);
        let set = EmoteSet::from_list([
            e("Pepe"),
            e("PepeHappy"),
            e("PepeXmas"),
            e("pepexmas"),
            tagged,
        ]);
        let off = set.offer_with("pe", None, &[], None).first;
        assert_eq!(off, set.offer("pe").first, "no season = today's list");
        let dec = set
            .offer_with("pe", None, &[], Some(Season::Christmas))
            .first;
        assert_eq!(
            dec,
            ["PepeSad", "PepeXmas", "pepexmas", "Pepe", "PepeHappy"],
            "the tag and the name rule lead; the rest keep their order"
        );
        let oct = set
            .offer_with("pe", None, &[], Some(Season::Halloween))
            .first;
        assert_eq!(oct, off, "another season lifts nothing here");
        let exact = set
            .offer_with("pepe", None, &[], Some(Season::Christmas))
            .first;
        assert_eq!(
            exact[..3],
            ["PepeXmas", "pepexmas", "Pepe"],
            "the season's twins of the word lead the exact name"
        );
        let plain = set.offer_with("pepe", None, &[], None).first;
        assert_eq!(plain[0], "Pepe", "no season: the exact name stays first");
    }

    fn e(name: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://cdn/{name}.webp"),
            provider: "7tv".into(),
            id: name.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn zw(name: &str) -> Emote {
        Emote {
            zero_width: true,
            ..e(name)
        }
    }

    fn native(name: &str, provider: &str) -> Emote {
        Emote {
            url: format!("https://native/{name}"),
            provider: provider.into(),
            ..e(name)
        }
        .into_pick()
    }

    /// the standard cast: bases, an overlay, a literal `Name0`.
    fn cast() -> EmoteSet {
        EmoteSet::from_list([
            e("KEKW"),
            e("GAMBA"),
            e("Kappa"),
            e("Keepo"),
            e("lerolero"),
            zw("notL"),
        ])
    }

    /// compact view of a parse: stacks as `base+overlay` with `[codes@hue]`
    /// per layer, text in quotes, segments space-joined.
    fn show_with(msg: &str, set: &EmoteSet, refs: &EmoteSet) -> String {
        segments_with(msg, set, refs)
            .iter()
            .map(|s| match s {
                Segment::Text(t) => format!("'{t}'"),
                Segment::Stack(st) => st
                    .layers
                    .iter()
                    .map(|l| {
                        let name = l.url.rsplit('/').next().unwrap();
                        let name = name.strip_suffix(".webp").unwrap_or(name);
                        let codes = l.code_line().unwrap_or_default();
                        match codes.strip_prefix('#') {
                            Some(c) => format!("{name}[{c}]"),
                            None => name.to_string(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("+"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn show(msg: &str) -> String {
        show_with(msg, &cast(), &EmoteSet::new())
    }

    #[track_caller]
    fn table(cases: &[(&str, &str)]) {
        for (input, want) in cases {
            assert_eq!(show(input), *want, "input: {input}");
        }
    }

    #[test]
    fn channel_emote_overrides_global_regardless_of_arrival_order() {
        // globals landed first
        let mut set = EmoteSet::new();
        let mut globals = EmoteSet::from_list([e("Kappa")]);
        globals.mark_global();
        set.merge(globals.clone());
        set.merge(EmoteSet::from_list([Emote {
            provider: "bttv".into(),
            ..e("Kappa")
        }]));
        assert_eq!(set.get("Kappa").unwrap().provider, "bttv");
        // channel set landed first
        let mut set = EmoteSet::from_list([Emote {
            provider: "bttv".into(),
            ..e("Kappa")
        }]);
        set.merge(globals);
        assert_eq!(set.get("Kappa").unwrap().provider, "bttv");
        assert_eq!(set.len(), 1);
    }

    /// an emote the sender's inventory brought along, not a platform token.
    fn sender(name: &str) -> Emote {
        Emote {
            url: format!("https://sender/Sender{name}.webp"),
            provider: "heatsync".into(),
            ..e(name)
        }
    }

    #[test]
    fn a_senders_inventory_emote_gives_way_to_the_room() {
        // the room says Pog is the 7tv one; the sender's own Pog is only the
        // tier below the room (law: room, then the sender's, then globals).
        let room = EmoteSet::from_list([e("Pog")]);
        let refs = ref_set(&[sender("Pog")]);
        assert_eq!(show_with("Pog", &room, &refs), "Pog");
    }

    #[test]
    fn a_personal_emote_added_to_a_line_draws_over_the_room_but_not_over_the_lines_own_pick() {
        let room = EmoteSet::from_list([e("Pog")]);
        let personal = || vec![picked("Pog", "personal"), picked("Kek", "personal")];
        // arrives after the line did: the sender's own set beats the room
        let line = ref_set(&[]).with_refs(personal());
        assert_eq!(show_with("Pog", &room, &line), "personal");
        // a pick the line shipped keeps its word, and adding twice changes nothing
        let shipped = ref_set(&[picked("Pog", "shipped")]);
        let line = shipped.with_refs(personal()).with_refs(personal());
        assert_eq!(show_with("Pog", &room, &line), "shipped");
        assert_eq!(show_with("Kek", &room, &line), "personal");
        assert_eq!(line.len(), 2);
        // a line with no refs of its own still works
        assert_eq!(EmoteSet::none().with_refs([]).len(), 0);
    }

    #[test]
    fn a_platform_token_still_beats_the_room() {
        let room = EmoteSet::from_list([e("Pog")]);
        let refs = ref_set(&[sender("Pog").into_pick()]);
        assert_eq!(show_with("Pog", &room, &refs), "SenderPog");
    }

    /// what a line draws, as a list of the picture each word shows (`name` of
    /// the url's last segment) or the word itself in quotes when it stays text.
    fn drawn(line: &str, room: &EmoteSet, refs: &[Emote]) -> String {
        show_with(line, room, &ref_set(refs))
    }

    fn picked(name: &str, tag: &str) -> Emote {
        Emote {
            url: format!("https://pick/{tag}.webp"),
            provider: "7tv".into(),
            ..e(name)
        }
        .into_pick()
    }

    #[test]
    fn a_pick_the_sender_shipped_beats_the_room_and_a_global() {
        // vector: "a line's own pick beats the room" — read through the real
        // drawing path, not the law helper
        let room = EmoteSet::from_list([e("Pog")]);
        assert_eq!(
            drawn("Pog", &room, &[picked("Pog", "TheirPog")]),
            "TheirPog"
        );
        let mut globals = EmoteSet::from_global_list([e("Pog")]);
        assert_eq!(
            drawn("Pog", &globals, &[picked("Pog", "TheirPog")]),
            "TheirPog"
        );
        // the same name from the relay's inventory match gives way to the room
        assert_eq!(drawn("Pog", &room, &[sender("Pog")]), "Pog");
        globals.merge(room);
        assert_eq!(drawn("Pog", &globals, &[sender("Pog")]), "Pog");
    }

    #[test]
    fn a_taken_down_pick_is_text_never_a_look_alike() {
        let room = EmoteSet::from_list([e("Pog"), e("Kappa")]);
        let gone = Emote::gone("Pog").unwrap();
        assert_eq!(
            drawn("Pog Kappa", &room, std::slice::from_ref(&gone)),
            "'Pog' Kappa"
        );
        // the overlay reading and a modifier do not bring the room's back
        assert_eq!(drawn("Pog0", &room, std::slice::from_ref(&gone)), "'Pog0'");
        assert_eq!(drawn("w!Pog", &room, &[gone]), "'w!Pog'");
    }

    #[test]
    fn a_pick_can_be_an_overlay_name_zero_as_the_law_says() {
        let room = EmoteSet::from_list([e("GAMBA")]);
        // picked Pog drawn as `Pog0` over the emote before it
        assert_eq!(
            drawn("GAMBA Pog0", &room, &[picked("Pog", "TheirPog")]),
            "GAMBA+TheirPog"
        );
    }

    #[test]
    fn the_senders_emote_beats_a_global_and_the_room_beats_the_sender() {
        let mut globals = EmoteSet::from_list([e("Pog")]);
        globals.mark_global();
        let refs = ref_set(&[sender("Pog")]);
        assert_eq!(show_with("Pog", &globals, &refs), "SenderPog");
        let mut both = EmoteSet::from_list([Emote {
            url: "https://cdn/RoomPog.webp".into(),
            ..e("Pog")
        }]);
        both.merge(globals);
        assert_eq!(show_with("Pog", &both, &refs), "RoomPog");
    }

    #[test]
    fn a_room_set_does_not_depend_on_the_order_it_arrived_in() {
        let p = |prov: &str, id: &str| Emote {
            provider: prov.into(),
            id: id.into(),
            ..e("Kappa")
        };
        // two of one name from one provider: the lower id, whichever came first
        for rows in [
            vec![p("7tv", "b"), p("7tv", "a")],
            vec![p("7tv", "a"), p("7tv", "b")],
        ] {
            assert_eq!(EmoteSet::from_list(rows).get("Kappa").unwrap().id, "a");
        }
        // ffz over 7tv over bttv, and the owner's own upload over all three
        for rows in [
            vec![p("ffz", "1"), p("7tv", "1")],
            vec![p("7tv", "1"), p("ffz", "1")],
        ] {
            assert_eq!(
                EmoteSet::from_list(rows).get("Kappa").unwrap().provider,
                "ffz"
            );
        }
        for rows in [
            vec![p("upload", "1"), p("ffz", "1")],
            vec![p("ffz", "1"), p("upload", "1")],
        ] {
            assert_eq!(
                EmoteSet::from_list(rows).get("Kappa").unwrap().provider,
                "upload"
            );
        }
    }

    #[test]
    fn what_a_platform_marks_is_a_token_and_what_the_relay_sends_is_not() {
        let tw = twitch_native("25:0-4", "Kappa hi");
        assert!(tw.len() == 1 && tw.iter().all(|e| e.kind == RefKind::Pick));
        let (_, kick) = kick_native("[emote:37226:KEKW] hi");
        assert!(kick.len() == 1 && kick.iter().all(|e| e.kind == RefKind::Pick));
        assert_eq!(
            msg_ref("Pog", "https://x/y", "heatsync", false)
                .unwrap()
                .kind,
            RefKind::Sender
        );
    }

    fn kick_emote(name: &str, id: &str) -> Emote {
        Emote {
            provider: "kick".into(),
            id: id.into(),
            url: format!("https://files.kick.com/emotes/{id}/fullsize"),
            ..e(name)
        }
    }

    fn pog_world(champ_id: &str) -> EmoteSet {
        let mut set = EmoteSet::from_list([e("PogU")]);
        set.merge(EmoteSet::from_global_list([
            e("MegaPog"),
            Emote {
                id: champ_id.into(),
                ..e("PogChamp")
            },
        ]));
        set
    }

    #[test]
    fn a_used_name_jumps_the_room_only_when_the_typed_word_starts_it() {
        use crate::usage::Usage;
        let set = pog_world("PogChamp");
        let mut u = Usage::default();
        for _ in 0..9 {
            u.note("7tv:MegaPog", 10); // heavily used, but `pog` only sits inside it
        }
        u.note("7tv:PogChamp", 10); // lightly used, and `pog` starts it
        let got = set.offer_with("pog", Some((&u, 10)), &[], None);
        // the used one that starts with `pog` leads the room; MegaPog stays behind it
        assert_eq!(got.first, ["PogChamp", "PogU"]);
        assert_eq!(got.rest, ["MegaPog"]);
        // no usage, no jump
        let plain = set.offer("pog");
        assert_eq!(plain.first, ["PogU"]);
        assert_eq!(plain.rest, ["PogChamp", "MegaPog"]);
    }

    #[test]
    fn a_pinned_favorite_leads_its_tier_in_tab_like_the_site() {
        let mut set = EmoteSet::from_list([e("PogU")]);
        set.merge(EmoteSet::from_global_list([e("PogChamp"), e("PogZed")]));
        let pins = [e("PogChamp")];
        // nothing pinned: shorter first
        let none = set.offer_pinned("pog", None, &[], None, Ask::Word, None, &[]);
        assert_eq!(none.rest, ["PogZed", "PogChamp"]);
        // the pin leads the globals, the room still leads the pin
        let got = set.offer_pinned("pog", None, &[], None, Ask::Word, None, &pins);
        assert_eq!(got.first, ["PogU"]);
        assert_eq!(got.rest, ["PogChamp", "PogZed"]);
        // a pin nothing here holds is offered like a search answer
        let far = [Emote {
            id: "far".into(),
            ..e("PogFar")
        }];
        let got = set.offer_pinned("pog", None, &[], None, Ask::Word, None, &far);
        assert!(got.rest.contains(&"PogFar".to_string()), "{got:?}");
    }

    #[test]
    fn your_own_emotes_come_after_the_room_and_before_globals() {
        let mine = |n: &str| Emote {
            provider: "hs".into(),
            url: format!("https://hs/{n}.webp"),
            ..e(n)
        };
        let mut set = EmoteSet::from_list([e("PogU")]);
        set.merge(EmoteSet::from_global_list([e("PogChamp")]));
        let got = set.offer_with("pog", None, &[mine("PogMine"), mine("PogU")], None);
        // the room leads; yours then sit ahead of the globals, in the law's order
        assert_eq!(got.first[0], "PogU");
        let rest: Vec<&str> = got.rest.iter().map(String::as_str).collect();
        let (own_at, global_at) = (
            rest.iter().position(|n| *n == "PogMine").unwrap(),
            rest.iter().position(|n| *n == "PogChamp").unwrap(),
        );
        assert!(own_at < global_at, "{rest:?}");
        // none of yours: just the room and the globals, as before
        assert_eq!(set.offer("pog").first, ["PogU"]);
    }

    /// a room that has `PogU`, and a person who saved a different picture under the same name
    fn pogu_twice() -> (EmoteSet, Vec<Emote>) {
        let mine = |n: &str| Emote {
            provider: "hs".into(),
            url: format!("https://hs/{n}.webp"),
            ..e(n)
        };
        let mut set = EmoteSet::from_list([e("PogU")]);
        set.merge(EmoteSet::from_global_list([e("PogChamp"), mine("Pogo")]));
        (set, vec![mine("PogU"), mine("PogMine")])
    }

    #[test]
    fn emoji_are_named_after_a_colon_and_come_last_and_the_colon_list_lifts_the_exact_one() {
        let set = EmoteSet::from_list([e("skullWave"), e("kulaa")]);
        let all = |r: Ranked| [r.first, r.rest].concat();
        // a bare word names no emoji
        let word = set.offer_ask("skull", None, &[], None, Ask::Word, None);
        assert_eq!(all(word), ["skullWave"]);
        // after a colon under emotes first: the exact emoji, the room's, the rest of the emoji
        let tab = set.offer_ask(
            "skull",
            None,
            &[],
            None,
            Ask::ColonList(ColonOrder::Emotes),
            None,
        );
        assert_eq!(all(tab), ["\u{1F480}", "skullWave", "\u{2620}\u{FE0F}"]);
        // the `:` list: the emoji named exactly what was typed stands first
        let list = set.offer_ask(
            "skull",
            None,
            &[],
            None,
            Ask::ColonList(ColonOrder::Emotes),
            None,
        );
        assert_eq!(list.first, ["\u{1F480}", "skullWave"]);
        assert!(list.glyphs.contains(&("\u{1F480}".into(), "skull".into())));
    }

    #[test]
    fn the_colon_list_order_puts_every_emoji_first_or_leaves_the_emotes_out() {
        let set = EmoteSet::from_list([e("skullWave"), e("kulaa")]);
        let all = |r: Ranked| [r.first, r.rest].concat();
        let list = |o| all(set.offer_ask("skull", None, &[], None, Ask::ColonList(o), None));
        // emotes first: the exact emoji lifts, the other waits behind the room's emote
        assert_eq!(
            list(ColonOrder::Emotes),
            ["\u{1F480}", "skullWave", "\u{2620}\u{FE0F}"]
        );
        // emoji first: both emoji, then the emote
        assert_eq!(
            list(ColonOrder::Emoji),
            ["\u{1F480}", "\u{2620}\u{FE0F}", "skullWave"]
        );
        // emoji only: no emote at all
        assert_eq!(
            list(ColonOrder::EmojiOnly),
            ["\u{1F480}", "\u{2620}\u{FE0F}"]
        );
    }

    #[test]
    fn two_names_of_one_glyph_are_one_row_labelled_by_the_better_name() {
        let set = EmoteSet::from_list([e("PogU")]);
        let r = set.offer_ask(
            "pog",
            None,
            &[],
            None,
            Ask::ColonList(Default::default()),
            None,
        );
        let all = [r.first.clone(), r.rest.clone()].concat();
        assert_eq!(
            all.iter().filter(|g| *g == "\u{1F62E}").count(),
            1,
            "{all:?}"
        );
        assert_eq!(
            r.glyphs
                .iter()
                .find(|(g, _)| g == "\u{1F62E}")
                .map(|x| x.1.as_str()),
            Some("pog")
        );
    }

    #[test]
    fn the_seasons_picture_of_a_name_is_a_second_row_right_before_the_plain_one() {
        use crate::seasons::Season::Christmas as X;
        let set = EmoteSet::from_list([e("PogU"), e("PogChamp")]);
        let mut santa = e("PogU");
        santa.id = "santa".into();
        santa.url = "https://cdn/santa.webp".into();
        santa.season = Some(X);
        let mut kept = crate::variants::Variants::default();
        kept.learn(X, vec![("PogU".into(), Some(santa.clone()))]);
        let ask = |season, v| set.offer_ask("pog", None, &[], season, Ask::Word, v);
        // a name with no season, or no fetched picture, changes nothing
        let plain = ask(None, Some(&kept));
        assert!(plain.alts.is_empty() && ask(Some(X), None).alts.is_empty());
        let all = |r: &Ranked| [r.first.clone(), r.rest.clone()].concat();
        assert_eq!(all(&plain), ["PogU", "PogChamp"]);
        // in season: PogU twice, the santa picture first, and the pair's place is the plain copy's
        let r = ask(Some(X), Some(&kept));
        assert_eq!(all(&r), ["PogU", "PogU", "PogChamp"]);
        assert_eq!(r.alts.len(), 1);
        assert_eq!(r.alts[0].emote.id, "santa");
        let at = r.alts[0].at + if r.alts[0].first { 0 } else { r.first.len() };
        assert_eq!(all(&r)[at], "PogU", "the alt row names its word");
        assert_eq!(
            all(&r).iter().position(|n| n == "PogU"),
            Some(at),
            "before the plain copy"
        );
        // what a typed word sends is the room's own: the santa picture is only ever a pick
        assert_eq!(set.get("PogU").map(|x| x.id.as_str()), Some("PogU"));
    }

    #[test]
    fn tab_offers_one_tile_per_name_and_it_is_the_picture_the_room_sends() {
        let (set, mine) = pogu_twice();
        let own = law::build_own(&mine, &[], &[]);
        let tiles = set.tiles("pogu", &own, None, None, Pool::default());
        // the room answers `PogU` with its own: the saved copy is no tile
        assert_eq!(
            tiles.len(),
            1,
            "{:?}",
            tiles.iter().map(|c| &c.emote.url).collect::<Vec<_>>()
        );
        assert_eq!(tiles[0].tier, law::Tier::Room);
        assert_eq!(tiles[0].emote.url, "https://cdn/PogU.webp");
        // and the offer holds each name once, not once per picture
        let got = set.offer_with("pog", None, &mine, None);
        let mut names: Vec<&str> = got
            .first
            .iter()
            .chain(&got.rest)
            .map(String::as_str)
            .collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "{got:?}");
        assert_eq!(got.first, ["PogU"]);
    }

    #[test]
    fn a_saved_copy_of_the_rooms_own_picture_is_one_offer() {
        // `hug` offered HUGG and hugahomie twice: the channel's copy and the one saved to your set are one
        // picture (the same address), but a saved copy is filed under another provider and id
        let set = EmoteSet::from_list([e("HUGG"), e("hugahomie")]);
        let saved = |n: &str| Emote {
            provider: "hs".into(),
            id: format!("mine-{n}"),
            ..e(n)
        };
        let mine = [saved("HUGG"), saved("hugahomie"), saved("hugme")];
        let got = set.offer_with("hug", None, &mine, None);
        // the room's copy of each, the name only you hold after them
        assert_eq!(got.first, ["HUGG", "hugahomie"]);
        assert_eq!(got.rest, ["hugme"]);
        let own = law::build_own(&mine, &[], &[]);
        let tiles = set.tiles("hug", &own, None, None, Pool::default());
        let tiers: Vec<_> = tiles.iter().map(|c| (&*c.emote.name, c.tier)).collect();
        assert_eq!(
            tiers,
            [
                ("HUGG", law::Tier::Room),
                ("hugahomie", law::Tier::Room),
                ("hugme", law::Tier::Own)
            ]
        );
    }

    #[test]
    fn a_dm_ships_the_emotes_its_words_are_with_no_room() {
        // a dm has no room: your own emotes, then the pooled globals. a channel emote only typed is text
        let mine = |n: &str| Emote {
            provider: "hs".into(),
            id: format!("h-{n}"),
            url: format!("https://cdn.heatsync.org/uploads/{n}.webp"),
            ..e(n)
        };
        let mut set = EmoteSet::from_list([e("RoomOnly")]);
        set.merge(EmoteSet::from_global_list([e("PogChamp")]));
        let got = set.dm_refs("hi PogChamp Mine RoomOnly plain PogChamp", &[mine("Mine")]);
        let names: Vec<&str> = got.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            ["Mine", "PogChamp"],
            "once each, the room's word stays text"
        );
        assert_eq!(
            got["PogChamp"],
            serde_json::json!({"url": "https://cdn/PogChamp.webp", "provider": "7tv"})
        );
        // one of yours is filed as heatsync's, whatever name the app keeps it under
        assert_eq!(
            got["Mine"],
            serde_json::json!({"url": "https://cdn.heatsync.org/uploads/Mine.webp", "provider": "heatsync"})
        );
        // no word, no refs: the body then has no key at all
        assert!(set.dm_refs("nothing here", &[mine("Mine")]).is_empty());
    }

    #[test]
    fn a_dm_ref_keeps_an_overlay_and_its_motion() {
        let mut ow = zw("Sunglasses");
        ow.animated = true;
        let mut set = EmoteSet::from_global_list([e("Base"), ow]);
        // `name0` is the overlay of `name`: filed under the name, and the 0 is no part of it
        let got = set.dm_refs("Base Sunglasses0", &[]);
        assert_eq!(got["Sunglasses"]["zeroWidth"], true);
        assert_eq!(got["Sunglasses"]["animated"], true);
        assert!(got.get("Sunglasses0").is_none());
        assert!(got["Base"].get("zeroWidth").is_none());
        set.merge(EmoteSet::new());
    }

    #[test]
    fn a_dm_never_ships_a_platforms_own_emote_or_more_than_the_server_keeps() {
        let mut twitch = e("Kappa");
        twitch.provider = "twitch".into();
        let many: Vec<Emote> = (0..60).map(|i| e(&format!("E{i}"))).collect();
        let words = many
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let mut set = EmoteSet::from_global_list(many.clone());
        set.merge(EmoteSet::from_global_list([twitch]));
        let got = set.dm_refs(&format!("Kappa {words}"), &[]);
        assert!(
            got.get("Kappa").is_none(),
            "twitch draws its own, a dm never reaches twitch"
        );
        assert_eq!(got.len(), 48, "the most the server keeps in one line");
    }

    #[test]
    fn a_saved_copy_of_a_name_the_room_does_not_have_is_still_offered() {
        let (set, mine) = pogu_twice();
        let own = law::build_own(&mine, &[], &[]);
        let tiles = set.tiles("pogmine", &own, None, None, Pool::default());
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].tier, law::Tier::Own);
    }

    #[test]
    fn a_global_the_room_or_your_set_covers_is_no_tile_either() {
        let (set, _) = pogu_twice();
        // a global `Pogo` and a saved `Pogo`: yours sends, the global is covered
        let mine = [Emote {
            provider: "hs".into(),
            url: "https://hs/mine-pogo.webp".into(),
            id: "mine-pogo".into(),
            ..e("Pogo")
        }];
        let own = law::build_own(&mine, &[], &[]);
        let tiles = set.tiles("pogo", &own, None, None, Pool::default());
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].tier, law::Tier::Own);
    }

    #[test]
    fn the_seam_between_what_leads_and_the_rest_follows_what_is_left() {
        let (set, mine) = pogu_twice();
        let got = set.offer_with("pog", None, &mine, None);
        // the room's PogU leads; what was dropped leaves no hole in either side
        assert_eq!(got.first, ["PogU"]);
        assert!(got.rest.iter().all(|n| n != "PogU"), "{got:?}");
        assert!(got.rest.contains(&"PogMine".to_string()), "{got:?}");
        assert!(got.rest.contains(&"PogChamp".to_string()), "{got:?}");
    }

    #[test]
    fn usage_belongs_to_the_picture_not_the_name() {
        use crate::usage::Usage;
        let mut u = Usage::default();
        u.note("7tv:PogChamp", 10);
        // another emote that is now called PogChamp is not the one that was used
        let set = pog_world("a-different-id");
        let got = set.offer_with("pog", Some((&u, 10)), &[], None);
        assert_eq!(got.first, ["PogU"]);
    }

    #[test]
    fn last_months_use_no_longer_jumps_the_room_much_but_a_fresh_one_does() {
        use crate::usage::Usage;
        let set = pog_world("PogChamp");
        let mut u = Usage::default();
        u.note("7tv:PogChamp", 0);
        // a still-positive but faded score still counts as "used": the order
        // inside the group is what decays, so a fresher one beats it
        let day = 86_400;
        let mut both = u.clone();
        both.note("7tv:PogU", 90 * day);
        let got = set.offer_with("pog", Some((&both, 90 * day)), &[], None);
        assert_eq!(got.first[0], "PogU");
    }

    #[test]
    fn kick_wire_writes_a_rooms_kick_emote_as_kicks_token_and_nothing_else() {
        let set = EmoteSet::from_list([kick_emote("KEKW", "37226"), e("GAMBA")]);
        // a 7tv emote and a plain word stay words; an overlay stays a word too
        assert_eq!(
            set.kick_wire("KEKW GAMBA hi KEKW0  KEKW"),
            "[emote:37226:KEKW] GAMBA hi KEKW0  [emote:37226:KEKW]"
        );
        assert_eq!(EmoteSet::new().kick_wire("KEKW"), "KEKW");
    }

    #[test]
    fn a_kick_name_that_could_end_the_token_early_stays_a_word() {
        for name in ["a]b", "a:b"] {
            let set = EmoteSet::from_list([kick_emote(name, "1")]);
            assert_eq!(set.kick_wire(name), name);
        }
    }

    #[test]
    fn a_higher_room_source_of_the_same_name_keeps_the_word_plain_on_kick() {
        // the room says KEKW is the 7tv one: kick would draw nothing for a token of the other
        let set = EmoteSet::from_list([kick_emote("KEKW", "37226"), e("KEKW")]);
        assert_eq!(set.kick_wire("KEKW"), "KEKW");
    }

    #[test]
    fn collisions_go_to_the_higher_provider_whatever_the_order() {
        // ffz > 7tv > bttv, however the list is ordered
        let p = |n: &str| Emote {
            provider: n.into(),
            ..e("Kappa")
        };
        let set = EmoteSet::from_list([p("bttv"), p("7tv"), p("ffz")]);
        assert_eq!(set.get("Kappa").unwrap().provider, "ffz");
        assert_eq!(set.len(), 1);
        let set = EmoteSet::from_list([p("bttv"), p("7tv")]);
        assert_eq!(set.get("Kappa").unwrap().provider, "7tv");
    }

    #[test]
    fn globals_rank_7tv_bttv_ffz_whatever_the_row_order() {
        let p = |n: &str| Emote {
            provider: n.into(),
            ..e("Kappa")
        };
        for rows in [
            vec![p("7tv"), p("bttv"), p("ffz"), p("twitch")],
            vec![p("twitch"), p("ffz"), p("bttv"), p("7tv")],
            vec![p("ffz"), p("7tv"), p("twitch"), p("bttv")],
        ] {
            let set = EmoteSet::from_global_list(rows);
            let k = set.get("Kappa").unwrap();
            assert_eq!(k.provider, "7tv");
            assert!(k.global);
        }
        let set = EmoteSet::from_global_list([p("twitch"), p("ffz")]);
        assert_eq!(set.get("Kappa").unwrap().provider, "ffz");
    }

    #[test]
    fn text_and_emotes_coalesce() {
        table(&[
            (
                "lol KEKW that GAMBA moment",
                "'lol' KEKW 'that' GAMBA 'moment'",
            ),
            ("a  b\tc", "'a b c'"),
            ("", ""),
        ]);
    }

    #[test]
    fn bttv_binds_forward() {
        table(&[
            ("w! KEKW", "KEKW[w]"),
            ("w!h! KEKW", "KEKW[xw]"), // the geometry as it adds up
            ("x! KEKW", "KEKW[x]"),
            ("y! KEKW", "KEKW[y]"),
            ("v! KEKW", "KEKW[y]"),
            ("l! KEKW", "KEKW[l]"),
            ("r! KEKW", "KEKW[r]"),
            ("c! KEKW", "KEKW[c]"),
            ("p! KEKW", "KEKW[p]"),
            ("s! KEKW", "KEKW[s]"),
            // canonical side first: c! belongs to Keepo, not Kappa
            ("Kappa c! Keepo", "Kappa Keepo[c]"),
            // a run of modifiers all land on the emote ahead
            ("c! ffzX Kappa", "Kappa[xc]"),
            ("w! h! KEKW", "KEKW[xw]"),
        ]);
    }

    #[test]
    fn ffz_binds_backward() {
        table(&[
            ("KEKW ffzX", "KEKW[x]"),
            ("KEKW ffzY", "KEKW[y]"),
            ("KEKW ffzW", "KEKW[w]"),
            ("KEKW ffzWide", "KEKW[w]"),
            ("KEKW ffzTall", "KEKW[t]"),
            ("KEKW ffzCursed", "KEKW[c]"),
            ("KEKW ffzHyper", "KEKW[H]"),
            ("KEKW ffzRainbow", "KEKW[R]"),
            ("KEKW ffzBounce", "KEKW[b]"),
            ("KEKW ffzJam", "KEKW[j]"),
            ("KEKW ffzSlide", "KEKW[d]"),
            ("KEKW ffzArrive", "KEKW[a]"),
            ("KEKW ffzLeave", "KEKW[e]"),
            ("KEKW ffzSpin", "KEKW[o]"),
            ("KEKW ffzX ffzRainbow", "KEKW[xR]"),
            // canonical side first: ffzX belongs to Kappa, not Keepo
            ("Kappa ffzX Keepo", "Kappa[x] Keepo"),
            // the LAST layer, not the base
            ("GAMBA notL ffzX", "GAMBA+notL[x]"),
        ]);
    }

    #[test]
    fn fallback_direction_when_canonical_side_has_no_emote() {
        table(&[
            ("Kappa w!", "Kappa[w]"),   // bttv, nothing ahead → previous
            ("ffzX Kappa", "Kappa[x]"), // ffz, nothing behind → next
            ("Kappa c!#00f", "Kappa[@240]"),
        ]);
    }

    #[test]
    fn orphan_modifier_stays_literal() {
        table(&[
            ("w! nothing here", "'w! nothing here'"),
            ("lol ffzX", "'lol ffzX'"),
            ("KEKW lol ffzX", "KEKW 'lol ffzX'"), // adjacency required
            ("w! ffzX", "'w! ffzX'"),
            ("c!#00f", "'c!#00f'"),
            ("z!", "'z!'"),
            ("hi w!h!ffzX", "'hi w!h!ffzX'"),
        ]);
    }

    #[test]
    fn glued_suffixes() {
        table(&[
            ("Kappaw!", "Kappa[w]"),
            ("KappaffzX", "Kappa[x]"),
            ("KappaffzRainbow", "Kappa[R]"),
            ("KappaffzLeave", "Kappa[e]"),
            ("Kappac!#0f0", "Kappa[@120]"),
            ("Kappac!888", "Kappa[@0]"),
            // an overlay with a glued modifier still overlays
            ("GAMBA notLw!", "GAMBA+notL[w]"),
            // the name before it is two letters at least
            ("Kw!", "'Kw!'"),
            // a modifier typed after it adds on
            ("Kappaw! ffzX", "Kappa[xw]"),
            // it never counts as the emote a word before it waits for
            ("c! Kappaw!", "'c!' Kappa[w]"),
        ]);
    }

    /// the extension reads one token or one tint glued on, never a chain and
    /// never one glued in front: those are words
    #[test]
    fn glued_chains_and_prefixes_are_words() {
        table(&[
            ("Kappaw!h!ffzX", "'Kappaw!h!ffzX'"),
            ("Kappaw!c!#00f", "'Kappaw!c!#00f'"),
            ("w!KEKW", "'w!KEKW'"),
            ("w!h!KEKW", "'w!h!KEKW'"),
            ("z!KEKW", "'z!KEKW'"),
        ]);
    }

    #[test]
    fn a_chain_goes_the_way_of_the_word_it_is_led_by() {
        table(&[
            // led by w! → bttv-shaped → the next emote, else the last
            ("Kappa w!h!ffzX", "Kappa[w]"),
            ("Kappa Keepo w!h!ffzX", "Kappa Keepo[w]"),
            ("Kappa w!h! Keepo", "Kappa Keepo[xw]"),
            ("Kappa w!h!ffzX Keepo", "Kappa Keepo[w]"),
            ("w!c!#00fh! Kappa", "Kappa[xw@240]"),
            // led by ffzX → ffz-shaped → the last emote, else the next
            ("Kappa ffzXw! Keepo", "Kappa[xw] Keepo"),
            ("ffzXw! Kappa", "Kappa[xw]"),
        ]);
    }

    #[test]
    fn hex_colors_tint_and_latest_wins() {
        table(&[
            ("c!#f00 Kappa", "Kappa[@0]"),
            ("c!#0f0 Kappa", "Kappa[@120]"),
            ("c!#0000ff Kappa", "Kappa[@240]"),
            ("c!00f Kappa", "Kappa[@240]"), // `#` optional
            ("c!#f00 c!#00f Kappa", "Kappa[@240]"),
        ]);
        assert_eq!(hex_hue("ff8700"), Some(32));
        assert_eq!(hex_hue("zzz"), None);
        assert_eq!(hex_hue("12"), None);
    }

    #[test]
    fn composition_per_hscomposeall() {
        // scales multiply and clamp to ±4, rotations add, looks keep repeats (up to MAX_LOOKS)
        table(&[
            ("w! w! KEKW", "KEKW[ww]"),
            ("w! w! w! KEKW", "KEKW[ww]"), // four times is the most
            // colour looks and moves keep the order typed, repeats too
            ("KEKW ffzRainbow ffzRainbow", "KEKW[RR]"),
            ("KEKW ffzHyper ffzHyper s!", "KEKW[HHs]"),
            ("KEKW c! p! ffzHyper", "KEKW[cpH]"),
            ("KEKW p! c!", "KEKW[pc]"),
            // five left turns are one: nothing is capped away
            ("KEKW l! l! l! l! l!", "KEKW[l]"),
            ("KEKW r! r! r!", "KEKW[l]"),
            ("KEKW c!c!c!c!c!c!c!c!c!c!", "KEKW[cccccccc]"), // looks capped, keys stay bounded
        ]);
        let g = |fx: &[Effect]| compose(fx);
        assert_eq!((g(&[]).sx, g(&[]).sy, g(&[]).rot), (1, 1, 0));
        let wide3 = g(&[Effect::Wide; 3]);
        assert_eq!(wide3.sx, 4); // 8 → clamped
        assert_eq!(g(&[Effect::FlipX, Effect::FlipX]).sx, 1); // mirrors cancel
        assert_eq!(g(&[Effect::FlipX, Effect::Wide]).sx, -2);
        assert_eq!(g(&[Effect::Tall]).sy, 2);
        assert_eq!(g(&[Effect::RotateL, Effect::RotateL]).rot, 180);
        assert_eq!(g(&[Effect::RotateL, Effect::RotateR]).rot, 0);
        assert_eq!(g(&[Effect::RotateL]).rot, 270);
        assert_eq!(g(&[Effect::RotateR; 4]).rot, 0);
    }

    #[test]
    fn wide_is_the_base_layers_footprint() {
        let set = cast();
        let wide = |m: &str| match &segments(m, &set)[0] {
            Segment::Stack(s) => s.wide(),
            _ => panic!("no stack"),
        };
        assert!(wide("w! KEKW"));
        assert!(wide("KEKW ffzWide"));
        assert!(!wide("KEKW ffzTall"));
        assert!(wide("w! w! w! KEKW")); // clamped, still wide
        assert!(wide("w! h! KEKW")); // mirrored 2x is still wide
        assert!(!wide("GAMBA notL ffzW")); // overlay resizes onto the base
        assert!(!wide("KEKW"));
    }

    #[test]
    fn zero_width_overlays_stack() {
        table(&[
            ("GAMBA notL", "GAMBA+notL"),
            ("GAMBA notL notL", "GAMBA+notL+notL"),
            ("notL", "notL"), // nothing to overlay → base
            ("GAMBA lol notL", "GAMBA 'lol' notL"),
            ("GAMBA w! notL", "GAMBA+notL[w]"),
            ("GAMBA notL w!", "GAMBA+notL[w]"),
        ]);
    }

    /// the law: an overlay stacks on an emote or an emoji right before it. an emoji is the base of
    /// the stack (its layer is the emoji's own url, see `emoji::layer_url`), the words before stay text.
    #[test]
    fn an_overlay_emote_stacks_on_the_emoji_before_it() {
        let set = cast();
        let on = |msg: &str| -> Vec<String> {
            segments(msg, &set)
                .iter()
                .map(|s| match s {
                    Segment::Text(t) => format!("'{t}'"),
                    Segment::Stack(st) => st
                        .layers
                        .iter()
                        .map(|l| match crate::emoji::layer_cluster(&l.url) {
                            Some(c) => format!("emoji:{c}"),
                            None => l.url.rsplit('/').next().unwrap().replace(".webp", ""),
                        })
                        .collect::<Vec<_>>()
                        .join("+"),
                })
                .collect()
        };
        assert_eq!(on("\u{1F306} notL"), ["emoji:\u{1F306}+notL"]);
        assert_eq!(on("hi \u{1F306} notL"), ["'hi'", "emoji:\u{1F306}+notL"]);
        assert_eq!(
            on("\u{1F306} notL notL"),
            ["emoji:\u{1F306}+notL+notL"],
            "a second overlay joins the stack"
        );
        assert_eq!(on("\u{1F306} notL bye"), ["emoji:\u{1F306}+notL", "'bye'"]);
        // a skin tone, a joined sequence and a flag are one emoji, so one base
        assert_eq!(
            on("\u{1F44D}\u{1F3FD} notL"),
            ["emoji:\u{1F44D}\u{1F3FD}+notL"]
        );
        // still inline: after a word, after two emoji, and after an emoji with a word between
        assert_eq!(on("hi notL"), ["'hi'", "notL"]);
        assert_eq!(
            on("\u{1F306}\u{1F525} notL"),
            ["'\u{1F306}\u{1F525}'", "notL"]
        );
        assert_eq!(on("\u{1F306} hi notL"), ["'\u{1F306} hi'", "notL"]);
        assert_eq!(
            on("\u{1F306} \u{1F310}0 notL"),
            ["'\u{1F306}\u{1F310}'", "notL"],
            "an emoji laid on an emoji is a pair, not a base"
        );
        // an emote base is untouched
        assert_eq!(on("GAMBA notL"), ["GAMBA+notL"]);
    }

    /// a screen with no pictures says the overlay words after the base, as typed: `notL`, and `notL0` with the 0.
    #[test]
    fn a_stack_keeps_its_overlay_words_as_typed() {
        let set = cast();
        let words = |msg: &str| -> Vec<Vec<String>> {
            segments(msg, &set)
                .into_iter()
                .filter_map(|s| match s {
                    Segment::Stack(st) => Some(st.overlays),
                    Segment::Text(_) => None,
                })
                .collect()
        };
        assert_eq!(words("GAMBA notL notL0"), [["notL", "notL0"]]);
        assert_eq!(words("\u{1F306} notL0"), [["notL0"]]);
        assert_eq!(words("GAMBA KEKW"), [Vec::<String>::new(), vec![]]);
        // an overlay with nothing before it is the base, not an overlay
        assert_eq!(words("notL"), [Vec::<String>::new()]);
        // the words are no part of the picture's key
        assert_eq!(
            segments("GAMBA notL", &set)
                .into_iter()
                .map(|s| match s {
                    Segment::Stack(st) => st.key(),
                    Segment::Text(t) => t,
                })
                .collect::<Vec<_>>(),
            segments("GAMBA notL0", &set)
                .into_iter()
                .map(|s| match s {
                    Segment::Stack(st) => st.key(),
                    Segment::Text(t) => t,
                })
                .collect::<Vec<_>>()
        );
    }

    /// the box draws a stack in place of the words it stands on: base, bound modifiers, overlays.
    #[test]
    fn a_stack_says_the_bytes_it_stands_on() {
        let set = cast();
        let on = |msg: &str| -> Vec<String> {
            stack_ranges(msg, &set, &EmoteSet::new())
                .into_iter()
                .map(|(r, _)| msg[r].to_string())
                .collect()
        };
        assert_eq!(on("hi GAMBA notL bye"), ["GAMBA notL"]);
        assert_eq!(on("GAMBA notL notL KEKW"), ["GAMBA notL notL", "KEKW"]);
        assert_eq!(on("go w! KEKW now"), ["w! KEKW"]);
        assert_eq!(on("KEKW ffzX  Kappa"), ["KEKW ffzX", "Kappa"]);
        assert_eq!(on("hi \u{1F306} notL ok"), ["\u{1F306} notL"]);
        assert!(on("just words \u{1F306}").is_empty());
    }

    /// the extension's tests/modifier-binding.test.js, case for case: every
    /// real provider word through the drawing path
    #[test]
    fn each_provider_word_changes_the_emote_on_its_own_side() {
        let code = |w: &str| {
            let m = modifier(w).unwrap();
            let mut l = Layer::new("");
            l.apply(&m.fx, m.hue);
            l.code_line().unwrap()[1..].to_string()
        };
        // exact set from api.betterttv.net/3/cached/emotes/global
        for t in ["c!", "h!", "l!", "p!", "r!", "s!", "v!", "w!"] {
            let want = format!("Kappa Keepo[{}]", code(t));
            assert_eq!(show(&format!("Kappa {t} Keepo")), want, "{t}");
        }
        for t in [
            "ffzX",
            "ffzY",
            "ffzW",
            "ffzCursed",
            "ffzHyper",
            "ffzRainbow",
            "ffzSpin",
        ] {
            let want = format!("Kappa[{}] Keepo", code(t));
            assert_eq!(show(&format!("Kappa {t} Keepo")), want, "{t}");
        }
        // the colour word is betterttv-shaped: the emote after it
        assert_eq!(show("Kappa c!#ff0000 Keepo"), "Kappa Keepo[@0]");
    }

    #[test]
    fn the_other_side_is_only_the_fallback() {
        table(&[
            ("Kappa w! hello", "Kappa[w] 'hello'"),
            ("hello ffzX Kappa", "'hello' Kappa[x]"),
            // an emote on neither side: the word stays on the line, never swallowed
            ("hello w! there", "'hello w! there'"),
            ("WideBirdge ffzW", "'WideBirdge ffzW'"),
            // the first plain word decides: nothing reaches over it for a distant emote
            ("omg c! lol Kappa", "'omg c! lol' Kappa"),
            // an ordinary word that only starts like a modifier is a word
            ("Kappa ffzzz w!x", "Kappa 'ffzzz w!x'"),
            // a forward chain carries its tint too
            ("w!c!#ff0000 Kappa", "Kappa[w@0]"),
        ]);
    }

    #[test]
    fn a_kick_token_is_an_emote_ahead() {
        let (text, refs) = kick_native("w! [emote:37226:KEKW] hello");
        let got = show_with(&text, &cast(), &ref_set(&refs));
        assert_eq!(got, "fullsize[w] 'hello'");
    }

    /// a bug the desktop app had: betterttv's globals hold a picture
    /// named `p!` (its placeholder). after an emote the word is a modifier, so
    /// the emote changes and the placeholder is never drawn
    #[test]
    fn okayge_p_is_a_party_okayge_never_the_placeholder() {
        let room = EmoteSet::from_list([e("Okayge"), e("Keepo")]);
        let mut set = EmoteSet::from_global_list([Emote {
            provider: "bttv".into(),
            ..e("p!")
        }]);
        set.merge(room);
        let draw = |m: &str| show_with(m, &set, &EmoteSet::new());
        assert_eq!(draw("Okayge p!"), "Okayge[p]");
        assert_eq!(draw("p! Okayge"), "Okayge[p]");
        assert_eq!(draw("Okayge p! Keepo"), "Okayge Keepo[p]");
        // with no emote beside it, it is what was typed: betterttv's picture of that name
        assert_eq!(draw("p!"), "p!");
        assert_eq!(draw("hi p!"), "'hi' p!");
        // drawn as its own emote, a word after it changes it
        assert_eq!(draw("p! ffzX"), "p![x]");
    }

    #[test]
    fn a_modifier_named_emote_is_that_emote_only_when_nothing_is_beside_it() {
        let set = EmoteSet::from_list([e("ffzX"), e("ffzY"), e("Kappa")]);
        let draw = |m: &str| show_with(m, &set, &EmoteSet::new());
        assert_eq!(draw("ffzX"), "ffzX");
        assert_eq!(draw("Kappa ffzX"), "Kappa[x]");
        assert_eq!(draw("ffzX w!"), "ffzX[w]");
        assert_eq!(draw("ffzX ffzY"), "ffzX[y]");
        assert_eq!(draw("ffzX hi w!"), "ffzX 'hi w!'");
    }

    /// tests/emoji-modifiers.test.js and native-modifier-binding.test.js: an emoji
    /// takes a word typed after it and is never reached for from before. the
    /// word leaves the line; a text cell has no picture for the effect
    #[test]
    fn an_emoji_takes_a_modifier_after_it_and_is_never_reached_for() {
        table(&[
            ("😂 p!", "'😂'"),
            ("😂 w! h!", "'😂'"),
            ("w! 😂", "'w! 😂'"),
            ("ffzX 😂", "'ffzX 😂'"),
            // a betterttv word between an emoji and an emote takes the emote
            ("😂 w! Kappa", "'😂' Kappa[w]"),
            // text after the emoji closes it
            ("😂 hi w!", "'😂 hi w!'"),
        ]);
    }

    /// the extension's overlay reads `z!` as a modifier (it leaves the line) and
    /// draws nothing for it: no overlay, no nudge
    #[test]
    fn z_binds_and_draws_nothing() {
        table(&[
            ("GAMBA z! KEKW", "GAMBA KEKW"),
            ("GAMBA z!", "GAMBA"),
            ("z! KEKW", "KEKW"),
            ("GAMBA z!w! KEKW", "GAMBA KEKW[w]"),
            ("z!", "'z!'"),
        ]);
    }

    #[test]
    fn an_emoji_with_a_zero_after_it_is_drawn_as_the_emoji() {
        // alone, or after a word: the emoji inline as a base, without the 0
        assert_eq!(show("\u{1F310}0"), "'\u{1F310}'");
        assert_eq!(show("hello \u{1F310}0"), "'hello \u{1F310}'");
        // a keycap, a digit and two emoji before the 0 are what was typed
        assert_eq!(
            show("\u{1F525} 0\u{FE0F}\u{20E3}"),
            "'\u{1F525} 0\u{FE0F}\u{20E3}'"
        );
        assert_eq!(show("\u{1F310}\u{1F525}0"), "'\u{1F310}\u{1F525}0'");
        assert_eq!(show("10"), "'10'");
    }

    #[test]
    fn an_emoji_laid_on_an_emote_is_drawn_against_the_picture_without_the_0() {
        table(&[
            ("GAMBA \u{1F525}0", "GAMBA '\u{1F525}'"),
            ("GAMBA \u{1F525}0 hi", "GAMBA '\u{1F525} hi'"),
        ]);
    }

    #[test]
    fn an_emoji_laid_on_an_emoji_is_one_stack_drawn_side_by_side() {
        let st = |b: &str, o: &[&str]| EmojiStack {
            base: b.into(),
            over: o.iter().map(|x| x.to_string()).collect(),
        };
        // the globe on the fire: no 0 in the row, the pair against each other
        assert_eq!(show("\u{1F525} \u{1F310}0"), "'\u{1F525}\u{1F310}'");
        assert_eq!(
            emoji_stacks("\u{1F525} \u{1F310}0"),
            [st("\u{1F525}", &["\u{1F310}"])]
        );
        // several overlays, and a lone overlay as the base of the next
        assert_eq!(
            emoji_stacks("\u{1F525} \u{1F310}0 \u{2B50}0"),
            [st("\u{1F525}", &["\u{1F310}", "\u{2B50}"])]
        );
        assert_eq!(
            emoji_stacks("\u{1F310}0 \u{2B50}0"),
            [st("\u{1F310}", &["\u{2B50}"])]
        );
        // a word between, a lone overlay, a plain emoji: no stack
        for line in [
            "\u{1F310}0",
            "\u{1F525} hi \u{1F310}0",
            "\u{1F525} \u{1F310}",
            "hi",
        ] {
            assert!(emoji_stacks(line).is_empty(), "{line}");
        }
        // a space is kept where the overlay does not lie on an emoji
        assert_eq!(show("hi \u{1F310}0"), "'hi \u{1F310}'");
        assert_eq!(show("\u{1F525} hi \u{1F310}0"), "'\u{1F525} hi \u{1F310}'");
    }

    #[test]
    fn name0_overlay_convention() {
        table(&[
            ("GAMBA lerolero0", "GAMBA+lerolero"),
            ("lerolero0", "lerolero"), // no previous stack → base
        ]);
        // an emote literally named lerolero0 is its own emote
        let set = EmoteSet::from_list([e("GAMBA"), e("lerolero"), e("lerolero0")]);
        assert_eq!(
            show_with("GAMBA lerolero0", &set, &EmoteSet::new()),
            "GAMBA lerolero0"
        );
        // not an emote at all → text
        assert_eq!(show("nope0"), "'nope0'");
        assert_eq!(show("0"), "'0'");
    }

    #[test]
    fn exact_emote_name_beats_chain_parse() {
        let set = EmoteSet::from_list([e("h!i"), e("w!h!")]);
        assert_eq!(show_with("h!i", &set, &EmoteSet::new()), "h!i");
        // an emote named like a chain wins over parsing it as modifiers
        assert_eq!(show_with("w!h!", &set, &EmoteSet::new()), "w!h!");
    }

    #[test]
    fn a_platform_token_outranks_the_set_and_the_senders_beat_a_global() {
        let set = EmoteSet::from_list([e("Kappa")]);
        let heat = Emote {
            url: "https://hs/Kappa".into(),
            provider: "heatsync".into(),
            ..e("Kappa")
        };
        // the room's emote beats the sender's inventory one of the same name
        let refs = EmoteSet::from_list([heat.clone()]);
        match &segments_with("Kappa", &set, &refs)[0] {
            Segment::Stack(s) => assert_eq!(s.layers[0].url, "https://cdn/Kappa.webp"),
            _ => panic!(),
        }
        // ...and outranks a global
        let mut globals = EmoteSet::from_list([e("Kappa")]);
        globals.mark_global();
        match &segments_with("Kappa", &globals, &refs)[0] {
            Segment::Stack(s) => assert_eq!(s.layers[0].url, "https://hs/Kappa"),
            _ => panic!(),
        }
        // a native twitch token beats the same-name set emote
        let refs = EmoteSet::from_list([native("Kappa", "twitch")]);
        match &segments_with("Kappa", &set, &refs)[0] {
            Segment::Stack(s) => assert_eq!(s.layers[0].url, "https://native/Kappa"),
            _ => panic!(),
        }
        // and resolves a name the set doesn't have, with modifiers
        let refs = EmoteSet::from_list([native("SubEmote", "twitch")]);
        match &segments_with("w! SubEmote ffzX", &set, &refs)[0] {
            Segment::Stack(s) => {
                assert_eq!(s.layers[0].url, "https://native/SubEmote");
                assert_eq!(s.layers[0].fx, vec![Effect::FlipX, Effect::Wide]);
            }
            _ => panic!(),
        }
    }

    #[test]
    fn keys_are_unique_per_effect_and_roundtrip() {
        let set = cast();
        let mut keys = std::collections::HashSet::new();
        for (name, _) in TOKENS.iter().filter(|(k, _)| *k != "z!") {
            let msg = if name.ends_with('!') {
                format!("{name} KEKW")
            } else {
                format!("KEKW {name}")
            };
            match &segments(&msg, &set)[0] {
                Segment::Stack(s) => keys.insert(s.key()),
                _ => panic!("{msg}"),
            };
        }
        // 24 words alias into 17 effects (x!/h!/ffzX, y!/v!/ffzY, ffzW/ffzWide/w!)
        assert_eq!(keys.len(), 17);
        assert_eq!(CODES.len(), 17);
        let codes: std::collections::HashSet<_> = CODES.iter().map(|c| c.1).collect();
        assert_eq!(codes.len(), 17, "stack-key codes are unique");
    }

    #[test]
    fn key_roundtrips_through_split_key() {
        let set = cast();
        let s = match &segments("w! GAMBA notL ffzCursed c!#0f0", &set)[0] {
            Segment::Stack(s) => s.clone(),
            _ => panic!(),
        };
        assert_eq!(
            s.key(),
            "https://cdn/GAMBA.webp\n#w\nhttps://cdn/notL.webp\n#c@120"
        );
        assert_eq!(split_key(&s.key()), s.layers);
        // plain stacks keep the old shape: urls only
        let plain = match &segments("GAMBA notL", &set)[0] {
            Segment::Stack(s) => s.key(),
            _ => panic!(),
        };
        assert_eq!(plain, "https://cdn/GAMBA.webp\nhttps://cdn/notL.webp");
        assert_eq!(
            split_key("https://x/a\n#xw@7")[0].fx,
            vec![Effect::FlipX, Effect::Wide]
        );
        assert_eq!(split_key("https://x/a\n#xw@7")[0].hue, Some(7));
        // a stray effect line with no layer is ignored, not a panic
        assert!(split_key("#xw").is_empty());
    }

    #[test]
    fn twitch_native_positions_name_the_covered_text() {
        let u =
            |id: &str| format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0");
        for (tag, text, want) in [
            ("25:0-4", "Kappa hi", vec![("Kappa", "25")]),
            ("25:0-4,12-16", "Kappa hi Kappa", vec![("Kappa", "25")]),
            (
                "25:0-4/1902:6-10",
                "Kappa Keepo",
                vec![("Kappa", "25"), ("Keepo", "1902")],
            ),
            (
                "emotesv2_ab12:3-5",
                "hi LUL",
                vec![("LUL", "emotesv2_ab12")],
            ),
            // positions count code points: each emoji is ONE position
            ("25:3-7", "\u{1f600}\u{1f600} Kappa", vec![("Kappa", "25")]),
            ("25:0-4/", "Kappa hi", vec![("Kappa", "25")]),
            ("", "Kappa", vec![]),
        ] {
            let got: Vec<(String, String)> = twitch_native(tag, text)
                .into_iter()
                .map(|e| (e.name, e.url))
                .collect();
            let want: Vec<(String, String)> =
                want.into_iter().map(|(n, i)| (n.into(), u(i))).collect();
            assert_eq!(got, want, "{tag} / {text}");
        }
    }

    #[test]
    fn twitch_native_rejects_bad_input() {
        for (tag, text) in [
            ("25:0-9", "Kappa"),     // past the end
            ("25:4-0", "Kappa"),     // reversed
            ("25:a-b", "Kappa"),     // not numbers
            ("25", "Kappa"),         // no positions
            ("25?x=1:0-4", "Kappa"), // query-ish id
            ("25:0-6", "Kappa hi"),  // crosses a space
        ] {
            let got = twitch_native(tag, text);
            assert!(got.is_empty(), "{tag}: {got:?}");
        }
    }

    #[test]
    fn kick_native_tokens_become_names_and_refs() {
        let (text, refs) = kick_native("hi [emote:37226:KEKW] there");
        assert_eq!(text, "hi KEKW there");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "KEKW");
        assert_eq!(refs[0].url, "https://files.kick.com/emotes/37226/fullsize");
        assert_eq!(refs[0].provider, "kick");
        // glued neighbors get spaced so each is its own word
        assert_eq!(kick_native("a[emote:1:X]b").0, "a X b");
        assert_eq!(kick_native("[emote:1:X][emote:2:Y]").0, "X Y");
        assert_eq!(kick_native("[emote:1:X][emote:2:Y]").1.len(), 2);
        // repeats dedupe to one ref
        assert_eq!(kick_native("[emote:1:X] [emote:1:X]").1.len(), 1);
        // malformed tokens stay as typed
        for bad in [
            "[emote:abc:X]",
            "[emote::X]",
            "[emote:1:]",
            "[emote:1:X Y]",
            "[emote:1:X",
            "[emote:../x:X]",
            "[emote:12]",
        ] {
            let (t, r) = kick_native(bad);
            assert_eq!(t, bad, "{bad}");
            assert!(r.is_empty(), "{bad}");
        }
        assert_eq!(kick_native("plain").0, "plain");
    }

    #[test]
    fn msg_ref_guards_the_trust_boundary() {
        assert!(msg_ref("KEKW", "https://cdn/k.webp", "7tv", false).is_some());
        for (n, u) in [
            ("", "https://cdn/k"),
            ("a b", "https://cdn/k"),
            ("KEKW", "http://cdn/k"),
            ("KEKW", "javascript:x"),
            ("KEKW", "https://cdn/k k"),
            ("KEKW", "https://cdn/k\u{1b}[2J"),
        ] {
            assert!(msg_ref(n, u, "x", false).is_none(), "{n} {u}");
        }
        // control chars stripped from the name
        assert_eq!(
            msg_ref("KE\u{1b}KW", "https://cdn/k", "x", false)
                .unwrap()
                .name,
            "KEKW"
        );
    }

    #[test]
    fn native_refs_drive_a_full_parse() {
        let set = cast();
        let (text, refs) = kick_native("[emote:9:SubOnly] w! KEKW");
        let r = ref_set(&refs);
        let segs = segments_with(&text, &set, &r);
        let bases: Vec<&str> = segs
            .iter()
            .filter_map(|s| match s {
                Segment::Stack(st) => Some(st.base.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(bases, vec!["SubOnly", "KEKW"]);
        match &segs[0] {
            Segment::Stack(st) => {
                assert_eq!(st.layers[0].url, "https://files.kick.com/emotes/9/fullsize")
            }
            _ => panic!(),
        }
    }

    #[test]
    fn parses_real_api_json() {
        let json = r#"{"channel":"x_7","emotes":[
            {"name":"GAMBA","url":"https://cdn.7tv.app/emote/x/1x.webp","provider":"7tv","id":"x","animated":true}
        ],"count":1}"#;
        let resp: EmoteSetResponse = serde_json::from_str(json).unwrap();
        let set = EmoteSet::from_list(resp.emotes);
        assert!(set.get("GAMBA").unwrap().animated);
    }

    #[test]
    fn owner_emotes_are_lenient_per_row_and_https_only() {
        let v = serde_json::json!({"emotes": [
            {"name": "A", "url": "https://cdn.heatsync.org/a.webp", "provider": "upload", "hash": "h1"},
            {"name": "B", "url": "/emotes/b.webp"},
            {"name": "C", "url": "http://x/c.webp"},
            {"name": "D", "url": "//evil/d.webp"},
            {"url": "https://x/e.webp"},
            {"name": "F", "url": ""},
            "junk"]});
        let got = owner_list(&v, "https://heatsync.org");
        let names: Vec<_> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A", "B"]);
        assert_eq!(got[0].id, "h1");
        assert_eq!(got[1].url, "https://heatsync.org/emotes/b.webp");
        assert_eq!(got[1].provider, "upload");
        assert!(owner_list(&serde_json::json!({}), "x").is_empty());
        assert!(owner_list(&serde_json::json!({"emotes": 5}), "x").is_empty());
    }

    #[test]
    fn owner_emotes_listed_last_win_a_name() {
        let chan = vec![e("W")];
        let mut mine = e("W");
        mine.provider = "upload".into();
        mine.url = "https://heatsync.org/w.webp".into();
        let set = EmoteSet::from_list(chan.into_iter().chain([mine]));
        assert_eq!(set.get("W").unwrap().provider, "upload");
    }

    #[test]
    fn a_blocked_emote_vanishes_but_its_same_named_twin_stays() {
        let mut mine = e("BlockTwin");
        mine.url = "https://block.test/seg/mine.webp".into();
        let mut other = e("BlockTwin");
        other.url = "https://block.test/seg/other.webp".into();
        let set_a = EmoteSet::from_list([mine.clone()]);
        let set_b = EmoteSet::from_list([other.clone()]);
        let text = |s: &[Segment]| -> String {
            s.iter()
                .map(|g| match g {
                    Segment::Text(t) => t.clone(),
                    Segment::Stack(_) => "<emote>".into(),
                })
                .collect::<Vec<_>>()
                .join("|")
        };
        assert_eq!(text(&segments("hi BlockTwin yo", &set_a)), "hi|<emote>|yo");
        assert!(crate::block::block(&mine));
        // the block is process-wide: take it back even when an assertion below fails
        struct Unblock(String);
        impl Drop for Unblock {
            fn drop(&mut self) {
                crate::block::unblock_key(&self.0);
            }
        }
        let _undo = Unblock(crate::block::key(&mine).unwrap());
        assert_eq!(
            text(&segments("hi BlockTwin yo", &set_a)),
            "hi yo",
            "hidden"
        );
        assert_eq!(
            text(&segments("hi BlockTwin yo", &set_b)),
            "hi|<emote>|yo",
            "the other emote with that name is untouched"
        );
        // its pending modifiers go with it instead of turning into stray text
        assert_eq!(text(&segments("w! BlockTwin", &set_a)), "");
        // aimable while hidden
        assert_eq!(
            emotes_in("a BlockTwin BlockTwin", &set_a, EmoteSet::none()).len(),
            1
        );
        crate::block::unblock_key(&crate::block::key(&mine).unwrap());
        assert_eq!(text(&segments("BlockTwin", &set_a)), "<emote>");
    }

    #[test]
    fn a_picture_is_the_id_in_its_address_whatever_the_size_or_format() {
        let seven = "01J0K2M3N4P5Q6R7S8T9V0W1X2";
        for url in [
            format!("https://cdn.7tv.app/emote/{seven}/1x.webp"),
            format!("https://cdn.7tv.app/emote/{seven}/4x.avif"),
        ] {
            assert_eq!(picture_of(&url), format!("7tv:{seven}"));
        }
        let bttv = "5f1b0186cf6d2144653d2970";
        assert_eq!(
            picture_of(&format!("https://cdn.betterttv.net/emote/{bttv}/3x.webp")),
            format!("bttv:{bttv}")
        );
        for kind in ["emote", "emoticon"] {
            assert_eq!(
                picture_of(&format!("https://cdn.frankerfacez.com/{kind}/28138/4")),
                "ffz:28138"
            );
        }
        // twitch hands one emote out as default|static|animated, dark|light, 1.0-4.0
        let a = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0";
        let b = "https://static-cdn.jtvnw.net/emoticons/v2/25/static/light/4.0";
        assert_eq!(picture_of(a), picture_of(b));
        assert_eq!(picture_of(a), "static-cdn.jtvnw.net:25");
        assert_eq!(
            picture_of("https://files.kick.com/emotes/37226/fullsize"),
            "files.kick.com:37226"
        );
    }

    #[test]
    fn an_address_that_names_no_id_is_its_own_picture() {
        for url in [
            "https://cdn.heatsync.org/a.webp",
            "https://cdn.7tv.app/emote/short/1x.webp",
            "https://cdn.betterttv.net/emote/NOTHEX0186cf6d2144653d29/1x.webp",
            "https://cdn.frankerfacez.com/emote/1234567890/1",
            "https://static-cdn.jtvnw.net/emoticons/v2/25",
            "http://cdn.7tv.app/emote/01J0K2M3N4P5Q6R7S8T9V0W1X2/1x.webp",
        ] {
            assert_eq!(picture_of(url), url);
        }
    }

    #[test]
    fn one_emote_at_two_sizes_is_one_picture_and_an_upload_is_its_hash() {
        use crate::law::Pic;
        let seven = |size: &str, id: &str| Emote {
            url: format!("https://cdn.7tv.app/emote/01J0K2M3N4P5Q6R7S8T9V0W1X2/{size}.webp"),
            id: id.into(),
            ..e("BigDog")
        };
        assert_eq!(seven("1x", "a").pic(), seven("4x", "b").pic());
        assert_ne!(seven("1x", "a").pic(), e("Other").pic());
        let up = |host: &str, provider: &str, hash: &str| Emote {
            url: format!("https://{host}/u.webp"),
            provider: provider.into(),
            id: hash.into(),
            ..e("Mine")
        };
        assert_eq!(up("a.example", "upload", "h1").hash(), Some("h1"));
        assert_eq!(up("b.example", "hs", "h1").hash(), Some("h1"));
        assert_eq!(up("a.example", "hs", "").hash(), None);
        // a platform's or an addon's id is not a hash
        assert_eq!(up("a.example", "7tv", "h1").hash(), None);
        // a url-less emote (a taken-down pick) falls back to its key, never to "" == ""
        let gone = |id: &str| Emote {
            url: String::new(),
            id: id.into(),
            ..e("x")
        };
        assert_ne!(gone("a").pic(), gone("b").pic());
    }

    #[test]
    fn a_ticket_pick_takes_a_server_guess_word_but_never_the_lines_own() {
        let mut guess = e("Pog");
        guess.url = "https://guess/".into();
        guess.kind = RefKind::Sender;
        let mut own = e("Kek");
        own.url = "https://own/".into();
        own.kind = RefKind::Pick;
        let line = ref_set(&[guess, own]);
        let pick = |n: &str| Emote {
            url: format!("https://pick/{n}"),
            kind: RefKind::Pick,
            ..e(n)
        };
        let got = line.with_picks(&[pick("Pog"), pick("Kek"), pick("New")]);
        assert_eq!(got.get("Pog").unwrap().url, "https://pick/Pog");
        assert_eq!(got.get("Kek").unwrap().url, "https://own/");
        assert_eq!(got.get("New").unwrap().url, "https://pick/New");
    }

    #[test]
    fn your_native_emotes_join_the_offer_of_that_room_only() {
        let nat = |n: &str, id: &str| Emote {
            provider: "twitch".into(),
            id: id.into(),
            url: format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0"),
            ..e(n)
        };
        let mut set = EmoteSet::from_list([e("PogU")]);
        let before = set.offer("catj");
        assert!(before.first.is_empty() && before.rest.is_empty());
        set.set_native(Arc::from(vec![nat("catJAM", "9")]));
        let got = set.offer("catj");
        assert_eq!(
            got.first.iter().chain(&got.rest).collect::<Vec<_>>(),
            ["catJAM"]
        );
        // typed whole it leads the offer
        assert_eq!(set.offer("catJAM").first, ["catJAM"]);
        // a set that was not given them offers none
        assert!(EmoteSet::from_list([e("PogU")])
            .offer("catj")
            .rest
            .is_empty());
    }

    #[test]
    fn the_native_emotes_a_line_names_are_twitch_refs_once_each() {
        let nat = |n: &str, id: &str, p: &str| Emote {
            provider: p.into(),
            id: id.into(),
            ..e(n)
        };
        let mut set = EmoteSet::new();
        assert!(set.native_refs("catJAM").is_empty(), "no list, no refs");
        set.set_native(Arc::from(vec![
            nat("catJAM", "emotesv2_9", "twitch"),
            nat("Other", "x", "7tv"),
            nat("Bad", "a/b", "twitch"),
        ]));
        let got = set.native_refs("hi catJAM catJAM catjam Other Bad");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "catJAM");
        assert_eq!(
            got[0].url,
            "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_9/default/dark/2.0"
        );
    }

    #[test]
    fn youtube_image_emoji_become_words_with_pictures() {
        let pic = "https://yt3.ggpht.com/abc=w48-h48";
        let list = |alt: &str| vec![(alt.to_string(), pic.to_string())];
        let (text, refs) = yt_emoji(
            "lol:face-blue-covering-eyes:ok",
            &list(":face-blue-covering-eyes:"),
        );
        assert_eq!(text, "lol :face-blue-covering-eyes: ok");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].url, pic);
        assert_eq!(refs[0].name, ":face-blue-covering-eyes:");
        // twice in a row, and one ref for both
        let (text, refs) = yt_emoji(
            ":a::a:",
            &[(":a:".into(), pic.into()), (":a:".into(), pic.into())],
        );
        assert_eq!(text, ":a: :a:");
        assert_eq!(refs.len(), 1);
        // not a shortcut, not https, a name with a space: text as it came
        for (alt, url) in [
            ("smile", pic),
            (":x:", "http://a/b"),
            (":a b:", pic),
            ("::", pic),
        ] {
            let (text, refs) = yt_emoji("hi smile :x: :a b:", &[(alt.into(), url.into())]);
            assert_eq!(text, "hi smile :x: :a b:", "{alt}");
            assert!(refs.is_empty(), "{alt}");
        }
    }

    /// a first tab on a word nothing has offered yet, in a room of thousands: each set is read a fixed number of
    /// times, not once per candidate. best of several runs (load only adds time)
    #[test]
    fn a_first_tab_on_a_big_room_is_fast() {
        let mut set = EmoteSet::from_list((0..2500).map(|i| e(&format!("Po{i:04}Room"))));
        set.merge(EmoteSet::from_global_list(
            (0..1500).map(|i| e(&format!("Gl{i:04}Kappa"))),
        ));
        let mut times = Vec::new();
        for word in ["po", "gl", "kap", "roo", "po0", "gl1"] {
            let t0 = std::time::Instant::now();
            let got = set.offer(word);
            times.push(t0.elapsed().as_secs_f64() * 1e3);
            assert!(got.first.len() + got.rest.len() > 100, "{word}");
        }
        let best = times.iter().copied().fold(f64::MAX, f64::min);
        println!("first tab, 1.5k globals + 2.5k room: best {best:.1}ms of {times:.1?}");
        // a debug build on a loaded box (packaged-test, ci) runs this many times slower; the once-per-candidate walk it
        // guards against costs a tenth of a second in release and seconds in debug, so either ceiling still catches it
        let ceiling = if cfg!(debug_assertions) { 400.0 } else { 40.0 };
        assert!(best < ceiling, "{times:.1?}");
    }
}
