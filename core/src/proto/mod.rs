//! HeatSync `/ws` relay protocol — parse inbound frames, build outbound ones.
//! anon read is allowed, so no auth is required to consume chat. content and
//! usernames are sanitized HERE, at the trust boundary, before anything else
//! touches them (terminal-injection defense).

pub mod eventsub;
mod line;
mod moderation;
mod notes;
mod out;
mod picks;
mod social;
mod stream;
mod tabs;
#[cfg(test)]
mod tests;
mod youtube;

use crate::emote::Emote;
use crate::i18n::tr;
use crate::{sanitize, Badge, Extra, Note, Pin, Platform, TabKind, Tag};
pub use line::{archive_refs, badges_from, hex_color, ticket_refs};
use line::{color_str, line_from, paint_id};
pub(crate) use line::{field, fmt_secs, platform_or_twitch, str_or_num};
use moderation::{
    clearchat_event, clearmsg_event, is_irc, kick_moderation_event, mod_by, youtube_delete_event,
};
pub use moderation::{stale_removal, STALE_SECS};
pub(crate) use notes::note_line;
use notes::{
    feed_edit, feed_updated, kick_kicks_line, kick_notices, kick_sub_line, notice_line,
    usernotice_line,
};
pub use out::{
    ack_channels, authenticate, feed_join, feed_leave, heartbeat, join, part, part_video, resume,
    send_kick, send_youtube, tab_pull,
};
pub(crate) use picks::emote_host;
use picks::{broadcast_event, gif_event, refs_event};
pub use picks::{pending_keys_of, pending_text_key};
use serde_json::Value;
pub(crate) use social::special_chat;
use social::{
    announce_event, dm_deleted_event, dm_message_event, dm_typing_event, mention_event,
    origin_event, whisper_event,
};
pub use social::{dm_refs, dm_row_id, feed_row, origins_from};
pub use stream::pin_from;
use stream::{
    follow_colors, follow_history, follow_snapshot, pin_event, room_mode_event, roomstate_event,
    stream_line,
};
use tabs::config_event;
pub use tabs::{entries as tab_entries, tab_of};
pub use youtube::yt_connected;
use youtube::{yt_key, yt_line, yt_status};

/// a normalized chat line, ready for a channel buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatLine {
    pub platform: Platform,
    pub channel: String,
    /// the platform's own message id — what a later delete points at.
    pub id: Option<String>,
    pub user: String,
    pub color: Option<String>,
    pub badges: Vec<Badge>,
    pub reply_to: Option<String>,
    /// set when this line is an event notice, not plain chat.
    pub note: Option<Note>,
    /// sender id in paint space (see `Message::uid`).
    pub uid: Option<String>,
    pub extra: Extra,
    /// raw stream lifecycle facts behind a go-live / offline / game-switch
    /// note — what `streamev` pairs and dedupes on.
    pub stream: Option<StreamEv>,
    pub content: String,
    /// this message's own emote refs (relay `hsEmotes`, twitch `emotes` tag,
    /// kick `[emote:id:name]` tokens) — highest priority when parsing, see
    /// [`crate::emote::segments_with`].
    pub emotes: Vec<Emote>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Online,
    Offline,
    Update,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StreamEv {
    pub kind: StreamKind,
    pub game: String,
    pub prev_game: String,
    /// from a followed-channel push (`follow:stream:*`), not a joined room.
    pub follow: bool,
}

/// a line bound for a virtual tab: the row itself plus its labels. `heat` is
/// the server's number (feed rows only).
#[derive(Clone, Debug, PartialEq)]
pub struct SpecialLine {
    pub tab: TabKind,
    pub line: ChatLine,
    pub tags: Vec<Tag>,
    pub heat: f64,
    /// who a whisper / dm came from, with the id a reply needs.
    pub peer: Option<crate::social::Contact>,
}

