//! a room's scrollback knows which lines were a chatter's first in the room. the archive rows the tab opens
//! with carry no such flag, so the rows twitch tagged `first-msg=1` are read from the recent-lines answer
//! (`http::recent_lines`, the one request the extension and the desktop app open with) and matched by message
//! id: a history line wears its purple fill and label as the live one did.

use heatsync_core::Message;
use serde_json::Value;
use std::collections::HashSet;

/// the message ids of the lines in a recent-lines answer (`{"messages": ["@tags :nick!... PRIVMSG #room :words"]}`)
/// whose tags say `first-msg=1`.
pub(crate) fn ids(body: &Value) -> HashSet<String> {
    let Some(lines) = body.get("messages").and_then(Value::as_array) else {
        return HashSet::new();
    };
    lines
        .iter()
        .take(1000)
        .filter_map(Value::as_str)
        .filter_map(|l| l.strip_prefix('@')?.split(' ').next())
        .filter(|tags| tags.len() <= 4096)
        .filter_map(|tags| {
            let (mut first, mut id) = (false, None);
            for t in tags.split(';') {
                match t.split_once('=') {
                    Some(("first-msg", "1")) => first = true,
                    Some(("id", v)) if !v.is_empty() && v.len() <= 128 => id = Some(v),
                    _ => {}
                }
            }
            id.filter(|_| first).map(str::to_string)
        })
        .collect()
}

/// flag the history lines whose id is one of `firsts`.
pub(crate) fn mark(msgs: &mut [Message], firsts: &HashSet<String>) {
    if firsts.is_empty() {
        return;
    }
    for m in msgs {
        if m.id.as_deref().is_some_and(|i| firsts.contains(i)) {
            m.extra.first = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(tags: &str) -> String {
        format!("@{tags} :kevin00n!kevin00n@kevin00n.tmi.twitch.tv PRIVMSG #dellor :It been a min")
    }

    #[test]
    fn only_a_line_tagged_first_msg_one_is_read_and_by_its_id() {
        let body = json!({"messages": [
            line("badge-info;first-msg=1;user-id=7;id=b6c4;mod=0"),
            line("first-msg=0;id=plain"),
            line("id=none"),
            line("first-msg=1"),
            line("first-msg=10;id=ten"),
            "PING :tmi.twitch.tv",
        ]});
        let got = ids(&body);
        assert_eq!(got.len(), 1);
        assert!(got.contains("b6c4"));
        assert!(ids(&json!({})).is_empty());
        assert!(ids(&json!({"messages": "no"})).is_empty());
    }

    #[test]
    fn history_lines_take_the_flag_by_id_and_no_other() {
        let said = |id: &str| {
            let mut m =
                crate::sendmark::stand_in(heatsync_core::Platform::Twitch, "dellor", "u", "hi", 1);
            m.id = Some(id.into());
            m
        };
        let mut rows = vec![said("a"), said("b")];
        mark(&mut rows, &["b".to_string()].into());
        assert!(!rows[0].extra.first && rows[1].extra.first);
    }
}
