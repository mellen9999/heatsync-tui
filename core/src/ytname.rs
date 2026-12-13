//! what a youtube tab is called. three kinds, told apart by the name alone:
//! a live video id (11 of `[A-Za-z0-9_-]`, dies with the stream), a channel handle
//! (`@name`, the channel itself: it goes live again by itself) and a channel id
//! (`UC` + 22). a tab named by handle or channel id keeps that name for good; the
//! video it is showing right now is learned from the server (`youtube:status`).
//!
//! the one ambiguous shape is a bare 11-character word. it stays a video id, so every
//! config written before handles existed keeps working; a handle is always spelled
//! with its `@` (a bare handle of any other length is taken as one and gets the `@`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Handle,
    Channel,
}

const VIDEO_LEN: usize = 11;
const MAX_HANDLE: usize = 100;

/// a youtube video id: 11 of `A-Za-z0-9_-`.
pub fn video_id(s: &str) -> bool {
    s.len() == VIDEO_LEN
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// a youtube channel id: `UC` + 22. case matters.
pub fn channel_id(s: &str) -> bool {
    s.len() == 24
        && s.starts_with("UC")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn handle_body(s: &str) -> bool {
    (1..=MAX_HANDLE).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

/// the word up to the first character that cannot be part of a name.
fn head(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || "_-.".contains(c)))
        .unwrap_or(s.len());
    &s[..end]
}

/// the tab name for whatever was typed, pasted, or saved: a video id, `@handle`, or a
/// `UC` channel id. urls are read for what they point at. `None` = not a youtube name.
pub fn name(tok: &str) -> Option<String> {
    let t = tok.trim();
    if t.contains("youtube.com") || t.contains("youtu.be") {
        return from_url(t);
    }
    if let Some(h) = t.strip_prefix('@') {
        return handle_body(h).then(|| format!("@{h}"));
    }
    if video_id(t) || channel_id(t) {
        return Some(t.to_string());
    }
    handle_body(t).then(|| format!("@{t}"))
}

fn from_url(t: &str) -> Option<String> {
    for key in ["v=", "youtu.be/", "/live/", "/embed/", "/shorts/"] {
        if let Some((_, rest)) = t.split_once(key) {
            let id = head(rest);
            return video_id(id).then(|| id.to_string());
        }
    }
    if let Some((_, rest)) = t.split_once("/channel/") {
        let id = head(rest);
        return channel_id(id).then(|| id.to_string());
    }
    let (_, rest) = t.split_once("/@")?;
    let h = head(rest);
    handle_body(h).then(|| format!("@{h}"))
}

/// which kind of tab this name is.
pub fn kind(name: &str) -> Kind {
    if name.starts_with('@') {
        Kind::Handle
    } else if channel_id(name) {
        Kind::Channel
    } else {
        Kind::Video
    }
}

/// the page the server resolves to the stream that is live now, and the key its frames
/// name back. a video id has no page to resolve: it is the stream.
pub fn subscribe(name: &str) -> (String, String) {
    match kind(name) {
        Kind::Video => (
            format!("https://www.youtube.com/watch?v={name}"),
            name.to_string(),
        ),
        Kind::Handle => (
            format!("https://www.youtube.com/{name}/live"),
            name.to_ascii_lowercase(),
        ),
        Kind::Channel => (
            format!("https://www.youtube.com/channel/{name}/live"),
            name.to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_video_id_a_handle_or_a_channel_id() {
        let uc = "UCabcdefghijklmnopqrstuv";
        for (typed, want) in [
            ("4tDC0sKhTnA", Some("4tDC0sKhTnA")),
            ("@mellen", Some("@mellen")),
            ("mellen", Some("@mellen")),
            ("@Some.One-1", Some("@Some.One-1")),
            (uc, Some(uc)),
            (
                "https://www.youtube.com/watch?v=4tDC0sKhTnA&t=3",
                Some("4tDC0sKhTnA"),
            ),
            ("https://youtu.be/4tDC0sKhTnA", Some("4tDC0sKhTnA")),
            (
                "https://www.youtube.com/live/4tDC0sKhTnA",
                Some("4tDC0sKhTnA"),
            ),
            ("https://www.youtube.com/@mellen/live", Some("@mellen")),
            ("https://youtube.com/@mellen", Some("@mellen")),
            (
                "https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv/live",
                Some(uc),
            ),
            ("", None),
            ("@", None),
            ("a b", None),
            ("https://www.youtube.com/", None),
            ("https://www.youtube.com/watch?v=short", None),
        ] {
            assert_eq!(name(typed).as_deref(), want, "{typed}");
        }
    }

    #[test]
    fn a_bare_eleven_character_word_stays_a_video_id_and_an_at_makes_it_a_handle() {
        assert_eq!(name("abcdefghijk").as_deref(), Some("abcdefghijk"));
        assert_eq!(kind("abcdefghijk"), Kind::Video);
        assert_eq!(name("@abcdefghijk").as_deref(), Some("@abcdefghijk"));
        assert_eq!(kind("@abcdefghijk"), Kind::Handle);
        assert_eq!(kind("UCabcdefghijklmnopqrstuv"), Kind::Channel);
    }

    #[test]
    fn subscribing_names_the_page_and_the_key_the_frames_come_back_under() {
        assert_eq!(
            subscribe("4tDC0sKhTnA"),
            (
                "https://www.youtube.com/watch?v=4tDC0sKhTnA".into(),
                "4tDC0sKhTnA".into()
            )
        );
        assert_eq!(
            subscribe("@Mellen"),
            (
                "https://www.youtube.com/@Mellen/live".into(),
                "@mellen".into()
            )
        );
        let uc = "UCabcdefghijklmnopqrstuv";
        assert_eq!(subscribe(uc).1, uc);
        assert!(subscribe(uc).0.ends_with(&format!("/channel/{uc}/live")));
    }
}