/// whose lines a moderation event removes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// one message, by platform id.
    Msg(String),
    /// every line from one user (login or display name, case-insensitive).
    User(String),
    /// every line from one author by their paint-space id (`yt_<UC id>`): a youtube ban names the person
    /// by channel id, not by a name a line could be matched on.
    Author(String),
    /// the whole channel.
    All,
    /// a ban or timeout lifted from this person (kick's unban): their struck lines come back, except a line a mod
    /// deleted (that one stays struck).
    Unban(String),
}

/// a moderation event: the lines stay on screen, struck through and tagged
/// with `label` ("deleted", "timed out 10m", "banned", "cleared").
#[derive(Clone, Debug, PartialEq)]
pub struct Delete {
    pub platform: Platform,
    /// the tab's channel; empty = every channel of `platform` (youtube's
    /// delete frame is keyed by message id alone).
    pub channel: String,
    pub target: Target,
    pub label: String,
    /// how long a person was timed out for, in seconds: none for a ban, a deleted line or a clear.
    pub secs: Option<u64>,
    /// when the frame says it happened, in unix seconds (0 = it does not say): a replay is older than now.
    pub at: u64,
    /// the moderator's name when the platform says (kick does; twitch's chat does not), else empty.
    pub by: String,
}

/// the thread a `dm:message` is in, as far as the frame says.
#[derive(Clone, Debug, PartialEq)]
pub enum DmPlace {
    /// the frame does not say (an older server): treated as the sender's private line to you.
    Unknown,
    /// a thread of two: `to` is the other member from the sender's side (`to_user_id`), when named; `thread`
    /// the thread's id (`threadId`), when the frame has one a path can carry.
    Direct {
        to: Option<String>,
        thread: Option<String>,
    },
    /// a group thread, with its name when it has one (`thread_name`) and its id.
    Group {
        name: Option<String>,
        thread: Option<String>,
    },
}

