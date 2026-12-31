//! heatsync-core — the brain. protocol types, heat ramp, emote resolution, ws
//! parsing, mock feed, and the editing model. no terminal and no async. the one
//! thing it reaches out for is the clipboard (`clip` runs a helper and, failing
//! that, writes an OSC 52 to stdout); the clocks it reads itself are
//! `personal`'s, for how stale a chatter's emote set is, and the mock feed's
//! stamp on its demo lines — every other time is passed in, and so are keystrokes. every client is a thin face over this.
//!
//! The editing half (`key`, `edit`, `slash`) lived in the tui until a second
//! face needed it. None of it ever touched the terminal except for crossterm's
//! key type, which `key` now replaces — a face maps its own keystrokes into
//! `key::KeyEvent` and gets the same editor.

pub mod accounts;
pub mod block;
pub mod blockid;
pub mod catalog;
pub mod chain;
pub mod chanurl;
pub mod cheer;
pub mod clip;
pub mod cmds;
pub mod complete;
pub mod crossfollow;
pub mod cw;
pub mod devicelists;
pub mod devsync;
pub mod dupe;
pub mod edit;
pub mod emoji;
pub mod emote;
pub mod emotesets;
pub mod entitle;
pub mod events;
pub mod fav_lru;
pub mod favorites;
pub mod feedact;
pub mod filter;
pub mod followevents;
pub mod followimport;
pub mod followlink;
pub mod gif;
pub mod hashtag;
pub mod heat;
pub mod history;
pub mod hsbadge;
pub mod i18n;
pub mod intern;
pub mod iso;
pub mod joinrow;
pub mod key;
pub mod kickfollows;
pub mod kickleg;
pub mod kickwhy;
pub mod law;
pub mod layout;
#[cfg(test)]
mod ledger;
pub mod links;
pub mod list;
pub mod livedots;
pub mod localfollows;
pub mod localwatch;
pub mod lock;
pub mod logline;
pub mod mark;
pub mod markup;
pub mod mention;
mod mentionjoins;
pub mod menuact;
pub mod mock;
mod mockchat;
pub mod modlog;
pub mod modpanel;
pub mod namebook;
pub mod namecolor;
pub mod notes;
pub mod notice;
pub mod only;
pub mod ownname;
pub mod pace;
pub mod paint;
pub mod paintfilm;
pub mod paintfx;
pub mod people;
pub mod personal;
pub mod plustenure;
pub mod posttickets;
pub mod pred;
pub mod proto;
pub mod rate;
pub mod replay;
pub mod resume;
pub mod room;
pub mod rules;
pub mod runs;
pub mod sanitize;
pub mod scenepal;
pub mod scroll;
pub mod seasons;
pub mod senderset;
pub mod sendfold;
pub mod sendto;
pub mod sharedroom;
pub mod shortcode;
pub mod slash;
pub mod social;
pub mod streamev;
pub mod streampoll;
pub mod stvlive;
pub mod subemotes;
pub mod tablegs;
pub mod tabsets;
pub mod tabwrite;
pub mod tally;
pub mod trending;
pub mod usage;
pub mod usercmd;
pub mod variants;
pub mod warm;
/// the site's shared vector files, as text, for the app crate's tests (feature `vectors`, off in a build).
#[cfg(feature = "vectors")]
pub mod vectors {
    /// shared/box.vectors.json: the message box
    pub const BOX: &str = include_str!("../tests/box.vectors.json");
    /// shared/settings-sync.vectors.json: what rides the account
    pub const SETTINGS_SYNC: &str = include_str!("../tests/settings-sync.vectors.json");
    /// tests/chat-parity.vectors.json: one recorded chat and the rows every app draws from it
    pub const CHAT_PARITY: &str = include_str!("../tests/chat-parity.vectors.json");
}
pub mod ytname;
pub mod ytstill;

use std::collections::{HashSet, VecDeque};

/// where a channel's chat comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Platform {
    Twitch,
    Kick,
    /// youtube live chat — a "channel" here is a live video id, an `@handle` or a `UC` channel id (`ytname`).
    Youtube,
}

impl Platform {
    /// the platform's name as the site writes it in a tab entry and a leg id.
    pub const fn id(self) -> &'static str {
        match self {
            Platform::Twitch => "twitch",
            Platform::Kick => "kick",
            Platform::Youtube => "youtube",
        }
    }

    /// the platform a tab entry or leg id names (`twitch`, `kick`, `youtube`).
    pub fn from_id(id: &str) -> Option<Platform> {
        match id {
            "twitch" => Some(Platform::Twitch),
            "kick" => Some(Platform::Kick),
            "youtube" => Some(Platform::Youtube),
            _ => None,
        }
    }

    /// the most characters one line may carry there (the site's CHAT_MAX_LEN).
    pub const fn max_chars(self) -> usize {
        match self {
            Platform::Twitch | Platform::Kick => 500,
            Platform::Youtube => 200,
        }
    }
}

/// what a tab shows. special tabs are virtual — fed by the app, not by joining
/// a channel — and pin left of the channel tabs in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TabKind {
    Channel,
    Feed,
    Whispers,
    Mentions,
    ModLog,
    /// a twitch vod's chat, replayed (`/vod`): never saved, never sends, takes no live line.
    Replay,
}

impl TabKind {
    /// every virtual tab, in pin order.
    pub const SPECIAL: [TabKind; 4] = [
        TabKind::Feed,
        TabKind::Whispers,
        TabKind::Mentions,
        TabKind::ModLog,
    ];

    /// the tab's label and its config / slash-command name.
    pub fn name(self) -> &'static str {
        match self {
            TabKind::Channel => "channel",
            TabKind::Mentions => "mentions",
            TabKind::Feed => "feed",
            TabKind::Whispers => "whispers",
            TabKind::ModLog => "modlog",
            TabKind::Replay => "replay",
        }
    }

    pub fn parse(s: &str) -> Option<TabKind> {
        TabKind::SPECIAL
            .into_iter()
            .find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }

    pub fn is_special(self) -> bool {
        self != TabKind::Channel
    }
}

/// a leading label on a line: where it came from, or what kind of row it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub text: String,
    pub kind: TagKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    /// the source channel of a mention — dim.
    Origin,
    /// the line's platform, as `[T]` / `[K]` / `[Y]`, in the platform's hue.
    Platform,
    /// feed: a top-level post / the thread starter (magenta) / a reply.
    Op,
    ThreadOp,
    Reply,
    /// feed: the row's heat number, in its heat tier's look (text unused —
    /// the number is read off `Message::heat` so updates land in place).
    Heat,
    /// feed: a plain `*` on a post that was edited — the server sends `edited_at`.
    Edited,
    Whisper,
    Dm,
    /// a message in a group dm thread: not a person's private line, so nothing answers it as one.
    Group,
}

impl Tag {
    pub fn new(text: &str, kind: TagKind) -> Tag {
        Tag {
            text: text.to_string(),
            kind,
        }
    }

    /// `[T]` / `[K]` / `[Y]`.
    pub fn platform() -> Tag {
        Tag::new("", TagKind::Platform)
    }
}

impl Platform {
    /// one-letter label: the `[T]` line mark and a tab's `·T` (the one source for both).
    pub fn letter(self) -> char {
        match self {
            Platform::Twitch => 'T',
            Platform::Kick => 'K',
            Platform::Youtube => 'Y',
        }
    }
}

/// what a badge is, normalized across platforms. twitch sends
/// `"broadcaster/1,moderator/1"`, kick sends `[{name, version}]` — both parse
/// into this one vocabulary (the extension's BADGE_SHORT set). a badge we
/// don't know keeps its first letter instead of vanishing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BadgeKind {
    Broadcaster,
    Moderator,
    Vip,
    Subscriber,
    Founder,
    Staff,
    GlobalMod,
    Verified,
    Og,
    Member,
    Premium,
    Turbo,
    Bits,
    Gifter,
    Predictions,
    Hype,
    Artist,
    Other(char),
}

/// a badge plus what picks its picture: twitch's set id + version (a
/// subscriber's version is its months tier), kick's count (a subscriber's is
/// its months; 0 = the frame carried none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Badge {
    pub kind: BadgeKind,
    pub ver: u16,
    /// twitch's own set id ("subscriber", "raging-wolf-helm"…), interned, "" when
    /// it isn't a plain id — the key half of its picture in a channel's badge map.
    pub set: &'static str,
    /// the version exactly as the wire sent it ("12", "blue-1"); `ver` is its number.
    pub wire_ver: &'static str,
    pub count: u16,
}

impl Badge {
    pub fn new(kind: BadgeKind) -> Badge {
        Badge {
            kind,
            ver: 0,
            set: "",
            wire_ver: "",
            count: 0,
        }
    }

    /// a platform badge name (matched case-insensitively) + its version → our
    /// vocabulary. an unknown name falls back to its first letter; a nameless
    /// one is dropped.
    pub fn from_name(name: &str, ver: u16) -> Option<Badge> {
        use BadgeKind as K;
        let lower = name.to_ascii_lowercase();
        let kind = match lower.as_str() {
            "broadcaster" | "owner" => K::Broadcaster,
            "moderator" => K::Moderator,
            "vip" => K::Vip,
            "subscriber" => K::Subscriber,
            "founder" => K::Founder,
            "staff" | "admin" => K::Staff,
            "global_mod" => K::GlobalMod,
            "verified" | "partner" => K::Verified,
            "og" => K::Og,
            "member" => K::Member,
            "premium" => K::Premium,
            "turbo" => K::Turbo,
            "bits" | "bits-leader" | "anonymous-cheerer" => K::Bits,
            "sub-gifter" | "sub_gifter" | "sub-gift-leader" => K::Gifter,
            "predictions" => K::Predictions,
            "hype-train" => K::Hype,
            "artist" | "artist-badge" => K::Artist,
            other => K::Other(other.chars().next().filter(|c| c.is_alphanumeric())?),
        };
        Some(Badge {
            kind,
            ver,
            set: crate::intern::intern(&lower),
            wire_ver: crate::intern::intern(&ver.to_string()),
            count: 0,
        })
    }

    /// single-cell glyph — badges must never widen a line by more than one
    /// column each.
    pub fn glyph(self) -> char {
        use BadgeKind as K;
        match self.kind {
            K::Broadcaster => 'B',
            K::Moderator => 'M',
            K::Vip => 'V',
            K::Subscriber => 'S',
            K::Founder => 'F',
            K::Staff => 'A',
            K::GlobalMod => 'G',
            K::Verified => '✓',
            K::Og => 'O',
            K::Member => 'm',
            K::Premium => 'P',
            K::Turbo => 'T',
            K::Bits => '◆',
            K::Gifter => '✦',
            K::Predictions => '%',
            K::Hype => 'H',
            K::Artist => 'a',
            K::Other(c) => c.to_ascii_uppercase(),
        }
    }
}

/// what kind of non-chat event a [`Note`] marks. one vocabulary across
/// platforms — a kick gift bomb and a twitch submysterygift are both `Gift`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoteKind {
    /// new subscription or resub (paid, prime, membership).
    Sub,
    /// gifted subs — single or bomb.
    Gift,
    /// money thrown at the stream: bits, kicks, superchats, superstickers.
    Cheer,
    /// raid — incoming or outgoing.
    Raid,
    /// channel point redemption.
    Redeem,
    /// stream went live.
    Live,
    /// stream went offline.
    Offline,
    /// game/category or title change.
    Category,
    /// announcement or generic system notice.
    Notice,
    /// heat spike — chat is going off.
    Spike,
    /// a twitch hype train starting or ending.
    Hype,
    /// moderation: ban / timeout / chat clear.
    Mod,
    /// a streamer announcement, tinted by the color they picked.
    Announce(Tint),
    /// watch streak shared in chat.
    Streak,
    /// viewer milestone.
    Milestone,
    /// charity donation.
    Charity,
    /// a mod's anniversary (twitch modiversary).
    ModAnniv,
    /// a first-time chatter's welcome (ritual / new_chatter).
    Ritual,
    /// room mode change: slow, emote-only, followers-only, sub-only.
    Mode,
    /// the room's 7tv emotes changed live: added, removed, renamed.
    Emotes,
    /// a twitch shoutout the room gave or got.
    Shout,
    /// what a feed says about itself, not an event of the stream (youtube: not live right now): gray text,
    /// no mark, no fill.
    Quiet,
}

