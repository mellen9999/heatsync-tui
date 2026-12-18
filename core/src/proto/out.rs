//! outbound frames: joins, parts, heartbeat, authenticate and sends.

use crate::Platform;
use serde_json::{json, Value};

/// outbound: subscribe to a channel's live chat. youtube subscribes by page url
/// (watch, @handle/live or channel/live; the server resolves it): a youtube tab is
/// named by its video id, @handle or channel id.
/// twitch needs BOTH: `irc:join` for chat, `channel:join` for the room the
/// server pushes stream:online/offline/update/raid/redeem into.
pub fn join(platform: Platform, channel: &str) -> Vec<String> {
    match platform {
        Platform::Twitch => vec![
            json!({ "type": "channel:join", "platform": "twitch", "channel": channel }),
            json!({ "type": "irc:join", "channel": channel }),
        ],
        Platform::Kick => {
            vec![json!({ "type": "channel:join", "platform": "kick", "channel": channel })]
        }
        // `channelId` is the routing key the server names back in this stream's frames — its
        // pinned banner (`pin:set` / `pin:clear`) goes to nobody who did not send one. our key
        // is the tab's name (a video id, or the lowercase `@handle`), so every frame lands in
        // `Channel::matches`. a handle's url is resolved by the server to the stream live now.
        Platform::Youtube => {
            let (url, key) = crate::ytname::subscribe(channel);
            vec![json!({ "type": "youtube:subscribe", "url": url, "channelId": key })]
        }
    }
    .iter()
    .map(Value::to_string)
    .collect()
}

/// outbound: ask a twitch room for the lines it said after `since_ms` (unix ms). the server answers with
/// `irc:backlog`. sent after a reconnect, once the room is joined again.
pub fn resume(channel: &str, since_ms: u64) -> String {
    json!({ "type": "irc:resume", "channel": channel, "since": since_ms }).to_string()
}

/// outbound: for each kick room, the last relay count the socket heard in it: the relay resends the lines
/// that came after (`kick-chat-message` frames again). at most 200 rooms, the relay's own cap.
pub fn ack_channels(rooms: &[(String, u64)]) -> String {
    let channels: Vec<Value> = rooms
        .iter()
        .take(200)
        .map(|(c, n)| json!({ "channel": format!("kick/{c}"), "lastSeq": n }))
        .collect();
    json!({ "type": "ack:channels", "channels": channels }).to_string()
}

/// outbound: ask for the tab list the account has saved. `answer` asks for `multichat:none` when it holds
/// none (a person waiting on the reply); without it a pull with nothing saved is not answered. a terminal
/// login's socket may send this (and no write of the list: `multichat:sync` is refused it).
pub fn tab_pull(answer: bool) -> String {
    json!({ "type": "multichat:pull", "answer": answer }).to_string()
}

/// outbound: stop a youtube stream by its video id (what a handle's tab resolved to).
pub fn part_video(video: &str) -> String {
    json!({ "type": "youtube:unsubscribe", "videoId": video }).to_string()
}

/// outbound: unsubscribe.
pub fn part(platform: Platform, channel: &str) -> Vec<String> {
    match platform {
        Platform::Twitch => vec![
            json!({ "type": "channel:leave", "platform": "twitch", "channel": channel }),
            json!({ "type": "irc:part", "channel": channel }),
        ],
        Platform::Kick => {
            vec![json!({ "type": "channel:leave", "platform": "kick", "channel": channel })]
        }
        Platform::Youtube => vec![json!({ "type": "youtube:unsubscribe", "videoId": channel })],
    }
    .iter()
    .map(Value::to_string)
    .collect()
}

/// outbound: subscribe to the heatsync site feed ("new") — its `new-message`,
/// `heat:updated` and `message:hidden` frames only reach joined sockets.
pub fn feed_join() -> String {
    json!({ "type": "feed:join", "feed": "new" }).to_string()
}

pub fn feed_leave() -> String {
    json!({ "type": "feed:leave", "feed": "new" }).to_string()
}

/// outbound: keepalive, send every ~10s (server replies `pong`).
pub fn heartbeat() -> String {
    json!({ "type": "presence:heartbeat" }).to_string()
}

/// outbound: authenticate a session so sends are accepted. server replies
/// `authenticated` / `authentication_failed`.
pub fn authenticate(token: &str) -> String {
    json!({ "type": "authenticate", "token": token }).to_string()
}

/// outbound: post a message to a kick channel (relayed via the user's extension).
/// text is 1–500 chars server-side; `req` correlates the result frame.
/// note: twitch has NO send path — the relay ingests twitch read-only.
pub fn send_kick(channel: &str, text: &str, req: u64, send_id: &str) -> String {
    with_send_id(
        json!({
            "type": "chat:send_kick",
            "channel": channel,
            "text": text,
            "reqId": req.to_string(),
        }),
        send_id,
    )
}

/// the send's id rides on the frame, so the server files each posted leg under it.
fn with_send_id(mut f: Value, send_id: &str) -> String {
    if !send_id.is_empty() {
        f["sendId"] = json!(send_id);
    }
    f.to_string()
}

/// outbound: post to a youtube live chat (relayed via the user's extension).
/// text is 1–200 chars server-side; requires an authenticated session.
pub fn send_youtube(video: &str, text: &str, req: u64, send_id: &str) -> String {
    with_send_id(
        json!({
            "type": "chat:send_youtube",
            "videoId": video,
            "text": text,
            "reqId": req.to_string(),
        }),
        send_id,
    )
}
