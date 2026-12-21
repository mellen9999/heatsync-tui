//! a heatsync chat-log link, read the way the site and the extension read it: `heatsync.org/search/logs/<platform>/<channel>/<day>?m=<id>`
//! (or the older `/logs/…`) is one archived chat line, and `GET /api/archive/message/<platform>/<channel>?id=<id>` answers with it, no login
//! needed. the day in the link only says which log page a click lands on; the line is found by platform, channel and id. this is the
//! link's reading and the answer's reading, nothing waits on a network here.

use serde_json::Value;

/// the platforms the archive keeps: a link for any other has no line to find.
const PLATFORMS: [&str; 3] = ["twitch", "kick", "youtube"];
/// the longest channel and id the route takes.
const MAX_CHANNEL: usize = 50;
const MAX_ID: usize = 128;

/// the one archived line a link points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub platform: &'static str,
    pub channel: String,
    pub id: String,
}

impl Ref {
    /// `GET`: the line. only characters that need no escaping got this far (see [`parse`]).
    pub fn path(&self) -> String {
        format!(
            "/api/archive/message/{}/{}?id={}",
            self.platform, self.channel, self.id
        )
    }
}

fn host_ok(host: &str) -> bool {
    // letters, digits, dots and hyphens only: a backslash, an `@` or a port could make another host of it
    host.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && (host == "heatsync.org" || host.ends_with(".heatsync.org"))
}

/// the line an https link of heatsync's own points at; `None` for any other link, and for a name or id
/// that is not plain (a percent-escape, a slash, an odd character): such a link is a link, not a line.
pub fn parse(url: &str) -> Option<Ref> {
    // a full stop or a question mark behind a pasted link is the sentence's (the extension cuts them the same way)
    let url = url.trim_end_matches(['.', ',', ';', '!', '?']);
    let rest = url.strip_prefix("https://")?;
    let (host, rest) = rest.split_once('/')?;
    if !host_ok(&host.to_ascii_lowercase()) {
        return None;
    }
    let rest = rest.split('#').next()?;
    let (path, query) = rest.split_once('?')?;
    let seg: Vec<&str> = path.split('/').collect();
    let base = match seg.as_slice() {
        ["search", "logs", ..] => 2,
        ["logs", ..] => 1,
        _ => return None,
    };
    // platform, channel and day
    let [platform, channel, _day, ..] = seg.get(base..)? else {
        return None;
    };
    let platform = PLATFORMS
        .into_iter()
        .find(|p| p.eq_ignore_ascii_case(platform))?;
    let channel = channel.to_ascii_lowercase();
    let plain = |s: &str, max: usize, extra: &[u8]| {
        !s.is_empty()
            && s.len() <= max
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || extra.contains(&b))
    };
    let id = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("m="))
        .filter(|id| plain(id, MAX_ID, b""))?;
    plain(&channel, MAX_CHANNEL, b".@").then(|| Ref {
        platform,
        channel,
        id: id.to_string(),
    })
}