/// where a hype train line stands. the start and the standing frames after it are ONE row (the standing re-words
/// the open one in place, see [`Channel::record`]); the end is a row of its own and closes the train.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Train {
    Running,
    Standing,
    Ended,
}

/// an announcement's color, mapped onto the ansi palette: twitch's PRIMARY is
/// the plain one, ORANGE reads as yellow, PURPLE as magenta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tint {
    Plain,
    Blue,
    Green,
    Yellow,
    Magenta,
}

impl Tint {
    /// twitch's `msg-param-color` → tint; anything unknown stays plain.
    pub fn from_name(s: &str) -> Tint {
        match s.to_ascii_uppercase().as_str() {
            "BLUE" => Tint::Blue,
            "GREEN" => Tint::Green,
            "ORANGE" => Tint::Yellow,
            "PURPLE" => Tint::Magenta,
            _ => Tint::Plain,
        }
    }
}

/// where a line you just typed stands, until its own echo comes back and the real
/// line takes its place. the site, the extension and the desktop app say the same
/// three things: still going, gone out with no word back, or turned down (with why).
#[derive(Clone, Debug, PartialEq)]
pub enum SendMark {
    Pending,
    /// automod is holding it for a mod: it may still post, so it is not a refusal and not
    /// handed back to the box (the app gives up on it after a while).
    Held,
    Unconfirmed,
    Refused(String),
}

/// one feed of a line sent to several: where it stands there. `mark` None = that
/// feed echoed it. the row carries these while any feed has not answered or refused.
#[derive(Clone, Debug, PartialEq)]
pub struct SendLeg {
    pub platform: Platform,
    pub channel: String,
    /// the name the line posts under on this feed.
    pub user: String,
    pub mark: Option<SendMark>,
}

/// per-line extras that change how a chat line looks, grouped so a new face
/// only has to carry one field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    /// a went-live or switched row that more than one platform told: the platforms besides the row's own,
    /// in the order they told it (one row, a mark each; see [`joinrow`]).
    pub also: Vec<Platform>,
    /// the id a went-live or switched row answers to, so a later telling of it can find it again.
    pub row: String,
    /// a went-live (true) or switched (false) row of a stream, with the game it names in lowercase: what tells a
    /// switch that only echoes the go-live beside it (`streamev::echoed`).
    pub beat: Option<(bool, String)>,
    /// this line is a later telling of the open row `row`: it adds its platform there instead of drawing.
    pub joins: bool,
    /// a hype train line: the start, a standing (which re-words the open start) or the end.
    pub train: Option<Train>,
    /// a mod log row: what the action was, for the tab's filter.
    pub act: Option<modlog::Kind>,
    /// the text of the message being replied to (sanitized, may be empty).
    pub reply_text: String,
    /// `/me` — rendered in the user's color, italic.
    pub action: bool,
    /// the user's first message in this channel.
    pub first: bool,
    /// the bits a cheer carried (0 = not a cheer): what a `cheer` or `bits >` rule reads.
    pub bits: u32,
    /// redeemed "highlight my message" — the row wears the teal fill.
    pub highlight: bool,
    /// wall-clock seconds when the line landed (0 = unknown) — for `HH:MM`.
    pub ts: u64,
    /// the room this line came from (its channel on `Message::platform`); empty
    /// when unknown. a merged tab reads each row against its own room's emotes.
    pub channel: String,
    /// the platform's id of the line this row repeats from a room (a mention's), empty when it keeps none:
    /// what finds the line again in the room's own tab.
    pub source_id: String,
    /// a line this app says about itself (a confirmation, a refusal), not something that
    /// happened on a platform: it wears no platform mark, in a merged tab or anywhere.
    pub local: bool,
    /// set on the stand-in row for a line you sent, until its echo replaces it.
    pub send: Option<SendMark>,
    /// which of the tab's alternating zebra stripes this line wears. stamped once,
    /// when the line lands, from its neighbour — so it keeps its stripe as the
    /// list scrolls, evicts or has history prepended.
    pub stripe: bool,
    /// a line sent to several feeds is one row: its feeds, first leg first (twitch, else
    /// kick, else youtube). empty = a single send, `send` alone says where it stands.
    pub send_legs: Vec<SendLeg>,
    /// which feeds a still-open send is waiting on, said under the mark (terse, translated).
    pub send_note: String,
    /// a person timed out or banned: this row stands for that, and joins the run above it
    /// (see [`runs`]).
    pub run: Option<Box<runs::Run>>,
    /// the id of the line this one answers, and of the first line of its chain (see [`chain`]).
    pub parent: String,
    pub root: String,
    /// what the filters decided about this line (`filter::HIDDEN`, ...); 0 = shown as it is.
    pub look: u8,
    /// the id of the other channel's room when this line is its shared-chat copy (see
    /// [`sharedroom`]); empty on a line that is this room's own.
    pub shared: String,
    /// the line is a heatsync send: the feeds that have answered it (see [`sendfold`]).
    pub sent: Option<sendfold::Sent>,
    /// when the platform says it was said, in ms (0 = unknown).
    pub said_ms: u64,
    /// the relay's own count for this line in its room (`_seq` on a kick frame; 0 = none): what a
    /// socket that comes back says it last heard, so the relay resends only what came after.
    pub ring: u64,
    /// the line is under one of your own names.
    pub mine: bool,
    /// a youtube line's video id, kept only with a video id's shape ([`ytname::video_id`]): youtube's logo on the
    /// line links to it. empty when the line carries none.
    pub video: String,
    /// the send id the copy carries on the wire (a youtube poll tag), if any.
    pub sid: String,
    /// a youtube member's badge picture, as the line's frame gave it (an address, believed only on youtube's own
    /// hosts): the app takes it into its room's badge pictures when the line arrives and drops it from the row.
    pub badge_art: Option<Box<str>>,
    /// the client nonce twitch echoed on the copy, if any.
    pub nonce: String,
    /// the emote ticket the line came with (see [`dupe::strip_marks`]): its sender's picks, asked for
    /// by number. `None` on a line with none.
    pub ticket: Option<u32>,
    /// the stream-event switch that holds this line (see [`events`]); `None` on chat and on every
    /// line no switch holds.
    pub event: Option<events::Switch>,
    /// a feed post that quotes another: who wrote the quoted post and its first line (cleaned, cut), the
    /// card the site draws under the post. `None` on a post with no quote, and on one whose quoted post is
    /// gone, hidden or blocked (the server then sends no `quoted_message`).
    pub quote: Option<(String, String)>,
    /// a feed post's author by heatsync user id (empty on every other line, and on a post that came without
    /// one): what tells your own post, the one you may edit and delete.
    pub author: String,
    /// a feed post with no account behind it (no author id, or the site's "Anonymous"): what the "hide
    /// anonymous posts" switch hides.
    pub anon: bool,
    /// the feed post a chat tab's inline row repeats (its base36 id; empty on every other line): the row
    /// carries no room id, so no room action can reach it, and `r` on it answers this post.
    pub post: String,
    /// a group dm line's thread (empty on every other line): where an answer or a delete goes.
    pub dm_thread: String,
    /// a whisper or dm you sent, told back in the chat you sent it from (`you ► name: words`): the name it
    /// went to. empty on every other line, and on a copy of one that came to you.
    pub whisper_to: String,
}

/// a non-chat event shown inline in the chat flow. `what` is the human
/// headline ("resubscribed for 14 months", "raiding with 500 viewers") — the
/// message's `user` is the actor and its `text` carries any attached user
/// message (a resub message, a redemption input), which renders like chat.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub kind: NoteKind,
    pub what: String,
}

/// one chat line. `heat` is the channel's heat snapshotted at arrival, so a
/// message sent during a spike stays warm in scrollback. `color` is the user's
/// chat color (hex) if the platform sent one.
#[derive(Clone, Debug)]
pub struct Message {
    /// where this line came from — a merged tab interleaves platforms, and
    /// each line keeps its origin for display.
    pub platform: Platform,
    pub user: String,
    pub text: String,
    pub color: Option<String>,
    pub badges: Vec<Badge>,
    /// username this message replies to, when the platform sent one.
    pub reply_to: Option<String>,
    /// the platform's message id, when the relay sent one.
    pub id: Option<String>,
    /// set when a mod removed this line: the marker ("deleted", "timed out
    /// 10m"…). the line stays in scrollback, struck through.
    pub gone: Option<String>,
    /// set when this line is an event (sub, raid, redemption, live…) rather
    /// than plain chat — it renders as an inline notice.
    pub note: Option<Note>,
    /// the sender's heatsync paint-space id (twitch user id, `kick_<id>`,
    /// `yt_<UC id>`), when the relay sent one — keys name paints and colors.
    pub uid: Option<String>,
    pub extra: Extra,
    /// this line's own emote refs (see [`emote::segments_with`]), built once
    /// when the line lands; None for lines that carry none (system, twitch history).
    pub emotes: Option<std::sync::Arc<emote::EmoteSet>>,
    /// leading labels (mention origin, feed `[OP]`, `[whisper]`…); empty on
    /// ordinary chat.
    pub tags: Vec<Tag>,
    pub heat: f64,
}

/// a channel's pinned message — one line in a bar above chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub id: String,
    pub user: String,
    pub text: String,
}

impl Message {
    /// the per-message ref set, empty when the line carries none.
    pub fn refs(&self) -> &emote::EmoteSet {
        self.emotes.as_deref().unwrap_or(emote::EmoteSet::none())
    }
}

/// the platform message ids a tab has already drawn, so one message is one row
/// however many times it is handed over: the server replays a joined room's
/// backlog on every (re)subscribe, history overlaps the live tail, a second tab
/// joins the same room. keyed by platform + channel + id, never by text (two
/// people saying the same words are two lines). bounded: the oldest id is
/// forgotten first, and it reaches back past what the ring itself still holds.
#[derive(Clone, Debug, Default)]
struct Shown {
    ids: HashSet<(Platform, String)>,
    order: VecDeque<(Platform, String)>,
    cap: usize,
}

impl Shown {
    /// true the first time `(platform, channel, id)` is seen, false after.
    fn first(&mut self, platform: Platform, channel: &str, id: &str) -> bool {
        let key = (
            platform,
            format!("{}\u{1}{id}", channel.to_ascii_lowercase()),
        );
        if self.ids.contains(&key) {
            return false;
        }
        if self.order.len() >= self.cap {
            if let Some(old) = self.order.pop_front() {
                self.ids.remove(&old);
            }
        }
        self.ids.insert(key.clone());
        self.order.push_back(key);
        true
    }
}

/// one chip of a merged tab's send row: a source, and whether the line goes there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendChip {
    /// the send rule's id for the source (`twitch`, or `twitch:f_one1` for a second channel of a platform).
    pub leg: String,
    pub platform: Platform,
    pub name: String,
    /// its mark on screen: `T`, or `T2` when the tab holds two or more of that platform.
    pub tag: String,
    pub on: bool,
    /// this account cannot send on that platform.
    pub unlinked: bool,
}