/// what an inbound frame turned into.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Chat(ChatLine),
    Backfill(Vec<ChatLine>),
    /// lines removed by a mod, plus the mod-log note to show (clearchat has
    /// one; a single deleted message doesn't).
    Delete {
        line: Option<ChatLine>,
        del: Delete,
    },
    /// twitch's word on which mod did an action (`modlog:action`), pushed only to a moderator's own sockets.
    ModBy(crate::modlog::Named),
    /// a mention-rule hit, whisper, DM or feed row for a virtual tab.
    Special(SpecialLine),
    /// your own whisper or dm, said on the site, another device or here (`whisper:sent`, `dm:sent`): the
    /// person is named by id alone.
    Echo(crate::social::Echo),
    /// a message in one of your dm threads (`dm:message`): `from` is the sender's heatsync id, `place` what
    /// kind of thread it is in (the frame says: see [`DmPlace`]).
    DmMessage {
        from: String,
        place: DmPlace,
        line: SpecialLine,
    },
    /// a dm was deleted (`dm:message-deleted`): the row id it had in the whispers tab (see [`dm_row_id`]).
    DmGone(String),
    /// somebody is typing in one of your dm threads (`dm:typing`): their heatsync id. the server tells
    /// every member of the thread, the typist too.
    DmTyping(String),
    /// `chat:refs`: the picks a heatsync send was filed with, for the line `id` of a room.
    Refs {
        platform: Platform,
        channel: String,
        id: String,
        emotes: Vec<Emote>,
    },
    /// `chat:refs` told ahead of its line (no message id yet): the picks of the exact words `th` hashes, said by `user`.
    PendingRefs {
        platform: Platform,
        channel: String,
        user: String,
        th: String,
        emotes: Vec<Emote>,
    },
    /// `chat:gif`: the pictures of a twitch gif-keyboard line `id` of a room, whose caption came without them.
    Gifs {
        channel: String,
        id: String,
        gifs: Vec<crate::gif::Gif>,
    },
    /// `emote:broadcast`: the picture a signed-in sender's word is, for their lines (`login` lowercase).
    SenderPick {
        login: String,
        pick: Emote,
    },
    /// who this socket is signed in as (the `authenticated` frame's `userId`).
    Me(String),
    /// a feed row's heat moved (`heat:updated`).
    FeedHeat {
        id: String,
        heat: f64,
    },
    /// a feed row was hidden by moderation (`message:hidden`).
    FeedHidden {
        id: String,
    },
    /// a feed row was deleted, by its author or the site (`message-deleted`).
    FeedDeleted {
        id: String,
    },
    /// several events from one frame, in order.
    Batch(Vec<Event>),
    /// authentication outcome (true = ok).
    Auth(bool),
    /// result of an outbound send: ok, or an error reason.
    SendResult {
        ok: bool,
        error: Option<String>,
        /// the `reqId` the send went out under: the answer belongs to that one send.
        req: Option<String>,
    },
    /// followed channels already live at connect (`follow:live:snapshot`) —
    /// catch-up, never lines.
    FollowLive(Vec<(Platform, String)>),
    /// the user's last day of follow events (`follow:history`), oldest first:
    /// each a follow stream line plus its unix-ms time.
    FollowHistory(Vec<(ChatLine, u64)>),
    /// `follow:colors`: channel login (lowercase) → `#rrggbb`.
    FollowColors(Vec<(String, String)>),
    /// a channel pin was set (`Some`) or cleared (`None`).
    Pin(Platform, String, Option<Pin>),
    /// a twitch ROOMSTATE: the channel's current chat modes.
    Room(String, RoomState),
    Pong,
    /// `error` "max channels reached" (or "max subscriptions reached"): the socket holds the most rooms it may and
    /// refused a join. the frame names no room.
    RoomsFull,
    /// `profile:color`: a user's picked name color, by paint-space id.
    Color {
        /// paint-space id, when the push named one.
        id: Option<String>,
        /// the user's linked usernames, lowercased (platform not stated).
        names: Vec<String>,
        color: String,
    },
    /// `cosmetic:changed`: paints changed for these paint-space ids.
    Cosmetic(Vec<String>),
    /// `message-edited` / `message-updated`: a feed row's text (and the emote
    /// refs it now renders with) changed.
    FeedEdit {
        id: String,
        text: String,
        emotes: Vec<Emote>,
    },
    /// `account:changed`: linked platforms or scopes moved — re-ask who I am.
    Account,
    /// `youtube:status` for the tab named `key`: the stream it resolved to (`video`, empty
    /// when there is none) and the poller's `status`, with the line to show for it.
    YtStatus {
        key: String,
        video: String,
        status: String,
        /// the channel's own name and the stream's title, as far as the status says them
        /// (`connected` may say them only in a second frame, see the tui's `ytnamed`).
        owner: String,
        title: String,
        line: Option<ChatLine>,
    },
    /// `follows:changed`: the follow list moved — refetch it.
    Follows,
    /// `user:blocked`, `user:unblocked`, `mention-rules:changed`, `own-name:changed`, `you:changed`: the
    /// account moved on another device — read its lists again (what a reconnect does).
    AccountSync,
    /// a mute made, lifted, ended or cleared on another device.
    Mute(crate::people::Push),
    /// `emote:added` / `emote:removed` for a named account: the platform tokens that account
    /// goes by (`senderKeys`, at most 30) and its name, lowercased.
    EmoteChanged {
        keys: Vec<String>,
        username: String,
    },
    /// `channel-emotes:changed`: a room's emote set moved (on a provider, or heatsync's copy of it). the room is
    /// the unit read here, so the provider is not kept.
    RoomEmotes {
        platform: Platform,
        channel: String,
    },
    /// your own emotes changed on another device or the site (`emote:added` / `emote:removed` that name a
    /// slot or an emote id and no account, or `emotes:refresh`): read the inventory again.
    Inventory,
    /// `emote:removed` for your own account (another device, the site): `hash` and `name` as the frame names
    /// them, either may be missing (a slot alone, an emote deleted for everyone). the row leaves the list at
    /// once by its hash, else its name; a read follows as the check.
    InventoryRemoved {
        hash: Option<String>,
        name: Option<String>,
    },
    /// `emotes:ver`: the account's emote-set counter, sent right after `authenticated` on every connect. `None` =
    /// the server could not read it (or sent none): unknown.
    EmoteVer(Option<u64>),
    /// `site-settings:patch`: the settings keys that changed on the site (names only, at most 32).
    SettingsPatch(Vec<String>),
    /// `emote:blocked`: an emote was blocked on another device — read the account's list again.
    EmoteBlocked,
    /// `emote:unblocked`: this block key was dropped on another device — drop it here too.
    EmoteUnblocked(String),
    /// `multichat:config`: the tabs the account has saved, each as its channels in order, and the list's
    /// revision (a list older than one already read is stale).
    Tabs {
        tabs: Vec<Vec<(Platform, String)>>,
        /// every entry the list holds, as it came: what a write of the list sends back.
        raw: Vec<serde_json::Map<String, Value>>,
        rev: Option<f64>,
    },
    /// `multichat:none`: the answer to a pull when the account has saved no tabs.
    TabsNone,
    /// `emote:blocks-cleared`: the account's blocks were all cleared on another device.
    EmoteBlocksCleared,
    /// `user-warned`: a moderator warned this account, with their reason (the frame never says who).
    Warned(String),
    /// `automod:hold`: twitch's automod is holding a message in a room a moderator watches.
    Held {
        room: String,
        row: crate::modpanel::lists::Row,
    },
    /// `automod:update`: a held message was settled (allowed, denied or lapsed) by anyone.
    HeldSettled {
        room: String,
        id: String,
    },
    /// `chat:origin`: the server posted one leg of a heatsync send and files platform message
    /// `id` under send `sid` (see [`crate::sendfold`]).
    Origin {
        platform: Platform,
        id: String,
        sid: String,
        /// the chats the send went to, as the server says (0 = it did not).
        legs: u32,
        /// the platforms it names, as [`crate::sendfold::chat_bit`]s (0 = it named none).
        chats: u8,
    },
    /// `chat:origin_broadcast`: another device of this account sent `text` as send `sid`.
    Announce {
        sid: String,
        text: String,
        at_ms: u64,
    },
    Ignore,
}

