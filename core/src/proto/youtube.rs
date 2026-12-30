//! youtube frames: the connected state, status lines and chat lines.

use super::line::{badges_from, field, msg_emotes, paint_id, send_id, wire_ms};
use super::moderation::id_of;
use super::notes::{note_line, split_headline};
use super::{ChatLine, Event};
use crate::events::Switch;
use crate::i18n::{tr, trf};
use crate::{Extra, Note, NoteKind, Platform};
use serde_json::Value;

/// the tab a youtube frame is for: the routing key we subscribed with (`channelId`, the
/// video id or the lowercase `@handle` the tab is named), else the video it is about.
pub(super) fn yt_key(v: &Value) -> String {
    let key = field(v, "channelId");
    if key.is_empty() {
        field(v, "videoId")
    } else {
        key
    }
}

/// `youtube:status`: what the tab shows (a line, when the status has words), and which
/// video the tab's name resolved to — what a send or a part names (`ytlive`).
pub(super) fn yt_status(v: &Value) -> Event {
    let key = yt_key(v);
    let status = field(v, "status");
    if key.is_empty() || status.is_empty() {
        return Event::Ignore;
    }
    Event::YtStatus {
        line: yt_status_line(v, &key, &status),
        video: field(v, "videoId"),
        owner: yt_owner(v),
        title: field(v, "title"),
        status,
        key,
    }
}

/// a youtube channel's name as a status gives it, at most [`MAX_OWNER`] characters.
fn yt_owner(v: &Value) -> String {
    field(v, "channelName").chars().take(MAX_OWNER).collect()
}

/// the longest youtube channel name kept (it labels a tab).
const MAX_OWNER: usize = 64;

/// what a youtube `connected` line says: with the channel's name when it is known.
pub fn yt_connected(owner: &str) -> String {
    if owner.is_empty() {
        tr("proto.connected").to_string()
    } else {
        trf("proto.connected_name", &[("name", owner)])
    }
}

/// youtube poller status → connected (with the channel's actual name — the
/// tab label is just a video id or a handle) / ended / not live / chat off / error.
fn yt_status_line(v: &Value, video: &str, status: &str) -> Option<ChatLine> {
    let (kind, what, text) = match status {
        "ended" => (
            NoteKind::Offline,
            tr("proto.stream_ended").to_string(),
            String::new(),
        ),
        "connected" => (
            NoteKind::Notice,
            yt_connected(&yt_owner(v)),
            field(v, "title"),
        ),
        "error" => (
            NoteKind::Notice,
            tr("proto.connection_error").to_string(),
            field(v, "error"),
        ),
        // the handle after the words, as the desktop app says it: youtube: not live right now (@name)
        "not-live" => (
            NoteKind::Quiet,
            match video.strip_prefix('@') {
                Some(_) => format!("{} ({video})", tr("proto.yt_not_live")),
                None => tr("proto.yt_not_live").to_string(),
            },
            String::new(),
        ),
        "chat-off" => (
            NoteKind::Notice,
            tr("proto.yt_chat_off").to_string(),
            String::new(),
        ),
        // chat is connected, the broadcast has not started
        "upcoming" => (
            NoteKind::Notice,
            tr("proto.yt_upcoming").to_string(),
            String::new(),
        ),
        _ => return None,
    };
    note_line(
        Platform::Youtube,
        video.to_string(),
        String::new(),
        None,
        kind,
        what,
        text,
    )
}

/// a membership line that counts months ("member for 6 months", "2 years") is a milestone, any other (a
/// welcome, or no words) is a join: the extension's own split (`classifyYtMembership`).
fn is_milestone(system: &str) -> bool {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (welcome, months) = RE.get_or_init(|| {
        (
            Regex::new(r"(?i)^welcome\b").expect("a fixed pattern"),
            Regex::new(r"(?i)\bmember for\b|\b\d+\s*(month|months|year|years)\b")
                .expect("a fixed pattern"),
        )
    });
    let s = system.trim();
    !s.is_empty() && !welcome.is_match(s) && months.is_match(s)
}