/// live state for a single channel. bounded ring buffer — a raid can flood
/// forever and we never grow past `cap` (resource-conscious).
/// heat is a decaying counter driven by message arrivals.
#[derive(Clone, Debug)]
pub struct Channel {
    /// a real channel, or one of the virtual tabs (see [`TabKind`]).
    pub kind: TabKind,
    pub name: String,
    /// primary source — sends target it, and it leads the tab label.
    pub platform: Platform,
    /// further sources merged into this tab (a `+`-joined channel). their
    /// lines interleave into the one ring in arrival order.
    pub extra: Vec<(Platform, String)>,
    /// which of the tab's sources a line goes to (one, until the person chooses more).
    pub send: sendto::Targets,
    pub heat: f64,
    /// wall-clock ms of the last heat update — decay is computed against it.
    pub last_ms: u64,
    /// chat lines a minute, for the tab bar (see [`rate`]).
    pub rate: rate::Rate,
    pub messages: VecDeque<Message>,
    /// live lines recorded since the tab was last on screen.
    unread: u32,
    /// one of them pinged the user.
    pinged: bool,
    /// one of them was a stream event.
    evented: bool,
    /// the channel's pinned message, while it has one.
    pin: Option<Pin>,
    /// id of the pin the user dismissed — it stays hidden until a new one lands.
    pin_dismissed: Option<String>,
    /// the absolute number (see [`scroll`]) the next live line will get: the held lines are
    /// `seq - len .. seq`. numbering starts at [`scroll::ORIGIN`]. it moves for a line
    /// appended at the live end and for nothing else — never for a re-judge, never for
    /// history landing in front (those leave every number where it was), so a parked view
    /// or a read mark keeps its line. to take a line out, use [`Channel::remove_line`].
    pub seq: u64,
    /// scrolled back: the absolute number (see [`scroll`]) of the newest line in view.
    /// `None` = following live. new lines never move it.
    pub view: Option<u64>,
    /// where reading stopped when the tab was last left: the absolute number of the newest
    /// line read. lines after it are new.
    pub read: Option<u64>,
    cap: usize,
    /// ids of the lines already drawn here — see [`Shown`].
    shown: Shown,
    /// what this tab was told about sends (see [`sendfold`]).
    fold: sendfold::Book,
    /// who this tab has heard, for colouring a tagged name in a line.
    pub names: namebook::NameBook,
    /// the words of the last line shown here, for hiding repeats (`filter`).
    pub last_text: String,
    /// people hidden in this tab only (`/hide`, until restart), lowercase logins.
    pub hidden_users: HashSet<String>,
    /// people muted by many in this channel (community mutes, when switched on): `platform:login`, or the
    /// bare login when the list names no platform. memory only, asked again every few minutes.
    pub crowd: HashSet<String>,
    /// a merged tab showing one platform's lines only (`/only kick`), until it is cleared or the app
    /// ends; None shows every leg.
    pub only: Option<Platform>,
    /// the stream's stats as this run saw its chat (`/summary`); None until a live line is counted.
    pub tally: Option<Box<tally::Tally>>,
    /// a youtube tab named by a video or a channel id: the channel's own name once its stream
    /// says it (memory only). the label shows it; the name stays the key.
    pub owner: String,
    /// a replay tab's vod and clock, once the vod has answered.
    pub replay: Option<Box<replay::Replay>>,
}

/// what a tab has waiting, for its color: nothing, chat, a stream event, or a ping.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unread {
    None,
    Chat,
    /// a stream event (went live / offline / game switch) landed unseen.
    Event,
    Ping,
}

impl Channel {
    /// `cap` is how many lines the ring holds (at least 1: a ring of nothing could not
    /// keep the line it was just given).
    pub fn new(name: &str, platform: Platform, cap: usize) -> Channel {
        let cap = cap.max(1);
        Channel {
            kind: TabKind::Channel,
            name: name.to_string(),
            platform,
            extra: Vec::new(),
            send: sendto::Targets::default(),
            heat: 0.0,
            last_ms: 0,
            rate: rate::Rate::default(),
            messages: VecDeque::with_capacity(cap),
            unread: 0,
            pinged: false,
            evented: false,
            pin: None,
            pin_dismissed: None,
            seq: scroll::ORIGIN,
            view: None,
            read: None,
            cap,
            names: Default::default(),
            last_text: String::new(),
            hidden_users: HashSet::new(),
            crowd: HashSet::new(),
            only: None,
            tally: None,
            owner: String::new(),
            replay: None,
            fold: Default::default(),
            shown: Shown {
                cap: cap.saturating_mul(4),
                ..Shown::default()
            },
        }
    }

    /// a virtual tab. it joins nothing: `subs()` is empty, so no line ever
    /// matches it and no part / emote / history call is made for it.
    pub fn special(kind: TabKind, cap: usize) -> Channel {
        Channel {
            kind,
            ..Channel::new(kind.name(), Platform::Twitch, cap)
        }
    }

    /// append a line to a virtual tab: counts as unread, but keeps the row's
    /// own heat (a feed row's heat is the server's, not ours).
    pub fn deliver(&mut self, mut msg: Message) {
        if self.messages.len() == self.cap {
            self.messages.pop_front();
        }
        self.stamp_tail(&mut msg);
        self.messages.push_back(msg);
        self.seq += 1;
        self.unread = self.unread.saturating_add(1);
    }

    /// `/lclear`: every line here goes, for this screen only (nothing is asked of a platform). a line
    /// already drawn stays known, so a replay of the room's backlog never brings it back. false = there
    /// was nothing to clear.
    pub fn clear_local(&mut self) -> bool {
        if self.messages.is_empty() {
            return false;
        }
        self.messages.clear();
        self.view = None;
        self.read = None;
        self.unread = 0;
        self.pinged = false;
        self.evented = false;
        true
    }

    /// a line you said yourself: shown like any other, but never news (it adds nothing to the unread count).
    pub fn deliver_own(&mut self, msg: Message) {
        let unread = self.unread;
        self.deliver(msg);
        self.unread = unread;
    }

    /// the zebra stripe the next line at the end of the tab wears: the other one.
    pub fn next_stripe(&self) -> bool {
        // hidden lines are not drawn, so the stripe alternates over the shown ones
        self.messages
            .iter()
            .rev()
            .find(|m| !filter::hidden(m))
            .is_some_and(|m| !m.extra.stripe)
    }

    /// the stripe a line wears when it goes in at `at`: the other one from the last SHOWN line
    /// before it (a hidden line takes no turn — the one rule `next_stripe` and the cold merge use).
    fn stripe_before(&self, at: usize) -> bool {
        self.messages
            .range(..at)
            .rev()
            .find(|m| !filter::hidden(m))
            .is_some_and(|m| !m.extra.stripe)
    }

    fn stamp_tail(&self, msg: &mut Message) {
        msg.extra.stripe = self.next_stripe();
    }

    /// lines not yet seen on this tab (a hidden line is not one).
    pub fn unread_count(&self) -> u32 {
        self.unread
    }

    /// the tab's unread state.
    pub fn unread(&self) -> Unread {
        if self.pinged {
            Unread::Ping
        } else if self.evented {
            Unread::Event
        } else if self.unread > 0 {
            Unread::Chat
        } else {
            Unread::None
        }
    }

    /// flag the most recent line as a ping (caller knows who "me" is).
    pub fn ping(&mut self) {
        self.pinged = true;
    }

    /// a pin arrived (`Some`) or was cleared (`None`).
    pub fn set_pin(&mut self, pin: Option<Pin>) {
        self.pin = pin;
    }

    /// the pin to show, unless the user dismissed this very one.
    pub fn visible_pin(&self) -> Option<&Pin> {
        self.pin
            .as_ref()
            .filter(|p| self.pin_dismissed.as_deref() != Some(p.id.as_str()))
    }

    /// the tab is being left: the newest line is the last one read — unless the view is
    /// scrolled back, then nothing newer was seen and the mark stays where it was.
    pub fn mark_read(&mut self) {
        if self.view.is_none() && !self.messages.is_empty() {
            self.read = Some(self.seq - 1);
        }
    }

    /// hide the current pin (a newer one will show again). false = none shown.
    pub fn dismiss_pin(&mut self) -> bool {
        let id = self.visible_pin().map(|p| p.id.clone());
        let some = id.is_some();
        if some {
            self.pin_dismissed = id;
        }
        some
    }

    /// flag the tab as holding an unseen stream event.
    pub fn flag_event(&mut self) {
        self.evented = true;
    }

    /// add a client-side line (a send rejection, a connection notice): keeps the
    /// cap, but touches neither heat nor unread — it is not chat.
    pub fn system(&mut self, mut msg: Message) {
        // a timeout or ban right under another folds into it: no new row
        if let Some(inc) = msg.extra.run.as_deref() {
            if let Some(run) = self
                .messages
                .back_mut()
                .and_then(|l| l.extra.run.as_deref_mut())
            {
                run.add(inc);
                return;
            }
        }
        self.names.note(&msg);
        if self.messages.len() == self.cap {
            self.messages.pop_front();
        }
        self.stamp_tail(&mut msg);
        self.messages.push_back(msg);
        self.seq += 1;
    }

    /// slot a line in by its own time (`extra.ts`, seconds) — a replayed or
    /// back-dated event, not news: no heat, no unread, no ping. it lands after
    /// the last line that is not newer than it. false = it would sit older than
    /// everything in a full ring, so it is dropped.
    pub fn insert_by_ts(&mut self, mut msg: Message) -> bool {
        self.names.note(&msg);
        let marks = self.marks();
        let at = self
            .messages
            .iter()
            .rposition(|m| m.extra.ts <= msg.extra.ts)
            .map_or(0, |i| i + 1);
        let full = self.messages.len() == self.cap;
        if full {
            if at == 0 {
                return false;
            }
            self.messages.pop_front();
            msg.extra.stripe = self.stripe_before(at - 1);
            self.messages.insert(at - 1, msg);
        } else {
            msg.extra.stripe = self.stripe_before(at);
            self.messages.insert(at, msg);
        }
        // a line was appended to the ring: the lines older than it keep their numbers, the
        // ones after it move with it, and the oldest goes when the ring was full
        self.seq += 1;
        self.carry(marks, |i| match (full, i < at) {
            (true, true) => i.saturating_sub(1),
            (false, false) => i + 1,
            _ => i,
        });
        true
    }

    /// take the line at `idx` out of the ring (a send's stand-in giving way). the lines older
    /// than it keep their numbers, and a view or read mark on a later one moves with its line.
    pub fn remove_line(&mut self, idx: usize) -> Option<Message> {
        let marks = self.marks();
        let gone = self.messages.remove(idx)?;
        self.seq -= 1;
        self.carry(marks, |i| match i.cmp(&idx) {
            std::cmp::Ordering::Less => i,
            std::cmp::Ordering::Equal => idx.saturating_sub(1),
            std::cmp::Ordering::Greater => i - 1,
        });
        Some(gone)
    }

    /// put older lines (oldest first, no time to merge them by) in front of everything held:
    /// history, not news — no heat, no unread, no ping. every held line keeps its number.
    /// over the cap the oldest go.
    pub fn prepend(&mut self, older: Vec<Message>) {
        if older.is_empty() {
            return;
        }
        let marks = self.marks();
        let was = (self.seq, self.messages.len());
        for m in &older {
            self.names.note(m);
        }
        let out = older
            .into_iter()
            .map(|m| (m, true))
            .chain(self.messages.drain(..).map(|m| (m, false)))
            .collect();
        self.settle(out, was, marks);
    }

