//! `HS_TRACE_FOLLOW=1 heatsync-tui`: one line per socket event that decides whether a followed channel's row can
//! reach this device, in `follow-trace.log` beside the config (private, over 256 KiB it starts over): the socket
//! signed in or not (and the names of the fields the server sent, so a worker id would show), a server error, and each
//! `follow:stream:*` frame's type and channel. never a word anyone said, never a token. off unless exactly 1.

use std::io::Write;
use std::sync::OnceLock;

use serde_json::Value;

const MAX: u64 = 256 * 1024;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("HS_TRACE_FOLLOW").is_some_and(|v| v == "1"))
}

/// what one raw frame says about the sign-in and about followed channels; none for any other frame.
fn line(raw: &str) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let ty = v.get("type")?.as_str()?;
    Some(match ty {
        "authenticated" => {
            let fields = v
                .as_object()
                .map(|o| o.keys().map(String::as_str).collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            format!("authenticated yes fields={fields}")
        }
        "authentication_failed" => "authenticated no".into(),
        "error" => {
            let m: String = v
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(60)
                .collect();
            format!("error {}", m.escape_default())
        }
        "follow:stream:online" | "follow:stream:offline" | "follow:stream:update" => {
            let at = |k: &str| {
                v.get(k)
                    .and_then(Value::as_str)
                    .filter(|s| {
                        (1..=64).contains(&s.len())
                            && s.bytes().all(|b| {
                                b.is_ascii_alphanumeric()
                                    || b == b'_'
                                    || b == b'-'
                                    || b == b'@'
                                    || b == b'.'
                            })
                    })
                    .unwrap_or("?")
            };
            format!("{ty} {}/{}", at("platform"), at("channel"))
        }
        _ => return None,
    })
}

/// note a raw frame (call only when [`on`]).
pub(crate) fn frame(raw: &str) {
    if let Some(what) = line(raw) {
        note(&what);
    }
}

/// one line of the trace (call only when [`on`]).
pub(crate) fn note(what: &str) {
    let Some(p) = crate::config::dir().map(|d| d.join("follow-trace.log")) else {
        return;
    };
    let full = std::fs::metadata(&p).is_ok_and(|m| m.len() > MAX);
    let mut o = std::fs::OpenOptions::new();
    o.create(true).write(true);
    if full {
        o.truncate(true);
    } else {
        o.append(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    if let Ok(mut f) = o.open(p) {
        let _ = writeln!(f, "{} {what}", crate::clock::now_ms());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_the_variable_is_exactly_1() {
        assert!(!on());
    }

    #[test]
    fn the_sign_in_and_each_follow_frame_are_named_and_no_words_are_kept() {
        assert_eq!(
            line(r#"{"type":"authenticated","userId":"u1","worker":"w2"}"#).as_deref(),
            Some("authenticated yes fields=type,userId,worker")
        );
        assert_eq!(
            line(r#"{"type":"authentication_failed"}"#).as_deref(),
            Some("authenticated no")
        );
        assert_eq!(
            line(r#"{"type":"error","message":"too many connections"}"#).as_deref(),
            Some("error too many connections")
        );
        let got = line(
            r#"{"type":"follow:stream:update","platform":"kick","channel":"asmon","game":"SECRETGAME","title":"SECRETTITLE"}"#,
        )
        .unwrap();
        assert_eq!(got, "follow:stream:update kick/asmon");
        assert!(
            line(r#"{"type":"follow:stream:online","platform":"twitch","channel":"a b"}"#)
                .unwrap()
                .ends_with("twitch/?")
        );
        assert!(line(r#"{"type":"chat:message","text":"hi"}"#).is_none());
        assert!(line("not json").is_none());
    }

    /// run with HS_TRACE_FOLLOW=1: a sign-in frame lands in the file, in the private config folder
    #[test]
    fn with_the_variable_set_a_frame_is_written_to_the_file() {
        if !on() {
            return;
        }
        frame(r#"{"type":"authenticated","userId":"u"}"#);
        let p = crate::config::dir().unwrap().join("follow-trace.log");
        let text = std::fs::read_to_string(p).unwrap();
        assert!(
            text.contains("authenticated yes fields=type,userId"),
            "{text}"
        );
    }
}