/// one message out of a `youtube:chat` batch. field names differ from the
/// twitch/kick shape (`user`/`text`, not `username`/`content`); paid and
/// membership types become inline notes (`amount` is a display string like
/// "$5.00", passed through as-is).
pub(super) fn yt_line(m: &Value, video: &str, frame_video: &str) -> Option<ChatLine> {
    let mut user = field(m, "user");
    let text = field(m, "text");
    let (content, ticket) = crate::dupe::strip_marks(&text);
    // its emoji pictures, and the heatsync picks and inventory a line can carry on any platform
    let (content, emotes) = msg_emotes(m, Platform::Youtube, content);
    let amount = field(m, "amount");
    let kind = m.get("type").and_then(Value::as_str).unwrap_or("message");
    let held = match kind {
        "superchat" => Some(Switch::YtSuperchat),
        "supersticker" => Some(Switch::YtSupersticker),
        "membership" => Some(if is_milestone(&field(m, "systemMsg")) {
            Switch::YtMilestone
        } else {
            Switch::YtMembership
        }),
        "giftpurchase" | "gift" => Some(Switch::YtGifts),
        "poll" => Some(Switch::Poll),
        _ => None,
    };
    let note = match kind {
        "superchat" => Some(Note {
            kind: NoteKind::Cheer,
            what: if amount.is_empty() {
                tr("proto.superchat").into()
            } else {
                trf("proto.superchat_amount", &[("amount", &amount)])
            },
        }),
        "supersticker" => Some(Note {
            kind: NoteKind::Cheer,
            what: if amount.is_empty() {
                tr("proto.supersticker").into()
            } else {
                trf("proto.supersticker_amount", &[("amount", &amount)])
            },
        }),
        "membership" => {
            let sys = field(m, "systemMsg");
            let what = split_headline(&mut user, &sys);
            Some(Note {
                kind: NoteKind::Sub,
                what: if what.is_empty() {
                    tr("proto.became_member").into()
                } else {
                    what
                },
            })
        }
        "giftpurchase" | "giftredemption" => {
            let sys = field(m, "systemMsg");
            let what = split_headline(&mut user, &sys);
            Some(Note {
                kind: NoteKind::Gift,
                what: if what.is_empty() {
                    tr("proto.gifted_memberships").into()
                } else {
                    what
                },
            })
        }
        // a jewel gift or a giving donation ("x sent Treat", "x donated $5.00 to <nonprofit>"), a poll
        // ("poll: <question> — a / b"), a room mode change ("Slow mode is on"): the server's whole line.
        // an anonymous donation names no chatter, its "Anonymous" is a word in the line
        "gift" | "poll" | "mode" => {
            let sys = field(m, "systemMsg");
            if sys.is_empty() {
                return None;
            }
            let what = split_headline(&mut user, &sys);
            Some(Note {
                kind: match kind {
                    "gift" => NoteKind::Gift,
                    "mode" => NoteKind::Mode,
                    _ => NoteKind::Notice,
                },
                what,
            })
        }
        _ => None,
    };
    if user.is_empty() && content.is_empty() && note.is_none() {
        return None;
    }
    Some(ChatLine {
        platform: Platform::Youtube,
        channel: video.to_string(),
        id: id_of(m),
        user,
        // the site never draws a youtube name in the frame's colour (a super chat's is its card's): the name's steady hue
        color: None,
        // the server reads the owner / moderator / verified / member roles off the message and sends
        // them under the site's own names (`badges: [{name, version}]`); the member's picture address rides in
        // `extra.badge_art` (the app keeps it per room and believes it only on youtube's own hosts)
        badges: badges_from(m.get("badges")),
        reply_to: None,
        note,
        extra: Extra {
            said_ms: wire_ms(m),
            sid: send_id(m, "_sendId"),
            ticket,
            event: held,
            // the relay names the video once, on the frame: a line that names none of its own is said in that one
            video: Some(field(m, "videoId"))
                .filter(|v| crate::ytname::video_id(v))
                .unwrap_or_else(|| frame_video.to_string()),
            badge_art: member_art(m),
            ..Extra::default()
        },
        stream: None,
        content,
        uid: m
            .get("authorChannelId")
            .and_then(Value::as_str)
            .and_then(|c| paint_id("yt_", c)),
        emotes,
    })
}

/// the picture address of a member's badge in a youtube frame (`badges: [{name: "member", url}]`), as sent
fn member_art(m: &Value) -> Option<Box<str>> {
    m.get("badges")?
        .as_array()?
        .iter()
        .find(|b| b.get("name").and_then(Value::as_str) == Some("member"))?
        .get("url")?
        .as_str()
        .filter(|u| !u.is_empty() && u.len() <= 300)
        .map(Box::from)
}