    /// where `view` and `read` sit among the held lines, as indexes — taken before the held
    /// lines move, for [`Channel::carry`] to put back.
    fn marks(&self) -> [Option<usize>; 2] {
        let (seq, len) = (self.seq, self.messages.len());
        [self.view, self.read].map(|m| m.and_then(|a| scroll::index_of(seq, len, a)))
    }

    /// `view` and `read` back onto the lines they were on: `at` says where the line that was at
    /// an old index is now (past the end or before the start snaps to the nearest held line).
    fn carry(&mut self, marks: [Option<usize>; 2], at: impl Fn(usize) -> usize) {
        let (seq, len) = (self.seq, self.messages.len());
        if len == 0 {
            return;
        }
        let [view, read] = marks.map(|m| m.map(|i| scroll::abs_of(seq, len, at(i).min(len - 1))));
        self.view = view.or(self.view);
        self.read = read.or(self.read);
    }

    /// a mod removed lines: mark every matching chat line (events are never
    /// struck). returns how many were marked. the caller has already routed
    /// `d` to this tab; platform and room are checked per line (a merged tab holds
    /// several rooms, and a ban in one is not a ban in the other). a line or a delete
    /// that names no room matches any.
    pub fn apply(&mut self, d: &proto::Delete) -> usize {
        let mut n = 0;
        // an unban takes the strike off a person's lines a ban or timeout put it on; a line a mod deleted, or a
        // clear of the whole chat took, stays struck
        let (deleted, cleared) = (
            crate::i18n::tr("proto.deleted"),
            crate::i18n::tr("proto.cleared"),
        );
        for m in self.messages.iter_mut() {
            if m.platform != d.platform || m.note.is_some() {
                continue;
            }
            let room = m.extra.channel.as_str();
            if !d.channel.is_empty() && !room.is_empty() && !room.eq_ignore_ascii_case(&d.channel) {
                continue;
            }
            if let proto::Target::Unban(u) = &d.target {
                if !m.user.is_empty()
                    && m.user.eq_ignore_ascii_case(u)
                    && m.gone
                        .as_deref()
                        .is_some_and(|g| g != deleted && g != cleared)
                {
                    m.gone = None;
                    n += 1;
                }
                continue;
            }
            if m.gone.is_some() {
                continue;
            }
            let hit = match &d.target {
                proto::Target::Msg(id) => m.id.as_deref() == Some(id.as_str()),
                proto::Target::User(u) => !m.user.is_empty() && m.user.eq_ignore_ascii_case(u),
                proto::Target::Author(id) => m.uid.as_deref() == Some(id.as_str()),
                proto::Target::All => true,
                proto::Target::Unban(_) => false,
            };
            if hit {
                m.gone = Some(d.label.clone());
                n += 1;
            }
        }
        n
    }

    /// the tab is on screen — everything it holds is now seen.
    pub fn mark_seen(&mut self) {
        self.unread = 0;
        self.pinged = false;
        self.evented = false;
    }

    /// every source feeding this tab, primary first.
    pub fn subs(&self) -> impl Iterator<Item = (Platform, &str)> {
        // a virtual tab has no sources — it must never match a line or be parted.
        let own = (self.kind == TabKind::Channel).then_some((self.platform, self.name.as_str()));
        own.into_iter()
            .chain(self.extra.iter().map(|(p, n)| (*p, n.as_str())))
    }

    /// the number of the source `name` among this tab's sources of `platform`, 1 for the first (the primary
    /// one): the tile's number (`[T2]`). None when the tab holds one source of that platform (a lone channel
    /// wears no number). a line that names no room is the platform's first source.
    pub fn leg_no(&self, platform: Platform, name: &str) -> Option<usize> {
        let of: Vec<&str> = self
            .subs()
            .filter(|(p, _)| *p == platform)
            .map(|(_, n)| n)
            .collect();
        if of.len() < 2 {
            return None;
        }
        if name.is_empty() {
            return Some(1);
        }
        of.iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .map(|i| i + 1)
    }

    /// a source's short mark in a tab name: `T`, or `T2` when the tab holds two or more of that platform.
    pub fn leg_tag(&self, platform: Platform, name: &str) -> String {
        match self.leg_no(platform, name) {
            Some(n) => format!("{}{n}", platform.letter()),
            None => platform.letter().to_string(),
        }
    }

    /// a source's name in prose: `twitch`, or `twitch2` when the tab holds two or more of that platform.
    pub fn leg_name(&self, platform: Platform, name: &str) -> String {
        match self.leg_no(platform, name) {
            Some(n) => format!("{}{n}", platform.id()),
            None => platform.id().to_string(),
        }
    }

    /// can this tab take one more source on `platform` (`tablegs`: six in all, two of them youtube).
    pub fn room_for(&self, platform: Platform) -> bool {
        let have: Vec<Platform> = self.subs().map(|(p, _)| p).collect();
        tablegs::room_for(&have, platform)
    }

    /// the source at `at` (0 = the primary, then the extras in order) as (platform, name).
    pub fn source(&self, at: usize) -> Option<(Platform, String)> {
        self.subs().nth(at).map(|(p, n)| (p, n.to_string()))
    }

    /// retype the source at `at`: same platform, a new name, same place in the tab.
    pub fn rename_source(&mut self, at: usize, name: &str) {
        match at {
            0 => self.name = name.to_string(),
            i => {
                if let Some(e) = self.extra.get_mut(i - 1) {
                    e.1 = name.to_string();
                }
            }
        }
    }

    /// take the source at `at` out. the last source stays (that is leaving the tab, not editing it), and
    /// taking the primary out promotes the first extra to lead. returns what left.
    pub fn remove_source(&mut self, at: usize) -> Option<(Platform, String)> {
        if self.extra.is_empty() || at > self.extra.len() {
            return None;
        }
        if at == 0 {
            let (np, nn) = self.extra.remove(0);
            let gone = (self.platform, std::mem::replace(&mut self.name, nn));
            self.platform = np;
            Some(gone)
        } else {
            Some(self.extra.remove(at - 1))
        }
    }

    /// does a line for (platform, channel) belong to this tab?
    pub fn matches(&self, platform: Platform, name: &str) -> bool {
        // a replay shows the past: nothing live lands in it
        self.kind != TabKind::Replay
            && self
                .subs()
                .any(|(p, n)| p == platform && n.eq_ignore_ascii_case(name))
    }

    /// the id a rule scoped to a channel names this tab by (the extension's tab id): its twitch name, else
    /// its kick slug, else its own name; lowercase.
    pub fn rule_id(&self) -> String {
        let of = |p| self.subs().find(|s| s.0 == p).map(|s| s.1.to_lowercase());
        of(Platform::Twitch)
            .or_else(|| of(Platform::Kick))
            .unwrap_or_else(|| self.name.to_lowercase())
    }