/// a channel's chat modes as one ROOMSTATE carried them: `None` = the tag was
/// absent, i.e. unchanged (twitch's later ROOMSTATEs list only what changed).
/// `followers` is minutes (-1 = off, 0 = any follower).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoomState {
    pub slow: Option<u32>,
    pub followers: Option<i32>,
    pub emote_only: Option<bool>,
    pub subs_only: Option<bool>,
}

/// the most lines one `irc:backlog` is read for (the server keeps 500 a room).
const BACKLOG_MAX: usize = 500;

/// one twitch record (an `irc:message`'s `message`, or a row of a backlog) as a line: chat, a usernotice
/// (sub, gift, raid, announcement) or a notice. anything else is not a line.
fn irc_line(m: &Value, channel: Option<&Value>) -> Option<ChatLine> {
    match m.get("type").and_then(Value::as_str) {
        Some("usernotice") => usernotice_line(m, channel),
        Some("notice") => notice_line(m, channel),
        Some("privmsg") | None => line_from(m, Platform::Twitch, channel),
        _ => None,
    }
}

/// the answer to a relayed send (kick or youtube), with the `reqId` it went out under. a signed-out youtube
/// send comes back as `auth_required`: said as the words that tell what to do, never the code.
fn send_result(v: &Value, youtube: bool) -> Event {
    let error = v.get("error").and_then(Value::as_str);
    let error = match error {
        Some("auth_required") if youtube => Some(tr("input.talk_no_login").to_string()),
        e => e.map(str::to_string),
    };
    Event::SendResult {
        ok: v.get("ok").and_then(Value::as_bool).unwrap_or(false),
        error,
        req: line::str_or_num(v, &["reqId"]),
    }
}

