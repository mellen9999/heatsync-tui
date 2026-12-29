//! what a room's scrollback knows of its lines that the archive rows the tab opens with do not carry: a
//! chatter's first message in the room, a highlighted message, a `/me`. twitch tagged them on the wire
//! (`first-msg=1`, `msg-id=highlighted-message`, the CTCP `ACTION` wrapper), and the recent-lines answer
//! (`http::recent_lines`, the one request the extension and the desktop app open with) keeps all three. they
//! are read from that one answer and matched by message id, so a history line draws as the live one did.

use heatsync_core::Message;
use serde_json::Value;
use std::collections::HashSet;

/// the message ids of a recent-lines answer, by what twitch said of each line.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Flags {
    pub(crate) first: HashSet<String>,
    pub(crate) highlight: HashSet<String>,
    pub(crate) action: HashSet<String>,
}

/// read `{"messages": ["@tags :nick!... PRIVMSG #room :words"]}`. hostile input: lines and tags are cut, the
/// count is capped, an id is a short plain token or the line is passed over.
pub(crate) fn read(body: &Value) -> Flags {
    let mut out = Flags::default();
    let Some(lines) = body.get("messages").and_then(Value::as_array) else {
        return out;
    };
    for line in lines.iter().take(1000).filter_map(Value::as_str) {
        let Some((tags, tail)) = line.strip_prefix('@').and_then(|l| l.split_once(' ')) else {
            continue;
        };
        if tags.len() > 4096 {
            continue;
        }
        let (mut first, mut highlight, mut id) = (false, false, None);
        for t in tags.split(';') {
            match t.split_once('=') {
                Some(("first-msg", "1")) => first = true,
                Some(("msg-id", "highlighted-message")) => highlight = true,
                Some(("id", v)) if !v.is_empty() && v.len() <= 128 => id = Some(v),
                _ => {}
            }
        }
        let Some(id) = id else { continue };
        // the words follow the room: `:nick!nick@nick.tmi.twitch.tv PRIVMSG #room :words`
        let action = tail
            .split_once(" PRIVMSG ")
            .and_then(|(_, rest)| rest.split_once(" :"))
            .is_some_and(|(_, words)| words.starts_with("\u{1}ACTION"));
        for (on, set) in [
            (first, &mut out.first),
            (highlight, &mut out.highlight),
            (action, &mut out.action),
        ] {
            if on {
                set.insert(id.to_string());
            }
        }
    }
    out
}

/// flag the history lines whose id twitch flagged.
pub(crate) fn mark(msgs: &mut [Message], f: &Flags) {
    if *f == Flags::default() {
        return;
    }
    for m in msgs {
        let Some(id) = m.id.as_deref() else { continue };
        m.extra.first |= f.first.contains(id);
        m.extra.highlight |= f.highlight.contains(id);
        m.extra.action |= f.action.contains(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(tags: &str, words: &str) -> String {
        format!("@{tags} :kevin00n!kevin00n@kevin00n.tmi.twitch.tv PRIVMSG #dellor :{words}")
    }

    #[test]
    fn each_flag_is_read_by_the_lines_id_and_nothing_else_is() {
        let body = json!({"messages": [
            line("badge-info;first-msg=1;user-id=7;id=b6c4;mod=0", "It been a min"),
            line("first-msg=0;id=plain", "hi"),
            line("id=none", "hi"),
            line("first-msg=1", "no id"),
            line("first-msg=10;id=ten", "hi"),
            line("msg-id=highlighted-message;id=hl", "look at me"),
            line("msg-id=sub;id=other", "hi"),
            line("id=act", "\u{1}ACTION waves\u{1}"),
            line("id=said", "words with ACTION in them and \u{1}ACTION"),
            "PING :tmi.twitch.tv",
        ]});
        let f = read(&body);
        let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        assert_eq!(f.first, set(&["b6c4"]));
        assert_eq!(f.highlight, set(&["hl"]));
        assert_eq!(f.action, set(&["act"]));
        assert_eq!(read(&json!({})), Flags::default());
        assert_eq!(read(&json!({"messages": "no"})), Flags::default());
    }

    #[test]
    fn history_lines_take_each_flag_by_id_and_no_other() {
        let said = |id: &str| {
            let mut m =
                crate::sendmark::stand_in(heatsync_core::Platform::Twitch, "dellor", "u", "hi", 1);
            m.id = Some(id.into());
            m
        };
        let mut rows = vec![said("a"), said("b"), said("c")];
        let set = |id: &str| [id.to_string()].into();
        mark(
            &mut rows,
            &Flags {
                first: set("b"),
                highlight: set("c"),
                action: set("b"),
            },
        );
        let got: Vec<_> = rows
            .iter()
            .map(|m| (m.extra.first, m.extra.highlight, m.extra.action))
            .collect();
        assert_eq!(
            got,
            [
                (false, false, false),
                (true, false, true),
                (false, true, false)
            ]
        );
    }
}