    /// the tab's sources as the send rule names them: a platform's first source is its primary (its id is
    /// the platform), any later one of the same platform is an extra (`platform:name`). in the tab's order:
    /// the primaries as twitch, kick, youtube, then the extras as written.
    pub fn legs(&self) -> Vec<sendto::Leg<'_>> {
        let (mut primaries, mut extras): (Vec<sendto::Leg>, Vec<sendto::Leg>) = (vec![], vec![]);
        for (platform, name) in self.subs() {
            let first = !primaries.iter().any(|l| l.platform == platform);
            let leg = sendto::Leg {
                id: if first {
                    platform.id().to_string()
                } else {
                    sendto::leg_key(platform, name)
                },
                platform,
                name,
            };
            if first {
                primaries.push(leg);
            } else {
                extras.push(leg);
            }
        }
        primaries.sort_by_key(|l| sendto::ORDER.iter().position(|o| *o == l.platform.id()));
        primaries.extend(extras);
        primaries
    }

    /// the sources a line typed here goes to: the tab's choice, or its one default channel (`sendto`).
    /// `skip` = platforms this account cannot send on, `live` = sources whose stream is live now,
    /// `reply` = the source of the line being answered (platform, room).
    pub fn send_legs(
        &self,
        skip: &[Platform],
        live: &dyn Fn(Platform, &str) -> bool,
        reply: Option<(Platform, &str)>,
    ) -> Vec<(Platform, &str)> {
        let legs = self.legs();
        let linked: Vec<&str> = legs.iter().map(|l| l.id.as_str()).collect();
        let skip: Vec<&str> = skip.iter().map(|p| p.id()).collect();
        let live: Vec<&str> = legs
            .iter()
            .filter(|l| live(l.platform, l.name))
            .map(|l| l.id.as_str())
            .collect();
        let reply = reply.and_then(|r| sendto::leg_of(&legs, r));
        let on = self.send.resolve(&linked, &skip, &live, reply);
        legs.iter()
            .filter(|l| on.contains(&l.id))
            .map(|l| (l.platform, l.name))
            .collect()
    }

    /// the key that steps the send to the next source: it becomes the only one chosen. false = the tab
    /// has nowhere else to step (one source, or every other one cannot be sent on).
    pub fn step_send(&mut self, skip: &[Platform], live: &dyn Fn(Platform, &str) -> bool) -> bool {
        let legs = self.legs();
        let linked: Vec<&str> = legs.iter().map(|l| l.id.as_str()).collect();
        let skip: Vec<&str> = skip.iter().map(|p| p.id()).collect();
        let live: Vec<&str> = legs
            .iter()
            .filter(|l| live(l.platform, l.name))
            .map(|l| l.id.as_str())
            .collect();
        match self.send.next_leg(&linked, &skip, &live) {
            Some(next) => {
                self.send = sendto::Targets::only(&linked, &next);
                true
            }
            None => false,
        }
    }

    /// flip one source in or out of the send. false = it would leave none (or the tab has no such source).
    pub fn toggle_send(
        &mut self,
        leg: &str,
        on: bool,
        skip: &[Platform],
        live: &dyn Fn(Platform, &str) -> bool,
    ) -> bool {
        let legs = self.legs();
        let linked: Vec<&str> = legs.iter().map(|l| l.id.as_str()).collect();
        let skip: Vec<&str> = skip.iter().map(|p| p.id()).collect();
        let live: Vec<&str> = legs
            .iter()
            .filter(|l| live(l.platform, l.name))
            .map(|l| l.id.as_str())
            .collect();
        match self.send.toggled(&linked, &skip, &live, leg, on) {
            Some(t) => {
                self.send = t;
                true
            }
            None => false,
        }
    }

    /// one chip per source of the tab, in the tab's order (the site's send strip): its short mark (`T`, `T2`),
    /// whether the line goes there now, and whether this account cannot send on its platform. fewer than two
    /// chips = nothing to choose.
    pub fn send_chips(
        &self,
        skip: &[Platform],
        live: &dyn Fn(Platform, &str) -> bool,
        reply: Option<(Platform, &str)>,
    ) -> Vec<SendChip> {
        let on = self.send_legs(skip, live, reply);
        self.legs()
            .into_iter()
            .map(|l| SendChip {
                tag: self.leg_tag(l.platform, l.name),
                on: on.iter().any(|(p, n)| *p == l.platform && *n == l.name),
                unlinked: skip.contains(&l.platform),
                leg: l.id,
                platform: l.platform,
                name: l.name.to_string(),
            })
            .collect()
    }

    /// the key of chip `at` (0 = the first in the tab's order): that source in or out of the send. `None` = no
    /// such chip; `Some(false)` = it is the last one on and stays; `Some(true)` = flipped.
    pub fn flip_chip(
        &mut self,
        at: usize,
        skip: &[Platform],
        live: &dyn Fn(Platform, &str) -> bool,
    ) -> Option<bool> {
        let chip = self.send_chips(skip, live, None).into_iter().nth(at)?;
        Some(self.toggle_send(&chip.leg, !chip.on, skip, live))
    }

    /// a click on chip `at`: the line goes to that source alone and every other one goes off. `None` = no such
    /// chip; `Some(false)` = it already was the only one on (nothing moved); `Some(true)` = the send moved to it.
    pub fn only_chip(
        &mut self,
        at: usize,
        skip: &[Platform],
        live: &dyn Fn(Platform, &str) -> bool,
    ) -> Option<bool> {
        let chips = self.send_chips(skip, live, None);
        let chip = chips.get(at)?;
        if chip.on && chips.iter().filter(|c| c.on).count() == 1 {
            return Some(false);
        }
        let legs = self.legs();
        let linked: Vec<&str> = legs.iter().map(|l| l.id.as_str()).collect();
        let next = sendto::Targets::only(&linked, &chip.leg);
        self.send = next;
        Some(true)
    }

    /// what the tab is called on screen: the name without a youtube handle's `@`, or the channel's
    /// own name for a youtube tab that knows it (`owner`). the name itself stays the feed's key
    /// (subscribe, save); the platform is the `·yt` mark beside it, never a prefix.
    pub fn label(&self) -> &str {
        if !self.owner.is_empty() {
            return &self.owner;
        }
        self.name.trim_start_matches('@')
    }

    /// is this a merged (multi-source) tab?
    pub fn merged(&self) -> bool {
        !self.extra.is_empty()
    }

    /// advance heat decay to `now_ms` without adding anything (idle cooling).
    pub fn cool(&mut self, now_ms: u64) {
        if self.last_ms == 0 {
            self.last_ms = now_ms;
            return;
        }
        let dt = now_ms.saturating_sub(self.last_ms) as f64;
        self.heat = heat::decay(self.heat, dt);
        self.last_ms = now_ms;
    }

    /// a later telling of a go-live or switch this tab drew: `platform` takes its mark on the row `row` stands
    /// for, in place (no new row, no unread, no heat). false = the row is not here (it scrolled out, or the tab
    /// opened after it): the line is drawn as a row of its own.
    pub fn join_row(&mut self, row: &str, platform: Platform) -> bool {
        let Some(m) = self
            .messages
            .iter_mut()
            .rev()
            .find(|m| !row.is_empty() && m.extra.row == row)
        else {
            return false;
        };
        if m.platform != platform && !m.extra.also.contains(&platform) {
            m.extra.also.push(platform);
        }
        true
    }

    /// is this the first time this tab sees the platform message `id` of
    /// `channel`? false = it was already drawn: drop the copy. a line with no id
    /// can't be told apart from a repeat, so it always counts as new.
    pub fn first_sight(&mut self, platform: Platform, channel: &str, id: Option<&str>) -> bool {
        match id.filter(|i| !i.is_empty()) {
            Some(id) => self.shown.first(platform, channel, id),
            None => true,
        }
    }

    /// seed scrollback with archived history of `channel`, skipping any message id already drawn (the
    /// live feed may overlap the archive's tail), heat untouched — history is cold by definition.
    /// `msgs` is chronological (oldest first). it goes in at its place by time, whichever leg's
    /// answer lands first; the cap keeps the newest lines.
    pub fn backfill(&mut self, channel: &str, msgs: Vec<Message>) {
        let mut cold = Vec::with_capacity(msgs.len());
        for mut m in msgs {
            if !self.first_sight(m.platform, channel, m.id.as_deref()) {
                continue;
            }
            // history knows its room: a merged tab reads the row against it
            if m.extra.channel.is_empty() {
                m.extra.channel = channel.to_string();
            }
            if let Some(m) = self.meet(m) {
                cold.push(m);
            }
        }
        self.merge_cold(cold);
    }

    /// a replayed line that carries its own time: slotted in by it, cold (no heat, no unread, no ping).
    pub fn place_cold(&mut self, msg: Message) {
        self.merge_cold(vec![msg]);
    }

    /// merge a chronological run of cold lines into the held ones by time (`extra.ts`). a line with no
    /// time keeps its neighbours (it takes the time of the timed line before it); on a tie the cold
    /// line goes first. over the cap the oldest go. stripes alternate again over the result, anchored
    /// on the newest line that was already held (so the live end does not flicker).
    fn merge_cold(&mut self, cold: Vec<Message>) {
        if cold.is_empty() {
            return;
        }
        // history is heard: a name said in it is a person here, so it wears their colour in a later line
        for m in &cold {
            self.names.note(m);
        }
        let marks = self.marks();
        let was = (self.seq, self.messages.len());
        let held: Vec<Message> = self.messages.drain(..).collect();
        let (held_at, cold_at) = (carried(&held), carried(&cold));
        let mut out: Vec<(Message, bool)> = Vec::with_capacity(held.len() + cold.len());
        let (mut h, mut c) = (
            held.into_iter().zip(held_at).peekable(),
            cold.into_iter().zip(cold_at).peekable(),
        );
        loop {
            let take_cold = match (h.peek(), c.peek()) {
                (Some(x), Some(y)) => y.1 <= x.1,
                (None, Some(_)) => true,
                (Some(_), None) => false,
                (None, None) => break,
            };
            if take_cold {
                out.extend(c.next().map(|(m, _)| (m, true)));
            } else {
                out.extend(h.next().map(|(m, _)| (m, false)));
            }
        }
        self.settle(out, was, marks);
    }

    /// the ring becomes `out` (oldest first; the flag = a line that was not held before): over the
    /// cap the oldest go (by the time each line says, not by where it sits), the stripes alternate again over the result anchored on the newest line
    /// that was already held, and the numbering is re-anchored so the oldest held line that is
    /// still here keeps its number — history in front moves nothing, `view` and `read` follow
    /// their lines. `was` = (seq, len) before the held lines were taken out.
    fn settle(
        &mut self,
        mut out: Vec<(Message, bool)>,
        was: (u64, usize),
        marks: [Option<usize>; 2],
    ) {
        trim_oldest(&mut out, self.cap);
        let kept: Vec<usize> = (0..out.len()).filter(|&i| !out[i].1).collect();
        let evicted = was.1 - kept.len();
        let anchor = out
            .iter()
            .rposition(|(_, new)| !new)
            .unwrap_or(out.len() - 1);
        let keep = if out[anchor].1 {
            false
        } else {
            out[anchor].0.extra.stripe
        };
        // the stripes alternate over the lines that are drawn: a hidden line takes no turn (it wears the
        // stripe the next shown line will, as `next_stripe` hands it out)
        let mut last_shown: Option<bool> = None;
        for (m, _) in out.iter_mut() {
            m.extra.stripe = last_shown.is_some_and(|s| !s);
            if !filter::hidden(m) {
                last_shown = Some(m.extra.stripe);
            }
        }
        // anchored on the live end: flip the whole run when the anchor's stripe moved
        if out[anchor].0.extra.stripe != keep {
            for (m, _) in out.iter_mut() {
                m.extra.stripe = !m.extra.stripe;
            }
        }
        self.messages = out.into_iter().map(|(m, _)| m).collect();
        let len = self.messages.len() as u64;
        self.seq = match kept.first() {
            // the oldest survivor: its old number, at its new place
            Some(&j) => (was.0.saturating_sub(was.1 as u64) + evicted as u64) + (len - j as u64),
            // nothing that was held is left: all of it is new
            None => was.0 + len,
        };
        self.carry(marks, |i| i.checked_sub(evicted).map_or(0, |k| kept[k]));
    }

    /// record a message: decay to now, add one increment, snapshot heat onto
    /// the line, then store it (evicting the oldest past the cap). a live line always lands at the
    /// bottom, in arrival order, whatever time its platform says: twitch and kick keep different
    /// clocks and a relay runs late. only history and replays are placed by time (`merge_cold`).
    pub fn record(&mut self, mut msg: Message, now_ms: u64) {
        // a hype train's standing re-words the train's open line where it sits: no new row, no unread, no heat. a
        // train with no open line left (it was never seen, or it aged out of the ring) gets this one as its line
        if msg.extra.train == Some(Train::Standing) {
            let open = self.messages.iter_mut().rev().find(|m| {
                m.platform == msg.platform
                    && m.extra.channel.eq_ignore_ascii_case(&msg.extra.channel)
                    && m.extra.train.is_some()
            });
            if let Some(m) = open {
                if m.extra.train != Some(Train::Ended) {
                    m.text = msg.text;
                    m.note = msg.note;
                    return;
                }
            }
            msg.extra.train = Some(Train::Running);
        }
        self.cool(now_ms);
        self.heat += heat::INCREMENT;
        msg.heat = self.heat;
        // a person the filters hide is not "heard": their name in someone else's line stays text
        if !filter::hidden(&msg) {
            self.names.note(&msg);
        }
        if self.messages.len() == self.cap {
            self.messages.pop_front();
        }
        self.stamp_tail(&mut msg);
        let shown = !filter::hidden(&msg);
        let is_event = msg.note.is_some();
        self.messages.push_back(msg);
        self.seq += 1;
        // a line the filters hide is not news: it is not counted as unread
        if shown {
            self.unread = self.unread.saturating_add(1);
            // chat only: an event row (sub, raid, went live) is not how fast people talk
            if !is_event {
                self.rate.hit(now_ms);
            }
        }
    }
}

/// over `cap` the oldest lines go, by the time each says (a line with none takes its neighbour's, as
/// [`carried`] reads it), and on a tie the one that sits earlier. a ring in time order is the common
/// case and loses its front; one that is not (a replay that landed in arrival order) still loses its
/// oldest lines, never whichever platform happened to sit at the front.
fn trim_oldest(out: &mut Vec<(Message, bool)>, cap: usize) {
    let excess = out.len().saturating_sub(cap);
    if excess == 0 {
        return;
    }
    let at = carried(out.iter().map(|(m, _)| m));
    if at.is_sorted() {
        out.drain(..excess);
        return;
    }
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|&i| (at[i], i));
    let mut gone = vec![false; out.len()];
    for &i in &order[..excess] {
        gone[i] = true;
    }
    let mut i = 0;
    out.retain(|_| {
        i += 1;
        !gone[i - 1]
    });
}

/// each line's time for ordering: its own, or the nearest timed line before it (0 before any).
fn carried<'a>(msgs: impl IntoIterator<Item = &'a Message>) -> Vec<u64> {
    let mut last = 0;
    msgs.into_iter()
        .map(|m| {
            // ms when the platform said when (copies of one send land within a second), else seconds
            if m.extra.said_ms > 0 {
                last = m.extra.said_ms;
            } else if m.extra.ts > 0 {
                last = m.extra.ts * 1000;
            }
            last
        })
        .collect()
}

#[cfg(test)]
mod channel_tests {
    use super::*;

    fn crowd() -> Channel {
        let mut c = Channel::new("x_7", Platform::Twitch, 8);
        c.extra = vec![
            (Platform::Kick, "x_7".into()),
            (Platform::Twitch, "poke".into()),
        ];
        c
    }

    #[test]
    fn a_platform_with_two_channels_numbers_them_and_a_lone_one_wears_none() {
        let c = crowd();
        assert_eq!(c.leg_no(Platform::Twitch, "x_7"), Some(1));
        assert_eq!(c.leg_no(Platform::Twitch, "POKE"), Some(2));
        assert_eq!(
            c.leg_no(Platform::Twitch, ""),
            Some(1),
            "no room = the first"
        );
        assert_eq!(c.leg_no(Platform::Twitch, "nope"), None);
        assert_eq!(c.leg_no(Platform::Kick, "x_7"), None, "one kick channel");
        assert_eq!(c.leg_tag(Platform::Twitch, "poke"), "T2");
        assert_eq!(c.leg_tag(Platform::Kick, "x_7"), "K");
        assert_eq!(c.leg_name(Platform::Twitch, "poke"), "twitch2");
        assert_eq!(c.leg_name(Platform::Kick, "x_7"), "kick");
    }