/// the answer as the two halves of a dim row: `name: the words` and `#channel · day`. the words are a
/// stranger's, so they come cleaned and cut to `max` characters. `None` when the line has no words.
pub fn row(v: &Value, max: usize) -> Option<(String, String)> {
    let m = v.get("message")?;
    let text = |k: &str| {
        m.get(k)
            .and_then(Value::as_str)
            .map(|t| {
                crate::sanitize::clean(t)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|t| !t.is_empty())
    };
    let words = text("message")?;
    let who = text("display_name").or_else(|| text("username"))?;
    let day: String = text("timestamp")
        .map(|t| t.chars().take(10).collect::<String>())
        .filter(|d| d.len() == 10 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        .unwrap_or_default();
    let chan = text("channel").unwrap_or_default();
    let title: String = format!("{who}: {words}").chars().take(max).collect();
    let place = match (chan.is_empty(), day.is_empty()) {
        (false, false) => format!("#{chan} · {day}"),
        (false, true) => format!("#{chan}"),
        (true, false) => day,
        (true, true) => String::new(),
    };
    Some((title, place))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(p: &'static str, c: &str, id: &str) -> Option<Ref> {
        Some(Ref {
            platform: p,
            channel: c.into(),
            id: id.into(),
        })
    }

    #[test]
    fn a_log_link_is_the_line_it_names_and_the_day_only_picks_the_page() {
        assert_eq!(
            parse("https://heatsync.org/search/logs/twitch/XQC/2026-12-20?m=a1b2-c3"),
            r("twitch", "xqc", "a1b2-c3")
        );
        // the older shape, a www host, another query word in front, a fragment behind
        assert_eq!(
            parse("https://www.heatsync.org/logs/kick/trainwreckstv/2026-12-20?x=1&m=77#top"),
            r("kick", "trainwreckstv", "77")
        );
        // pasted in a sentence
        assert_eq!(
            parse("https://heatsync.org/search/logs/kick/xqc/2026-12-20?m=u-1?!."),
            r("kick", "xqc", "u-1")
        );
        assert_eq!(
            parse("https://heatsync.org/search/logs/youtube/@somebody/2026-12-20?m=ChwKGkNN_x-y"),
            r("youtube", "@somebody", "ChwKGkNN_x-y")
        );
        assert_eq!(
            parse("https://heatsync.org/search/logs/twitch/xqc/2026-12-20/extra?m=9").map(|r| r.id),
            Some("9".into())
        );
    }

    #[test]
    fn what_is_not_one_line_of_the_archive_is_not_asked_about() {
        for no in [
            // no line named, a day page, a short path
            "https://heatsync.org/search/logs/twitch/xqc/2026-12-20",
            "https://heatsync.org/search/logs/twitch/xqc?m=1",
            "https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=",
            // a platform the archive does not keep
            "https://heatsync.org/search/logs/trovo/xqc/2026-12-20?m=1",
            // another page of the site, another site, a lookalike host, a plain-http link
            "https://heatsync.org/feed/xqc/2026-12-20?m=1",
            "https://example.org/search/logs/twitch/xqc/2026-12-20?m=1",
            "https://heatsync.org.evil.example/search/logs/twitch/xqc/2026-12-20?m=1",
            "https://evil.example\\@heatsync.org/search/logs/twitch/xqc/2026-12-20?m=1",
            "https://heatsync.org:8443/search/logs/twitch/xqc/2026-12-20?m=1",
            "http://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=1",
            // an escape, a slash or a space in the id or the channel: never put into a path
            "https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=a%2Fb",
            "https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m=a/b",
            "https://heatsync.org/search/logs/twitch/x%71c/2026-12-20?m=1",
        ] {
            assert_eq!(parse(no), None, "{no}");
        }
        let long = format!(
            "https://heatsync.org/search/logs/twitch/xqc/2026-12-20?m={}",
            "a".repeat(MAX_ID + 1)
        );
        assert_eq!(parse(&long), None);
    }

    #[test]
    fn the_route_is_the_archives_own() {
        assert_eq!(
            parse("https://heatsync.org/search/logs/kick/xqc/2026-12-20?m=u-1")
                .unwrap()
                .path(),
            "/api/archive/message/kick/xqc?id=u-1"
        );
    }

    #[test]
    fn the_line_is_who_said_what_and_where_cleaned_and_cut() {
        let v = json!({"message": {
            "platform": "twitch", "channel": "xqc", "username": "bob", "display_name": "Bob",
            "message": "  hello\u{1b}[31m   there \n friend ", "timestamp": "2026-12-20T10:00:00.000Z",
            "message_html": "<b>x</b>"
        }});
        assert_eq!(
            row(&v, 120),
            Some((
                "Bob: hello[31m there friend".into(),
                "#xqc · 2026-12-20".into()
            ))
        );
        assert_eq!(row(&v, 6).unwrap().0, "Bob: h");
        // no display name: the login; no day or channel: what there is; no words or no name: no line
        let bare = json!({"message": {"username": "bob", "message": "hi", "timestamp": "soon"}});
        assert_eq!(row(&bare, 120), Some(("bob: hi".into(), String::new())));
        assert_eq!(
            row(
                &json!({"message": {"username": "bob", "message": " "}}),
                120
            ),
            None
        );
        assert_eq!(row(&json!({"message": {"message": "hi"}}), 120), None);
        assert_eq!(row(&json!({}), 120), None);
    }
}
