//! stream frames: live and offline lines, follow lists, pins and room state.

use super::line::{color_of, color_str, field, platform_of, stream_uid};
use super::notes::note_line;
use super::{ChatLine, Event, RoomState, StreamEv, StreamKind};
use crate::emote;
use crate::events::Switch;
use crate::i18n::{tr, trf};
use crate::{NoteKind, Pin, Platform, Train};
use serde_json::Value;

/// the most characters of what a viewer typed with a redeem that a row carries (the site and the
/// extension cut it there too).
const REDEEM_INPUT_MAX: usize = 500;

/// a pin object (`pin:set`'s `pin`, or `/api/pin`'s) → [`Pin`]; none without text.
pub fn pin_from(p: &Value, platform: Platform) -> Option<Pin> {
    let user = {
        let d = field(p, "display_name");
        if d.is_empty() {
            field(p, "username")
        } else {
            d
        }
    };
    let text = field(p, "content");
    // kick pins its emotes as `[emote:id:name]` tokens: they read as names, as on the line
    let text = match platform {
        Platform::Kick => emote::kick_native(&text).0,
        _ => text,
    };
    (!text.is_empty()).then(|| Pin {
        id: field(p, "id"),
        user,
        text,
    })
}

pub(super) fn pin_event(v: &Value) -> Event {
    let (Some(p), ch) = (platform_of(&field(v, "platform")), field(v, "channel")) else {
        return Event::Ignore;
    };
    if ch.is_empty() {
        return Event::Ignore;
    }
    match v.get("type").and_then(Value::as_str) {
        Some("pin:set") => match v.get("pin").and_then(|pin| pin_from(pin, p)) {
            Some(pin) => Event::Pin(p, ch, Some(pin)),
            None => Event::Ignore,
        },
        _ => Event::Pin(p, ch, None),
    }
}

pub(super) fn roomstate_event(v: &Value) -> Event {
    let (Some(m), Some(ch)) = (v.get("message"), v.get("channel").and_then(Value::as_str)) else {
        return Event::Ignore;
    };
    let flag = |k: &str| m.get(k).and_then(Value::as_bool);
    let n = |k: &str| m.get(k).and_then(Value::as_i64);
    Event::Room(
        ch.to_string(),
        RoomState {
            slow: n("slow").map(|x| x.clamp(0, u32::MAX as i64) as u32),
            followers: n("followersOnly").map(|x| x.clamp(-1, i32::MAX as i64) as i32),
            emote_only: flag("emoteOnly"),
            subs_only: flag("subsOnly"),
        },
    )
}

/// kick's `stream:room-mode`: the modes that moved (slow seconds, followers minutes with -1 off, subs, emote), one
/// note each in the words a twitch room's own change gets. hostile: a mode of the wrong type is left out, numbers bounded.
pub(super) fn room_mode_event(v: &Value) -> Event {
    let channel = field(v, "channel");
    if channel.is_empty() || v.get("platform").and_then(Value::as_str) != Some("kick") {
        return Event::Ignore;
    }
    let state = RoomState {
        slow: v
            .get("slow")
            .and_then(Value::as_i64)
            .map(|x| x.clamp(0, 86_400) as u32),
        followers: v
            .get("followers")
            .and_then(Value::as_i64)
            .map(|x| x.clamp(-1, 129_600) as i32),
        emote_only: v.get("emote").and_then(Value::as_bool),
        subs_only: v.get("subs").and_then(Value::as_bool),
    };
    let notes: Vec<Event> = crate::room::named(state)
        .into_iter()
        .filter_map(|what| {
            note_line(
                Platform::Kick,
                channel.clone(),
                String::new(),
                None,
                NoteKind::Mode,
                what,
                String::new(),
            )
        })
        .map(Event::Chat)
        .collect();
    if notes.is_empty() {
        Event::Ignore
    } else {
        Event::Batch(notes)
    }
}

/// the line, held by the stream-event switch `s`.
pub(super) fn held_by(mut l: ChatLine, s: Switch) -> ChatLine {
    l.extra.event = Some(s);
    l
}

/// a count as the other apps write it: halves go up (`Math.round`), never to the even one (`{:.0}` made 18.5 an 18
/// where the extension and the desktop app say 19)
fn whole(x: f64) -> String {
    (x.round() as i64).to_string()
}

fn stream_ev(kind: StreamKind, game: String, prev_game: String, follow: bool) -> StreamEv {
    StreamEv {
        kind,
        game,
        prev_game,
        follow,
    }
}