    #[test]
    fn a_tab_takes_a_channel_only_while_it_has_room() {
        let mut c = crowd();
        assert!(c.room_for(Platform::Twitch));
        c.extra.extend([
            (Platform::Youtube, "@a".into()),
            (Platform::Youtube, "@b".into()),
        ]);
        assert!(!c.room_for(Platform::Youtube), "two youtube already");
        assert!(c.room_for(Platform::Kick));
        c.extra.push((Platform::Kick, "yy".into()));
        assert_eq!(c.subs().count(), 6);
        assert!(!c.room_for(Platform::Twitch), "six is a full tab");
    }

    #[test]
    fn a_channel_leaves_a_tab_by_place_and_the_next_one_leads_when_the_first_goes() {
        let mut c = crowd();
        assert_eq!(c.remove_source(2), Some((Platform::Twitch, "poke".into())));
        assert_eq!(c.remove_source(5), None, "no such place");
        assert_eq!(c.remove_source(0), Some((Platform::Twitch, "x_7".into())));
        assert_eq!((c.platform, c.name.as_str()), (Platform::Kick, "x_7"));
        assert_eq!(c.remove_source(0), None, "the last one stays");
        c.extra.push((Platform::Twitch, "a".into()));
        c.rename_source(1, "b");
        c.rename_source(0, "k");
        assert_eq!(c.source(0), Some((Platform::Kick, "k".into())));
        assert_eq!(c.source(1), Some((Platform::Twitch, "b".into())));
        assert_eq!(c.source(2), None);
    }

