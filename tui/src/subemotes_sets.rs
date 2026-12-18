//! your twitch emotes when the terminal's twitch login holds no emote permission: a login made through
//! heatsync's no-account door is chat-only, so twitch's per-user answer (`subemotes_live`) refuses it. twitch
//! still names the sets a login may use (subs, bits, turbo, prime) in the GLOBALUSERSTATE it sends when the
//! login joins chat, and helix's get emote sets reads them with no permission past chat. one short chat
//! visit (no channel joined, nothing said), then one ask per 25 sets. the token goes to twitch alone; every
//! answer is hostile and bounded. follower emotes are not in a set: they need the permission

use std::io::ErrorKind;
use std::time::{Duration, Instant};

use heatsync_core::emote::Emote;
use heatsync_core::subemotes::{from_helix, joined};
use serde_json::Value;
use tungstenite::Message;

use crate::dial::{self, tcp_of};
use crate::grant::agent;

const IRC: &str = "wss://irc-ws.chat.twitch.tv:443";
const SETS: &str = "https://api.twitch.tv/helix/chat/emotes/set";
/// how long twitch has to say hello after the login
const WAIT: Duration = Duration::from_secs(10);
/// twitch takes 25 ids per ask; a person with every sub there is stays far under the cap
const PER_ASK: usize = 25;
const MAX_SETS: usize = 250;
const MAX_BODY: u64 = 2 << 20;

fn ok_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// the ids of an `emote-sets` tag, checked: twitch's own sets are digits or uuids.
pub(crate) fn ids(tag: &str) -> Vec<String> {
    let mut v: Vec<String> = tag
        .split(',')
        .filter(|s| ok_id(s))
        .map(str::to_string)
        .collect();
    v.sort_unstable();
    v.dedup();
    v.truncate(MAX_SETS);
    v
}

/// the `emote-sets` tag of a GLOBALUSERSTATE line; None for any other line.
pub(crate) fn hello_sets(line: &str) -> Option<&str> {
    let (tags, rest) = line.strip_prefix('@')?.split_once(' ')?;
    if rest.trim_end().rsplit(' ').next() != Some("GLOBALUSERSTATE") {
        return None;
    }
    tags.split(';')
        .find_map(|kv| kv.strip_prefix("emote-sets="))
}

/// the rows of an emote set answer that are yours: twitch's globals are offered as globals already.
pub(crate) fn yours(v: &Value) -> Vec<Emote> {
    let rows: Vec<Value> = v
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| {
            !matches!(
                r.get("emote_type").and_then(Value::as_str),
                Some("globals" | "smilies")
            )
        })
        .cloned()
        .collect();
    from_helix(&serde_json::json!({ "data": rows })).0
}

/// the sets twitch names for this login on joining chat; None = no answer in time.
pub(crate) fn hello(login: &str, token: &str) -> Option<String> {
    let mut ws = dial::dial(IRC, None, dial::DIAL).ok()?;
    if let Some(t) = tcp_of(&mut ws) {
        let _ = t.set_read_timeout(Some(Duration::from_secs(2)));
    }
    let lines = [
        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_string(),
        format!("PASS oauth:{token}"),
        format!("NICK {login}"),
    ];
    for l in lines {
        ws.send(Message::text(l)).ok()?;
    }
    let end = Instant::now() + WAIT;
    let mut got = None;
    while got.is_none() && Instant::now() < end {
        match ws.read() {
            Ok(Message::Text(t)) => got = t.split("\r\n").find_map(hello_sets).map(str::to_string),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    let _ = ws.close(None);
    got
}

/// the emotes of these sets; None = an ask went unanswered.
pub(crate) fn read(token: &str, client_id: &str, sets: &[String]) -> Option<Vec<Emote>> {
    let mut got = Vec::new();
    for chunk in sets.chunks(PER_ASK) {
        let mut req = agent()
            .get(SETS)
            .header("Authorization", &format!("Bearer {token}"))
            .header("Client-Id", client_id);
        for id in chunk {
            req = req.query("emote_set_id", id);
        }
        let mut r = req.call().ok()?;
        if r.status().as_u16() != 200 {
            return None;
        }
        let v: Value = r
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_json()
            .ok()?;
        got.push(yours(&v));
    }
    Some(joined(got))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_sets_come_from_the_login_hello_and_no_other_line() {
        let gus = "@badge-info=;color=#FF0000;display-name=mellen;emote-sets=0,33,19194;user-id=7;user-type= :tmi.twitch.tv GLOBALUSERSTATE";
        assert_eq!(hello_sets(gus), Some("0,33,19194"));
        let other = "@emote-sets=0,1;mod=0 :tmi.twitch.tv USERSTATE #xqc";
        assert_eq!(hello_sets(other), None);
        assert_eq!(
            hello_sets(":tmi.twitch.tv 001 mellen :Welcome, GLHF!"),
            None
        );
        let spoof = "@emote-sets=666 :amy!amy@amy.tmi.twitch.tv PRIVMSG #xqc :GLOBALUSERSTATE";
        assert_eq!(
            hello_sets(spoof),
            None,
            "a chat line saying the word is no hello"
        );
    }

    #[test]
    fn set_ids_are_checked_sorted_and_capped() {
        assert_eq!(ids("33,0,bad id,,../x,a1b2-c3,33"), ["0", "33", "a1b2-c3"]);
        let many: Vec<String> = (0..999).map(|i| i.to_string()).collect();
        assert_eq!(ids(&many.join(",")).len(), MAX_SETS);
    }

    // nl_kripp's krippBird is yours; twitch's globals stay globals; a row with a bad id is dropped
    #[test]
    fn a_set_answer_is_your_emotes_with_twitchs_own_picture() {
        let v = json!({"data": [
            {"id": "29174", "name": "krippBird", "emote_type": "subscriptions", "emote_set_id": "19194"},
            {"id": "25", "name": "Kappa", "emote_type": "globals", "emote_set_id": "0"},
            {"id": "../x", "name": "Evil", "emote_type": "subscriptions"}
        ]});
        let got = yours(&v);
        let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["krippBird"]);
        assert!(
            got[0].url.contains("/emoticons/v2/29174/"),
            "{}",
            got[0].url
        );
    }
}