/// `follow:live:snapshot` → the (platform, channel) pairs already live.
pub(super) fn follow_snapshot(v: &Value) -> Event {
    let live = v
        .get("streams")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let platform = match field(s, "platform").to_lowercase().as_str() {
                        "twitch" => Platform::Twitch,
                        "kick" => Platform::Kick,
                        "youtube" => Platform::Youtube,
                        _ => return None,
                    };
                    let user = field(s, "username").to_lowercase();
                    (!user.is_empty()).then_some((platform, user))
                })
                .collect()
        })
        .unwrap_or_default();
    Event::FollowLive(live)
}

/// `follow:history` → the stored events as follow stream lines. only the three
/// lifecycle kinds count (stored `type` mirrors `follow:stream:*`, bare
/// `stream:*` is accepted too); a bad row never costs the others.
pub(super) fn follow_history(v: &Value) -> Event {
    let mut out: Vec<(ChatLine, u64)> = v
        .get("events")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let ty = e.get("type").and_then(Value::as_str)?;
                    let ty = ty.strip_prefix("follow:").unwrap_or(ty);
                    if !matches!(ty, "stream:online" | "stream:offline" | "stream:update") {
                        return None;
                    }
                    let at = e.get("time").and_then(Value::as_f64).filter(|t| *t > 0.0)?;
                    Some((stream_line_as(e, ty, true)?, at as u64))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|(_, at)| *at); // stable: oldest first
    if out.is_empty() {
        Event::Ignore
    } else {
        Event::FollowHistory(out)
    }
}