    #[test]
    fn unread_goes_none_chat_ping_and_clears_when_seen() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        assert_eq!(c.unread(), Unread::None);
        c.record(msg("a", "hi"), 1);
        assert_eq!(c.unread(), Unread::Chat);
        c.flag_event();
        assert_eq!(c.unread(), Unread::Event);
        c.record(msg("a", "again"), 1);
        assert_eq!(
            c.unread(),
            Unread::Event,
            "chat does not downgrade an event"
        );
        c.ping();
        assert_eq!(c.unread(), Unread::Ping);
        c.record(msg("b", "yo"), 2);
        assert_eq!(
            c.unread(),
            Unread::Ping,
            "a later plain line does not downgrade a ping"
        );
        c.mark_seen();
        assert_eq!(c.unread(), Unread::None);
    }

    fn stripes(c: &Channel) -> Vec<bool> {
        c.messages.iter().map(|m| m.extra.stripe).collect()
    }

    #[test]
    fn stripes_alternate_and_survive_eviction_and_history() {
        let mut c = Channel::new("x", Platform::Twitch, 4);
        for i in 0..6 {
            c.record(msg("a", &i.to_string()), i);
        }
        // the ring dropped two lines; the ones left keep the stripes they had
        assert_eq!(stripes(&c), [false, true, false, true]);
        let was: Vec<_> = c
            .messages
            .iter()
            .map(|m| (m.text.clone(), m.extra.stripe))
            .collect();
        c.record(msg("a", "6"), 6);
        assert_eq!(c.messages[0].text, "3");
        assert_eq!(c.messages[0].extra.stripe, was[1].1, "no line flipped");
        assert_eq!(*stripes(&c).last().unwrap(), !was[3].1);
        // history lands before the oldest and keeps alternating
        let mut c = Channel::new("x", Platform::Twitch, 8);
        c.record(msg("a", "live"), 0);
        c.backfill("x", vec![msg("h", "h1"), msg("h", "h2")]);
        assert_eq!(stripes(&c), [false, true, false]);
        c.system(msg("a", "sys"));
        assert_eq!(stripes(&c), [false, true, false, true]);
    }

    #[test]
    fn a_dismissed_pin_stays_hidden_until_a_new_one_lands() {
        let pin = |id: &str| Pin {
            id: id.into(),
            user: "u".into(),
            text: "t".into(),
        };
        let mut c = Channel::new("x", Platform::Twitch, 8);
        assert!(!c.dismiss_pin(), "nothing to dismiss");
        c.set_pin(Some(pin("a")));
        assert_eq!(c.visible_pin().map(|p| p.id.as_str()), Some("a"));
        assert!(c.dismiss_pin());
        assert!(c.visible_pin().is_none());
        c.set_pin(Some(pin("a")));
        assert!(c.visible_pin().is_none(), "same pin re-sent stays hidden");
        c.set_pin(Some(pin("b")));
        assert!(c.visible_pin().is_some());
        c.set_pin(None);
        assert!(c.visible_pin().is_none());
    }

    fn gone_after(c: &Channel) -> Vec<Option<String>> {
        c.messages.iter().map(|m| m.gone.clone()).collect()
    }

    fn del(target: proto::Target, label: &str) -> proto::Delete {
        proto::Delete {
            platform: Platform::Twitch,
            channel: "x".into(),
            target,
            label: label.into(),
            secs: None,
            at: 0,
            by: String::new(),
        }
    }

    #[test]
    fn delete_by_id_marks_only_that_line() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        for (i, t) in ["a", "b", "c"].iter().enumerate() {
            let mut m = msg("u", t);
            m.id = Some(format!("id{i}"));
            c.record(m, 1);
        }
        assert_eq!(
            c.apply(&del(proto::Target::Msg("id1".into()), "deleted")),
            1
        );
        assert_eq!(gone_after(&c), vec![None, Some("deleted".into()), None]);
        assert_eq!(
            c.apply(&del(proto::Target::Msg("id1".into()), "deleted")),
            0,
            "already marked"
        );
    }

    #[test]
    fn an_unban_takes_the_strike_off_a_ban_but_not_a_delete_or_a_clear() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        for (i, t) in ["a", "b", "c", "d"].iter().enumerate() {
            let mut m = msg(if i == 3 { "other" } else { "Troll" }, t);
            m.id = Some(format!("id{i}"));
            c.record(m, 1);
        }
        c.apply(&del(proto::Target::Msg("id1".into()), "deleted"));
        c.apply(&del(proto::Target::User("troll".into()), "banned"));
        c.apply(&del(proto::Target::All, "cleared"));
        assert_eq!(
            gone_after(&c),
            vec![
                Some("banned".into()),
                Some("deleted".into()),
                Some("banned".into()),
                Some("cleared".into())
            ]
        );
        // a ban earlier than the clear: the first line was banned, the last was cleared
        let mut c = Channel::new("x", Platform::Twitch, 8);
        for (i, t) in ["a", "b", "c"].iter().enumerate() {
            let mut m = msg("Troll", t);
            m.id = Some(format!("id{i}"));
            c.record(m, 1);
        }
        c.apply(&del(proto::Target::Msg("id1".into()), "deleted"));
        c.apply(&del(proto::Target::User("troll".into()), "timed out 10m"));
        assert_eq!(
            c.apply(&del(proto::Target::Unban("TROLL".into()), "unbanned")),
            2
        );
        assert_eq!(gone_after(&c), vec![None, Some("deleted".into()), None]);
        assert_eq!(
            c.apply(&del(proto::Target::Unban("troll".into()), "unbanned")),
            0,
            "nothing left to lift"
        );
    }

    #[test]
    fn timeout_marks_all_of_a_users_chat_lines_not_events() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        c.record(msg("Troll", "a"), 1);
        c.record(msg("other", "b"), 1);
        let mut ev = msg("troll", "");
        ev.note = Some(Note {
            kind: NoteKind::Sub,
            what: "subbed".into(),
        });
        c.record(ev, 1);
        c.record(msg("TROLL", "c"), 1);
        assert_eq!(
            c.apply(&del(proto::Target::User("troll".into()), "timed out 10m")),
            2
        );
        let g = gone_after(&c);
        assert_eq!(g[0].as_deref(), Some("timed out 10m"));
        assert_eq!(g[1], None);
        assert_eq!(g[2], None, "events stay");
        assert_eq!(g[3].as_deref(), Some("timed out 10m"));
    }

    #[test]
    fn clear_marks_everything_on_that_platform_only() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        c.record(msg("a", "1"), 1);
        let mut k = msg("b", "2");
        k.platform = Platform::Kick;
        c.record(k, 1);
        c.apply(&del(proto::Target::All, "cleared"));
        let g = gone_after(&c);
        assert_eq!(g[0].as_deref(), Some("cleared"));
        assert_eq!(g[1], None);
    }

    #[test]
    fn seq_counts_appends_through_eviction() {
        let mut c = Channel::new("x", Platform::Twitch, 2);
        for i in 0..5 {
            c.record(msg("u", &i.to_string()), 1);
        }
        assert_eq!(
            (c.seq - scroll::ORIGIN, c.messages.len()),
            (5, 2),
            "five lines appended"
        );
    }

    fn texts(c: &Channel) -> Vec<&str> {
        c.messages.iter().map(|m| m.text.as_str()).collect()
    }

    /// the line a parked view / read mark is on.
    fn at(c: &Channel, abs: Option<u64>) -> &str {
        let i = scroll::index_of(c.seq, c.messages.len(), abs.unwrap()).unwrap();
        &c.messages[i].text
    }

    fn at_ts(text: &str, ts: u64) -> Message {
        let mut m = msg("u", text);
        m.extra.ts = ts;
        m
    }

    #[test]
    fn over_the_cap_the_oldest_by_time_go_even_when_they_sit_behind_newer_lines() {
        // a replay that landed in arrival order sits behind the live line it is older than
        let mut c = Channel::new("x", Platform::Twitch, 4);
        for (t, text) in [(50, "live"), (5, "y5"), (6, "y6")] {
            c.record(at_ts(text, t), 1);
        }
        c.merge_cold(vec![at_ts("c", 20), at_ts("d", 30)]);
        assert_eq!(texts(&c), ["c", "d", "live", "y6"]);
    }

    #[test]
    fn history_in_front_of_the_first_line_moves_no_number() {
        // 1 live line, 5 of history behind it: the cursor on history line 3 survives 10 more
        let mut c = Channel::new("x", Platform::Twitch, 100);
        c.record(at_ts("live", 100), 1);
        let hist: Vec<Message> = (0..5).map(|i| at_ts(&format!("h{i}"), 10 + i)).collect();
        c.merge_cold(hist);
        assert_eq!(texts(&c), ["h0", "h1", "h2", "h3", "h4", "live"]);
        let cursor = scroll::abs_of(c.seq, c.messages.len(), 3);
        for i in 0..10 {
            c.record(at_ts(&format!("n{i}"), 200 + i), 1);
        }
        let i = scroll::index_of(c.seq, c.messages.len(), cursor).unwrap();
        assert_eq!(c.messages[i].text, "h3");
        // the newest line is the newest line: no snapping to the oldest
        let last = scroll::abs_of(c.seq, c.messages.len(), c.messages.len() - 1);
        assert_eq!(scroll::index_of(c.seq, c.messages.len(), last), Some(15));
        assert_eq!(c.messages[15].text, "n9");
    }

    #[test]
    fn history_landing_later_keeps_view_and_read_on_their_lines() {
        let mut c = Channel::new("x", Platform::Twitch, 100);
        for i in 0..6 {
            c.record(at_ts(&format!("l{i}"), 100 + i), 1);
        }
        c.view = Some(scroll::abs_of(c.seq, c.messages.len(), 2));
        c.read = Some(scroll::abs_of(c.seq, c.messages.len(), 4));
        c.merge_cold((0..4).map(|i| at_ts(&format!("h{i}"), 10 + i)).collect());
        assert_eq!((at(&c, c.view), at(&c, c.read)), ("l2", "l4"));
        // a replay slotted in among the held lines moves the marks with their lines too
        c.place_cold(at_ts("mid", 102));
        assert_eq!((at(&c, c.view), at(&c, c.read)), ("l2", "l4"));
        assert!(c.insert_by_ts(at_ts("ev", 103)));
        assert_eq!((at(&c, c.view), at(&c, c.read)), ("l2", "l4"));
    }

    #[test]
    fn history_over_the_cap_keeps_the_newest_and_the_marks() {
        let mut c = Channel::new("x", Platform::Twitch, 6);
        for i in 0..4 {
            c.record(at_ts(&format!("l{i}"), 100 + i), 1);
        }
        c.read = Some(scroll::abs_of(c.seq, c.messages.len(), 3));
        c.merge_cold((0..5).map(|i| at_ts(&format!("h{i}"), 10 + i)).collect());
        assert_eq!(texts(&c), ["h3", "h4", "l0", "l1", "l2", "l3"]);
        assert_eq!(at(&c, c.read), "l3");
        // a full ring evicting for a late line: the mark follows its line
        assert!(c.insert_by_ts(at_ts("late", 102)));
        assert_eq!(at(&c, c.read), "l3");
    }

    #[test]
    fn a_rejudge_leaves_a_parked_view_on_its_line() {
        let mut c = Channel::new("x", Platform::Twitch, 20);
        for i in 0..10 {
            c.record(msg("u", &format!("l{i}")), 1);
        }
        c.view = Some(scroll::abs_of(c.seq, c.messages.len(), 4));
        c.read = Some(scroll::abs_of(c.seq, c.messages.len(), 6));
        let seq = c.seq;
        let (people, rules) = (people::People::default(), rules::Rules::default());
        let ctx = filter::Ctx {
            me: &[],
            people: &people,
            rules: &rules,
            now: 0,
        };
        for _ in 0..3 {
            filter::Filters::default().rejudge(&mut c, &ctx);
        }
        assert_eq!(c.seq, seq, "a re-judge is not a line");
        assert_eq!((at(&c, c.view), at(&c, c.read)), ("l4", "l6"));
    }

    #[test]
    fn taking_a_line_out_keeps_the_older_numbers_and_carries_the_later_marks() {
        let mut c = Channel::new("x", Platform::Twitch, 20);
        for i in 0..8 {
            c.record(msg("u", &format!("l{i}")), 1);
        }
        let old = scroll::abs_of(c.seq, c.messages.len(), 1);
        c.view = Some(scroll::abs_of(c.seq, c.messages.len(), 5));
        let gone = c.remove_line(6).unwrap();
        assert_eq!(gone.text, "l6");
        assert_eq!(c.messages.len(), 7);
        let i = scroll::index_of(c.seq, c.messages.len(), old).unwrap();
        assert_eq!(c.messages[i].text, "l1", "an older cursor stays put");
        assert_eq!(at(&c, c.view), "l5");
        // a mark on a line after the one taken moves with it
        c.read = Some(scroll::abs_of(c.seq, c.messages.len(), 6));
        c.remove_line(2);
        assert_eq!(at(&c, c.read), "l7");
        assert_eq!(c.remove_line(99).map(|_| ()), None);
    }

    #[test]
    fn prepend_puts_history_in_front_and_moves_nothing() {
        let mut c = Channel::new("x", Platform::Twitch, 20);
        for i in 0..4 {
            c.system(msg("u", &format!("l{i}")));
        }
        let cursor = scroll::abs_of(c.seq, c.messages.len(), 2);
        c.prepend(vec![msg("u", "h0"), msg("u", "h1")]);
        assert_eq!(texts(&c), ["h0", "h1", "l0", "l1", "l2", "l3"]);
        let i = scroll::index_of(c.seq, c.messages.len(), cursor).unwrap();
        assert_eq!(c.messages[i].text, "l2");
        assert_eq!(c.unread_count(), 0, "history is not news");
        // stripes still alternate down the whole tab
        let s: Vec<bool> = c.messages.iter().map(|m| m.extra.stripe).collect();
        assert!(s.windows(2).all(|w| w[0] != w[1]), "{s:?}");
    }

    #[test]
    fn a_cap_of_nothing_still_holds_one_line() {
        let mut c = Channel::new("x", Platform::Twitch, 0);
        for i in 0..5 {
            c.record(msg("u", &i.to_string()), 1);
        }
        assert_eq!(texts(&c), ["4"]);
        c.place_cold(at_ts("old", 5));
        assert_eq!(c.messages.len(), 1);
    }

    #[test]
    fn a_ban_in_one_room_leaves_the_other_rooms_lines_alone() {
        let mut c = Channel::new("a", Platform::Twitch, 20);
        c.extra.push((Platform::Twitch, "b".into()));
        let said = |user: &str, room: &str, text: &str| {
            let mut m = msg(user, text);
            m.extra.channel = room.into();
            m
        };
        c.record(said("troll", "a", "in a"), 1);
        c.record(said("troll", "b", "in b"), 1);
        c.record(said("fan", "b", "also b"), 1);
        let mut d = del(proto::Target::User("troll".into()), "timed out 10m");
        d.channel = "A".into();
        assert_eq!(c.apply(&d), 1);
        assert_eq!(
            gone_after(&c),
            [Some("timed out 10m".to_string()), None, None]
        );
        // a clear in a leaves b's lines
        let mut all = del(proto::Target::All, "cleared");
        all.channel = "a".into();
        let mut c2 = c.clone();
        for m in c2.messages.iter_mut() {
            m.gone = None;
        }
        assert_eq!(c2.apply(&all), 1, "only room a's line");
        // a delete that names no room (youtube) reaches every room
        all.channel.clear();
        assert_eq!(c2.apply(&all), 2);
    }

    #[test]
    fn backfilled_history_knows_its_room() {
        let mut c = Channel::new("x", Platform::Twitch, 10);
        c.backfill("room_a", vec![msg("a", "old")]);
        assert_eq!(c.messages[0].extra.channel, "room_a");
    }

    #[test]
    fn clear_local_empties_the_tab_and_a_replay_does_not_refill_it() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        assert!(!c.clear_local(), "nothing to clear");
        let mut m = msg("a", "hi");
        m.id = Some("1".into());
        assert!(c.first_sight(Platform::Twitch, "x", Some("1")));
        c.record(m, 1);
        c.view = Some(c.seq);
        assert!(c.clear_local());
        assert!(c.messages.is_empty() && c.view.is_none());
        assert_eq!(c.unread(), Unread::None);
        assert!(
            !c.first_sight(Platform::Twitch, "x", Some("1")),
            "a replay is still a replay"
        );
        c.record(msg("b", "after"), 2);
        assert_eq!(c.messages.len(), 1, "new lines land as ever");
    }

    #[test]
    fn backfill_is_not_unread() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        c.backfill("x", vec![msg("a", "old")]);
        assert_eq!(c.unread(), Unread::None);
    }

    #[test]
    fn only_arriving_chat_feeds_the_rate_not_events_system_rows_or_history() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        c.record(msg("a", "hi"), 5_000);
        c.record(msg("b", "yo"), 5_100);
        let mut ev = msg("", "someone subbed");
        ev.note = Some(Note {
            kind: NoteKind::Sub,
            what: String::new(),
        });
        c.record(ev, 5_200);
        c.system(msg("", "not chat"));
        c.backfill("x", vec![msg("old", "older")]);
        c.deliver_own(msg("me", "mine"));
        assert_eq!(c.rate.per_minute(6_000), 2);
        assert_eq!(c.rate.per_minute(64_999), 2, "still inside the minute");
        assert_eq!(c.rate.per_minute(65_000), 0, "a minute on it has gone");
    }

    #[test]
    fn a_merged_tab_counts_every_leg() {
        let mut c = crowd();
        c.record(msg("a", "from twitch"), 5_000);
        let mut k = msg("b", "from kick");
        k.platform = Platform::Kick;
        c.record(k, 5_000);
        assert_eq!(c.rate.per_minute(5_000), 2);
    }

    fn msg(user: &str, text: &str) -> Message {
        Message {
            platform: Platform::Twitch,
            user: user.into(),
            text: text.into(),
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
            uid: None,
        }
    }

    #[test]
    fn insert_by_ts_lands_in_time_order_without_heat_or_unread() {
        let at = |t: u64, text: &str| {
            let mut m = msg("u", text);
            m.extra.ts = t;
            m
        };
        let mut ch = Channel::new("c", Platform::Twitch, 3);
        ch.system(at(10, "a"));
        ch.system(at(30, "c"));
        assert!(ch.insert_by_ts(at(20, "b")));
        let texts = |ch: &Channel| {
            ch.messages
                .iter()
                .map(|m| m.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&ch), ["a", "b", "c"]);
        assert_eq!((ch.heat, ch.unread()), (0.0, Unread::None));
        // full ring: older than everything is dropped, anything else evicts the oldest
        assert!(!ch.insert_by_ts(at(5, "old")));
        assert!(ch.insert_by_ts(at(25, "mid")));
        assert_eq!(texts(&ch), ["b", "mid", "c"]);
        assert!(ch.insert_by_ts(at(40, "new")));
        assert_eq!(texts(&ch), ["mid", "c", "new"]);
    }

    fn timed(id: &str, ts: u64) -> Message {
        Message {
            id: Some(id.into()),
            extra: Extra {
                ts,
                ..Default::default()
            },
            ..msg("u", id)
        }
    }

    fn ids(c: &Channel) -> Vec<String> {
        c.messages
            .iter()
            .map(|m| m.id.clone().unwrap_or_default())
            .collect()
    }

    #[test]
    fn two_legs_histories_end_in_time_order_whichever_answers_first() {
        // kick's newest is old, twitch's is newer
        let kick = || vec![timed("k1", 10), timed("k2", 20)];
        let tw = || vec![timed("t1", 15), timed("t2", 30)];
        let mut a = Channel::new("c", Platform::Twitch, 20);
        a.backfill("kick", kick());
        a.backfill("tw", tw());
        let mut b = Channel::new("c", Platform::Twitch, 20);
        b.backfill("tw", tw());
        b.backfill("kick", kick());
        assert_eq!(ids(&a), ["k1", "t1", "k2", "t2"]);
        assert_eq!(ids(&a), ids(&b));
        assert_eq!((a.heat, a.unread()), (0.0, Unread::None));
    }

    #[test]
    fn a_live_line_said_earlier_than_the_tail_still_lands_at_the_bottom() {
        // a merged twitch + kick tab: the kick relay runs behind twitch, so its line carries an older
        // platform time than the twitch lines already drawn. it arrived last, so it is last
        let said = |id: &str, platform: Platform, ms: u64| {
            let mut m = timed(id, ms / 1000);
            m.platform = platform;
            m.extra.said_ms = ms;
            m
        };
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.record(said("t1", Platform::Twitch, 10_000), 1);
        c.record(said("t2", Platform::Twitch, 11_000), 1);
        c.record(said("t3", Platform::Twitch, 12_000), 1);
        c.record(said("k1", Platform::Kick, 10_500), 1);
        c.record(said("k2", Platform::Kick, 9_000), 1);
        assert_eq!(ids(&c), ["t1", "t2", "t3", "k1", "k2"]);
        let s = stripes(&c);
        assert!(s.windows(2).all(|w| w[0] != w[1]), "{s:?}");
    }

    #[test]
    fn a_replayed_backlog_older_than_the_tail_lands_above_it() {
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.record(timed("live", 100), 1);
        c.place_cold(timed("old", 50));
        c.place_cold(timed("newer", 120));
        assert_eq!(ids(&c), ["old", "live", "newer"]);
        assert_eq!(c.unread_count(), 1, "only the live line counted");
    }

    #[test]
    fn history_and_replay_dedupe_against_each_other() {
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.backfill("c", vec![timed("a", 10), timed("b", 20)]);
        c.backfill("c", vec![timed("b", 20), timed("c", 30)]);
        assert_eq!(ids(&c), ["a", "b", "c"]);
    }

    #[test]
    fn over_the_cap_the_newest_lines_stay_whatever_the_order() {
        let mut c = Channel::new("c", Platform::Twitch, 3);
        c.backfill("c", vec![timed("a", 10), timed("b", 40)]);
        c.backfill("c", vec![timed("z", 5), timed("x", 20), timed("y", 30)]);
        assert_eq!(ids(&c), ["x", "y", "b"]);
    }

    #[test]
    fn stripes_alternate_after_a_merge_and_the_live_end_keeps_its_own() {
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.record(timed("live1", 100), 1);
        c.record(timed("live2", 101), 1);
        let tail = c.messages.back().unwrap().extra.stripe;
        c.backfill("c", vec![timed("a", 10), timed("b", 20), timed("c", 30)]);
        c.backfill("c", vec![timed("d", 15), timed("e", 25)]);
        let s = stripes(&c);
        assert!(s.windows(2).all(|w| w[0] != w[1]), "{s:?}");
        assert_eq!(*s.last().unwrap(), tail);
    }

    #[test]
    fn a_hidden_line_takes_no_stripe_turn_inside_a_cold_merge_either() {
        let hidden = |id: &str, ts: u64| {
            let mut m = timed(id, ts);
            m.extra.look = filter::HIDDEN;
            m
        };
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.record(timed("live1", 100), 1);
        c.record(timed("live2", 101), 1);
        let tail = c.messages.back().unwrap().extra.stripe;
        c.backfill(
            "c",
            vec![
                timed("a", 10),
                hidden("h1", 15),
                timed("b", 20),
                hidden("h2", 25),
                timed("d", 30),
            ],
        );
        let shown: Vec<bool> = c
            .messages
            .iter()
            .filter(|m| !filter::hidden(m))
            .map(|m| m.extra.stripe)
            .collect();
        assert!(shown.windows(2).all(|w| w[0] != w[1]), "{shown:?}");
        assert_eq!(
            *shown.last().unwrap(),
            tail,
            "the live end keeps its stripe"
        );
        // and the next live line carries on from the last shown one
        assert_eq!(c.next_stripe(), !tail);
    }

    #[test]
    fn a_timed_insert_stripes_over_the_shown_lines_too() {
        let hidden = |id: &str, ts: u64| {
            let mut m = timed(id, ts);
            m.extra.look = filter::HIDDEN;
            m
        };
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.record(timed("a", 10), 1);
        c.record(hidden("h", 20), 1);
        c.record(timed("z", 100), 1);
        let a = c.messages[0].extra.stripe;
        // lands after the hidden line: the other stripe from `a`, the last shown line before it
        assert!(c.insert_by_ts(timed("m", 30)));
        let m = c.messages.iter().find(|m| m.text == "m").unwrap();
        assert_eq!(m.extra.stripe, !a, "the hidden line took no turn");
        // and in a full ring the same rule holds
        let mut f = Channel::new("f", Platform::Twitch, 3);
        f.record(timed("a", 10), 1);
        f.record(hidden("h", 20), 1);
        f.record(timed("z", 100), 1);
        assert!(f.insert_by_ts(timed("m", 30)));
        let m = f.messages.iter().find(|m| m.text == "m").unwrap();
        let prior = f
            .messages
            .iter()
            .take_while(|x| x.text != "m")
            .filter(|x| !filter::hidden(x))
            .last();
        assert_eq!(m.extra.stripe, prior.is_some_and(|p| !p.extra.stripe));
    }

    #[test]
    fn a_line_with_no_time_keeps_its_neighbours() {
        let mut c = Channel::new("c", Platform::Twitch, 20);
        c.backfill("c", vec![timed("a", 10), timed("u", 0), timed("b", 30)]);
        c.backfill("c", vec![timed("m", 20)]);
        assert_eq!(ids(&c), ["a", "u", "m", "b"]);
    }

    fn with_id(user: &str, text: &str, id: &str) -> Message {
        Message {
            id: Some(id.into()),
            ..msg(user, text)
        }
    }

    /// what the feed does with a line: drop a seen id, else record it.
    fn live(ch: &mut Channel, m: Message) -> bool {
        let fresh = ch.first_sight(m.platform, "c", m.id.as_deref());
        if fresh {
            ch.record(m, 1);
        }
        fresh
    }

    #[test]
    fn backfill_prepends_in_order_and_dedupes_against_live_by_id() {
        let mut ch = Channel::new("c", Platform::Twitch, 10);
        assert!(live(&mut ch, with_id("live", "already here", "L")));
        ch.backfill(
            "c",
            vec![
                with_id("a", "one", "1"),
                with_id("live", "already here", "L"), // overlap with the live tail
                with_id("b", "two", "2"),
            ],
        );
        let got: Vec<&str> = ch.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(got, vec!["one", "two", "already here"]);
    }

    #[test]
    fn a_chatter_seen_only_in_loaded_history_is_heard() {
        // a tab opened after the line was said gets it as history: the name typed in a later line still wears
        // their colour (the desktop app learns a name from history too)
        let mut ch = Channel::new("c", Platform::Twitch, 10);
        ch.backfill("c", vec![with_id("ennortix", "a foe doxxing you?", "H1")]);
        assert!(ch.names.find(Platform::Twitch, "ennortix", false).is_some());
        // and the same for a replayed line that carries its own time
        let mut ch = Channel::new("c", Platform::Twitch, 10);
        ch.place_cold(with_id("ennortix", "sus", "H2"));
        assert!(ch.names.find(Platform::Twitch, "ennortix", false).is_some());
    }

    #[test]
    fn backfill_never_dedupes_by_text() {
        // the same words from the same person, twice, are two lines; only an id
        // says "that is the one already drawn". rows with no id are never dropped.
        let mut ch = Channel::new("c", Platform::Twitch, 10);
        assert!(live(&mut ch, with_id("amy", "LUL", "L1")));
        ch.backfill(
            "c",
            vec![
                with_id("amy", "LUL", "H1"),
                with_id("amy", "LUL", "H2"),
                msg("amy", "LUL"),
                msg("amy", "LUL"),
            ],
        );
        assert_eq!(ch.messages.len(), 5);
    }

    #[test]
    fn history_is_remembered_so_the_live_copy_is_dropped() {
        let mut ch = Channel::new("c", Platform::Twitch, 10);
        ch.backfill("c", vec![with_id("a", "one", "1")]);
        assert!(
            !live(&mut ch, with_id("a", "one", "1")),
            "history, then live"
        );
        assert_eq!(ch.messages.len(), 1);
    }

    #[test]
    fn first_sight_is_once_per_platform_channel_and_id() {
        let mut c = Channel::new("x", Platform::Twitch, 8);
        assert!(c.first_sight(Platform::Twitch, "x", Some("a")));
        assert!(!c.first_sight(Platform::Twitch, "x", Some("a")), "a replay");
        assert!(
            !c.first_sight(Platform::Twitch, "X", Some("a")),
            "case is not a channel"
        );
        assert!(
            c.first_sight(Platform::Twitch, "y", Some("a")),
            "shared chat: another channel's copy"
        );
        assert!(
            c.first_sight(Platform::Kick, "x", Some("a")),
            "another platform"
        );
        assert!(c.first_sight(Platform::Twitch, "x", Some("b")));
        // no id (or an empty one) can't be told from a repeat: always new
        assert!(c.first_sight(Platform::Twitch, "x", None));
        assert!(c.first_sight(Platform::Twitch, "x", None));
        assert!(c.first_sight(Platform::Twitch, "x", Some("")));
        assert!(c.first_sight(Platform::Twitch, "x", Some("")));
    }

    #[test]
    fn the_id_memory_outlives_the_ring_and_forgets_oldest_first() {
        // a 2-line ring remembers 8 ids: a replay of a line that already scrolled
        // out of the ring is still a repeat, and the memory itself stays bounded
        let mut ch = Channel::new("c", Platform::Twitch, 2);
        for i in 0..20 {
            assert!(live(&mut ch, with_id("u", "x", &i.to_string())));
        }
        assert_eq!(ch.messages.len(), 2);
        assert!(!live(&mut ch, with_id("u", "x", "19")), "in the ring");
        assert!(
            !live(&mut ch, with_id("u", "x", "14")),
            "out of the ring, still remembered"
        );
        assert!(
            live(&mut ch, with_id("u", "x", "0")),
            "forgotten: the memory is bounded"
        );
        assert!(ch.shown.ids.len() <= 8 && ch.shown.order.len() <= 8);
    }

    #[test]
    fn backfill_respects_the_cap_keeping_the_newest_history() {
        let mut ch = Channel::new("c", Platform::Twitch, 3);
        ch.record(msg("live", "now"), 1);
        ch.backfill("c", (0..5).map(|i| msg("u", &format!("h{i}"))).collect());
        assert_eq!(ch.messages.len(), 3);
        let got: Vec<&str> = ch.messages.iter().map(|m| m.text.as_str()).collect();
        // newest history survives, oldest is dropped
        assert_eq!(got, vec!["h3", "h4", "now"]);
    }

    #[test]
    fn merged_tab_matches_every_sub_case_insensitively() {
        let mut ch = Channel::new("x_7", Platform::Twitch, 10);
        ch.extra = vec![
            (Platform::Kick, "x_7".into()),
            (Platform::Youtube, "Vid_123".into()),
        ];
        assert!(ch.merged());
        assert!(ch.matches(Platform::Twitch, "X_7"));
        assert!(ch.matches(Platform::Kick, "x_7"));
        assert!(ch.matches(Platform::Youtube, "vid_123"));
        assert!(!ch.matches(Platform::Kick, "other"));
        assert_eq!(ch.subs().count(), 3);
        assert!(!Channel::new("x_7", Platform::Twitch, 10).merged());
    }

    #[test]
    fn backfill_leaves_heat_alone() {
        let mut ch = Channel::new("c", Platform::Kick, 10);
        ch.backfill("c", vec![msg("a", "x")]);
        assert_eq!(ch.heat, 0.0);
        assert_eq!(ch.messages[0].heat, 0.0);
    }

    #[test]
    fn special_tabs_join_nothing_and_match_nothing() {
        let mut c = Channel::special(TabKind::Mentions, 10);
        assert_eq!(c.kind, TabKind::Mentions);
        assert_eq!(c.subs().count(), 0);
        assert!(!c.matches(Platform::Twitch, "mentions")); // not even its own name
        let mut m = msg("bob", "hey");
        m.heat = 42.0;
        c.deliver(m);
        assert_eq!(c.messages[0].heat, 42.0, "row keeps its own heat");
        assert_eq!(c.heat, 0.0);
        assert_eq!(c.unread(), Unread::Chat);
        c.ping();
        assert_eq!(c.unread(), Unread::Ping);
    }

    #[test]
    fn tab_kinds_parse_and_pin_in_order() {
        assert_eq!(TabKind::parse("Feed"), Some(TabKind::Feed));
        assert_eq!(TabKind::parse("x_7"), None);
        assert_eq!(TabKind::parse("channel"), None);
        // the desktop app's order: feed, whispers, mentions
        assert!(TabKind::Feed < TabKind::Whispers && TabKind::Whispers < TabKind::Mentions);
        assert!(TabKind::Mentions < TabKind::ModLog);
        assert_eq!(TabKind::parse("ModLog"), Some(TabKind::ModLog));
        assert!(!TabKind::Channel.is_special());
    }
}