/// parse one inbound text frame. unknown / malformed frames become `Ignore`
/// rather than erroring — a hostile or new server can't crash the client.
pub fn parse(raw: &str) -> Event {
    let v: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Event::Ignore,
    };
    match v.get("type").and_then(Value::as_str).unwrap_or("") {
        // the irc:message frame multiplexes every twitch IRC record type —
        // chat, usernotice (subs/gifts/raids/announcements), moderation.
        // clearmsg, clearchat and roomstate are delete / room events, never lines.
        "irc:message" if is_irc(&v, "clearmsg") => clearmsg_event(&v),
        "irc:message" if is_irc(&v, "clearchat") => clearchat_event(&v),
        "irc:message" if is_irc(&v, "roomstate") => roomstate_event(&v),
        "irc:message" => v
            .get("message")
            .and_then(|m| irc_line(m, v.get("channel")))
            .map(Event::Chat)
            .unwrap_or(Event::Ignore),
        // the answer to `irc:resume`: the lines a room said since the time asked. only lines come back
        // from it (never a delete or a room mode), each as a replay: it is drawn where its time puts it,
        // never rings, and a line already drawn is dropped by its id
        "irc:backlog" => {
            let channel = v.get("channel");
            Event::Backfill(
                v.get("messages")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .take(BACKLOG_MAX)
                            .filter_map(|m| irc_line(m, channel))
                            .collect()
                    })
                    .unwrap_or_default(),
            )
        }
        // stream lifecycle + hype + redemptions + polls and predictions, all platforms (the frame
        // carries its platform). twitch stream:sub / stream:sub-gift are
        // deliberately NOT parsed — the IRC usernotice already covers every
        // channel, and connected broadcasters would double-post.
        "stream:online"
        | "stream:offline"
        | "stream:update"
        | "stream:raid"
        | "stream:raid-in"
        | "stream:redeem"
        | "stream:hype-start"
        | "stream:hype-end"
        | "stream:hype-progress"
        | "stream:shoutout"
        | "stream:poll"
        | "stream:prediction"
        | "moment:spike" => stream_line(&v).map(Event::Chat).unwrap_or(Event::Ignore),
        "follow:stream:online" | "follow:stream:offline" | "follow:stream:update" => {
            stream_line(&v).map(Event::Chat).unwrap_or(Event::Ignore)
        }
        "stream:room-mode" => room_mode_event(&v),
        "follow:history" => follow_history(&v),
        "follow:colors" => follow_colors(&v),
        "pin:set" | "pin:clear" => pin_event(&v),
        "follow:live:snapshot" => follow_snapshot(&v),
        "kick-sub-event" => kick_sub_line(&v).map(Event::Chat).unwrap_or(Event::Ignore),
        "kick-kicks-event" => kick_kicks_line(&v)
            .map(Event::Chat)
            .unwrap_or(Event::Ignore),
        "kick-notices-backfill" => kick_notices(&v),
        "youtube:status" => yt_status(&v),
        "kick-chat-message" => v
            .get("data")
            .and_then(|d| line_from(d, Platform::Kick, d.get("channel")))
            .map(|mut l| {
                l.extra.ring = v.get("_seq").and_then(Value::as_u64).unwrap_or(0);
                Event::Chat(l)
            })
            .unwrap_or(Event::Ignore),
        "kick-chat-backfill" => {
            let lines = v
                .get("messages")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|d| line_from(d, Platform::Kick, d.get("channel")))
                        .collect()
                })
                .unwrap_or_default();
            Event::Backfill(lines)
        }
        // youtube arrives batched, one frame type for live and replay. the server marks a
        // subscribe's backlog `replay: true` (the site reads it the same way, `data.replay === true`):
        // that is a Backfill. a frame without it is live, each line a Chat.
        "youtube:chat" => {
            let video = yt_key(&v);
            let frame_video = Some(line::field(&v, "videoId"))
                .filter(|i| crate::ytname::video_id(i))
                .unwrap_or_default();
            let lines = v
                .get("messages")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| yt_line(m, &video, &frame_video))
                        .collect()
                })
                .unwrap_or_default();
            if v.get("replay").and_then(Value::as_bool) == Some(true) {
                Event::Backfill(lines)
            } else {
                Event::Batch(lines.into_iter().map(Event::Chat).collect())
            }
        }
        "youtube:delete" => youtube_delete_event(&v),
        "kick-moderation" => kick_moderation_event(&v),
        "modlog:action" => mod_by(&v).map_or(Event::Ignore, Event::ModBy),
        "mention:rule-match" => mention_event(&v),
        "whisper:new" => whisper_event(&v, TabKind::Whispers),
        "dm:new" => whisper_event(&v, TabKind::Whispers),
        "dm:message" => dm_message_event(&v),
        "dm:message-deleted" => dm_deleted_event(&v),
        "dm:typing" => dm_typing_event(&v),
        "whisper:sent" => crate::social::echo(&v, false).map_or(Event::Ignore, Event::Echo),
        "dm:sent" => crate::social::echo(&v, true).map_or(Event::Ignore, Event::Echo),
        "new-message" => feed_row(&v).map(Event::Special).unwrap_or(Event::Ignore),
        "heat:updated" => match (
            str_or_num(&v, &["messageId", "message_id", "id"]),
            v.get("newHeat").and_then(Value::as_f64),
        ) {
            (Some(id), Some(heat)) => Event::FeedHeat { id, heat },
            _ => Event::Ignore,
        },
        "message:hidden" => match str_or_num(&v, &["id", "messageId"]) {
            Some(id) => Event::FeedHidden { id },
            None => Event::Ignore,
        },
        "message-deleted" => match str_or_num(&v, &["message_id"]) {
            Some(id) => Event::FeedDeleted { id },
            None => Event::Ignore,
        },
        "chat:refs" => refs_event(&v),
        "chat:gif" => gif_event(&v),
        "emote:broadcast" => broadcast_event(&v),
        "authenticated" => match str_or_num(&v, &["userId"]) {
            Some(id) => Event::Batch(vec![Event::Auth(true), Event::Me(id)]),
            None => Event::Auth(true),
        },
        "authentication_failed" => Event::Auth(false),
        "chat:send_kick_result" => send_result(&v, false),
        "chat:send_youtube_result" => send_result(&v, true),
        "pong" => Event::Pong,
        "error"
            if matches!(
                v.get("message").and_then(Value::as_str),
                Some("max channels reached" | "max subscriptions reached")
            ) =>
        {
            Event::RoomsFull
        }
        // a user's name color changed on heatsync (paint space id).
        "profile:color" => {
            let id = v
                .get("userId")
                .and_then(Value::as_str)
                .and_then(|s| paint_id("", s));
            // bounded: a hostile frame can't make us hold a wall of names
            let names: Vec<String> = v
                .get("usernames")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= 64)
                        .map(|s| sanitize::clean(s).to_lowercase())
                        .take(16)
                        .collect()
                })
                .unwrap_or_default();
            match v.get("color").and_then(color_str) {
                Some(color) if id.is_some() || !names.is_empty() => Event::Color {
                    id,
                    names,
                    color: color.to_string(),
                },
                _ => Event::Ignore,
            }
        }
        // paints / badges changed for these ids — refetch what's cached.
        "cosmetic:changed" => Event::Cosmetic(
            v.get("ids")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter_map(|s| paint_id("", s))
                        .collect()
                })
                .unwrap_or_default(),
        ),
        "message-edited" => feed_edit(&v),
        "message-updated" => feed_updated(&v),
        "chat:origin" => origin_event(&v),
        "chat:origin_broadcast" => announce_event(&v),
        "account:changed" => Event::Account,
        "follows:changed" => Event::Follows,
        // the account's own lists moved on another device (the block frames ride the same private room as
        // `account:changed`, which a terminal login joins): the catch-up a reconnect runs reads them again
        "user:blocked"
        | "user:unblocked"
        | "mention-rules:changed"
        | "own-name:changed"
        | "you:changed" => Event::AccountSync,
        ty @ ("mute:added" | "mute:removed" | "mute:expired" | "mute:cleared"
        | "pingignore:added" | "pingignore:removed") => {
            crate::people::push_of(&v, ty).map_or(Event::Ignore, Event::Mute)
        }
        // a streamer changed their emotes: the frame names the account (a viewer's own change has no name)
        "emote:added" | "emote:removed" => match v.get("username").and_then(Value::as_str) {
            Some(name) if !name.is_empty() => Event::EmoteChanged {
                keys: v
                    .get("senderKeys")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .take(30)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default(),
                username: name.to_ascii_lowercase(),
            },
            // your own change (another device, the site) names a slot or an emote id and no account
            _ if v.get("slot").is_some() || v.get("emoteId").is_some() => {
                let text = |k: &str| {
                    v.get(k)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty() && s.len() <= 200)
                        .map(String::from)
                };
                if v.get("type").and_then(Value::as_str) == Some("emote:removed") {
                    Event::InventoryRemoved {
                        hash: text("hash"),
                        name: text("name"),
                    }
                } else {
                    Event::Inventory
                }
            }
            _ => Event::Ignore,
        },
        "emotes:ver" => Event::EmoteVer(v.get("ver").and_then(Value::as_u64)),
        "emotes:refresh" => Event::Inventory,
        "channel-emotes:changed" => {
            let text = |k: &str| v.get(k).and_then(Value::as_str);
            let name_ok = |c: &str| {
                (1..=64).contains(&c.len())
                    && c.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'@' | b'.')
                    })
            };
            match (
                text("platform").and_then(Platform::from_id),
                text("channel"),
            ) {
                (Some(platform), Some(c)) if name_ok(c) => Event::RoomEmotes {
                    platform,
                    channel: c.to_string(),
                },
                _ => Event::Ignore,
            }
        }
        "emote:blocked" => Event::EmoteBlocked,
        "emote:unblocked" => match v.get("hash").and_then(Value::as_str) {
            Some(h) if !h.is_empty() && h.len() <= 255 && !h.chars().any(char::is_control) => {
                Event::EmoteUnblocked(h.to_string())
            }
            _ => Event::Ignore,
        },
        "emote:blocks-cleared" => Event::EmoteBlocksCleared,
        "multichat:config" => config_event(&v),
        "multichat:none" => Event::TabsNone,
        // the keys the site changed (names only: the terminal reads the values back from the account)
        "site-settings:patch" => {
            let keys: Vec<String> = v
                .get("patches")
                .and_then(Value::as_object)
                .map(|m| {
                    m.keys()
                        .filter(|k| k.len() <= 64)
                        .take(32)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            if keys.is_empty() {
                Event::Ignore
            } else {
                Event::SettingsPatch(keys)
            }
        }
        // a moderator warned this account (the frame never says who)
        "user-warned" => {
            let reason = v
                .get("reason")
                .and_then(Value::as_str)
                .map(|s| sanitize::clean(&s.replace(['\n', '\r'], " ")))
                .unwrap_or_default();
            let reason: String = reason.chars().take(300).collect();
            match reason.trim() {
                "" => Event::Ignore,
                r => Event::Warned(r.to_string()),
            }
        }
        "automod:hold" => crate::modpanel::lists::held_row(&v)
            .map(|(room, row)| Event::Held { room, row })
            .unwrap_or(Event::Ignore),
        "automod:update" => {
            let room = v
                .get("broadcasterLogin")
                .and_then(Value::as_str)
                .map(str::to_lowercase)
                .unwrap_or_default();
            match crate::modpanel::lists::id_of(&v, "msgId") {
                Some(id) => Event::HeldSettled { room, id },
                None => Event::Ignore,
            }
        }
        _ => Event::Ignore,
    }
}