/// `follow:colors` → (login, `#rrggbb`) pairs; anything else in the map is dropped.
pub(super) fn follow_colors(v: &Value) -> Event {
    let colors: Vec<(String, String)> = v
        .get("colors")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, c)| {
                    let c = color_str(c)?;
                    (!k.is_empty()).then(|| (k.to_lowercase(), c.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    if colors.is_empty() {
        Event::Ignore
    } else {
        Event::FollowColors(colors)
    }
}

/// stream lifecycle / hype / redemption / heat-spike frames. these carry
/// their platform + channel — the receiver routes them like chat.
pub(super) fn stream_line(v: &Value) -> Option<ChatLine> {
    let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
    match ty.strip_prefix("follow:") {
        Some(t) => stream_line_as(v, t, true),
        None => stream_line_as(v, ty, false),
    }
}

/// [`stream_line`] with the (prefix-free) kind and follow flag already decided.
fn stream_line_as(v: &Value, ty: &str, follow: bool) -> Option<ChatLine> {
    let platform = match v.get("platform").and_then(Value::as_str)? {
        "twitch" => Platform::Twitch,
        "kick" => Platform::Kick,
        "youtube" => Platform::Youtube,
        _ => return None,
    };
    let channel = field(v, "channel");
    if channel.is_empty() {
        return None;
    }
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    // the streamer's own chat colour and paint-space id ride on every stream
    // frame; the three lifecycle rows wear them, the rest ignore them.
    let color = color_of(v);
    let who = channel.to_lowercase();
    let uid = stream_uid(v, platform);
    match ty {
        "stream:online" => {
            let game = field(v, "game");
            let what = if game.is_empty() {
                tr("proto.went_live").to_string()
            } else {
                trf("proto.went_live_game", &[("game", &game)])
            };
            let mut l = note_line(
                platform,
                channel,
                who,
                color,
                NoteKind::Live,
                what,
                field(v, "title"),
            )?;
            l.uid = uid;
            l.extra.event = Some(Switch::Online);
            l.stream = Some(stream_ev(StreamKind::Online, game, String::new(), follow));
            Some(l)
        }
        "stream:offline" => {
            let mut l = note_line(
                platform,
                channel,
                who,
                color,
                NoteKind::Offline,
                tr("proto.went_offline").into(),
                String::new(),
            )?;
            l.uid = uid;
            l.extra.event = Some(Switch::Offline);
            l.stream = Some(stream_ev(
                StreamKind::Offline,
                String::new(),
                String::new(),
                follow,
            ));
            Some(l)
        }
        // only a new game is worth a line; a title-only change is dropped
        // (the extension drops it too).
        "stream:update" => {
            let (game, prev) = (field(v, "game"), field(v, "prevGame"));
            if game.is_empty() || game == prev {
                return None;
            }
            let mut l = note_line(
                platform,
                channel,
                who,
                color,
                NoteKind::Category,
                trf("proto.switched_to", &[("game", &game)]),
                String::new(),
            )?;
            l.uid = uid;
            l.extra.event = Some(Switch::Game);
            l.stream = Some(stream_ev(StreamKind::Update, game, prev, follow));
            Some(l)
        }
        "stream:raid" => {
            let target = field(v, "target");
            if target.is_empty() {
                return None;
            }
            let viewers = n("viewers");
            let what = if viewers > 0 {
                trf(
                    "proto.raided_viewers",
                    &[("target", &target), ("viewers", &viewers.to_string())],
                )
            } else {
                trf("proto.raided", &[("target", &target)])
            };
            note_line(
                platform,
                channel,
                String::new(),
                None,
                NoteKind::Raid,
                what,
                String::new(),
            )
            .map(|l| held_by(l, Switch::Raid))
        }
        // a kick channel landing on this room: the same row and switch as a raid out
        "stream:raid-in" => {
            let from = field(v, "from");
            if from.is_empty() || platform != Platform::Kick {
                return None;
            }
            note_line(
                platform,
                channel,
                String::new(),
                None,
                NoteKind::Raid,
                trf(
                    "proto.raided_in",
                    &[
                        ("from", &from),
                        ("viewers", &n("viewers").min(10_000_000).to_string()),
                    ],
                ),
                String::new(),
            )
            .map(|l| held_by(l, Switch::Raid))
        }
        "stream:redeem" => {
            let title = field(v, "title");
            let cost = n("cost");
            let mut what = match (title.is_empty(), cost) {
                (false, c) if c > 0 => trf(
                    "proto.redeemed_cost",
                    &[("title", &title), ("cost", &c.to_string())],
                ),
                (false, _) => trf("proto.redeemed_title", &[("title", &title)]),
                _ => tr("proto.redeemed").to_string(),
            };
            // kick sends what the viewer typed only inside the redeem, never as a chat
            // line: it follows the cost (the site's redeemLine), the words only when
            // they typed some
            let typed: String = field(v, "input").chars().take(REDEEM_INPUT_MAX).collect();
            let typed = typed.trim();
            if !typed.is_empty() {
                what = format!("{what}: {typed}");
            }
            note_line(
                platform,
                channel,
                field(v, "user"),
                None,
                NoteKind::Redeem,
                what,
                String::new(),
            )
            .map(|l| held_by(l, Switch::Redeem))
        }
        "stream:hype-start" | "stream:hype-end" | "stream:hype-progress" => {
            let level = n("level").clamp(1, 1000).to_string();
            let (key, step) = match ty {
                "stream:hype-start" => ("proto.hype_start", Train::Running),
                "stream:hype-end" => ("proto.hype_end", Train::Ended),
                _ => ("proto.hype_standing", Train::Standing),
            };
            // where the train stands: a whole percent, or nothing to say
            let what = if step == Train::Standing {
                let percent = v
                    .get("percent")
                    .and_then(Value::as_u64)
                    .filter(|p| *p <= 100)?;
                trf(key, &[("level", &level), ("percent", &percent.to_string())])
            } else {
                trf(key, &[("level", &level)])
            };
            let mut l = note_line(
                platform,
                channel,
                String::new(),
                None,
                NoteKind::Hype,
                what,
                String::new(),
            )?;
            l.extra.train = Some(step);
            Some(held_by(l, Switch::Hype))
        }
        // a twitch shoutout the room gave (`out`) or got (`in`): the other channel's name, cleaned
        "stream:shoutout" => {
            let who = field(v, "user");
            let key = match v.get("dir").and_then(Value::as_str)? {
                "out" => "proto.shout_out",
                "in" => "proto.shout_in",
                _ => return None,
            };
            if who.trim().is_empty() {
                return None;
            }
            note_line(
                platform,
                channel,
                String::new(),
                None,
                NoteKind::Shout,
                trf(key, &[("who", &who)]),
                String::new(),
            )
            .map(|l| held_by(l, Switch::Raid))
        }
        // a twitch poll or prediction in a streamer's room: the server's whole line ("poll: <question> — a / b",
        // like youtube's), one switch each
        "stream:poll" | "stream:prediction" => note_line(
            platform,
            channel,
            String::new(),
            None,
            NoteKind::Notice,
            field(v, "message"),
            String::new(),
        )
        .map(|l| {
            held_by(
                l,
                if ty == "stream:poll" {
                    Switch::Poll
                } else {
                    Switch::Pred
                },
            )
        }),
        "moment:spike" => {
            let rate = v.get("rate").and_then(Value::as_f64)?;
            let base = v.get("baseline").and_then(Value::as_f64).unwrap_or(0.0);
            // the extension's words, the channel named in them: the row can land in any tab. usually
            // is never under 1, as there
            let what = trf(
                "proto.spike",
                &[
                    ("channel", &channel),
                    ("rate", &whole(rate)),
                    ("avg", &whole(base.max(1.0))),
                ],
            );
            // no link to the moment's page: the row says it all, as on the site and the ext
            note_line(
                platform,
                channel,
                String::new(),
                None,
                NoteKind::Spike,
                what,
                String::new(),
            )
            .map(|l| held_by(l, Switch::Spike))
        }
        _ => None,
    }
}
