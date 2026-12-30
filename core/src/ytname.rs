//! what a youtube tab is called. three kinds, told apart by the name alone:
//! a live video id (11 of `[A-Za-z0-9_-]`, dies with the stream), a channel handle
//! (`@name`, the channel itself: it goes live again by itself) and a channel id
//! (`UC` + 22). a tab named by handle or channel id keeps that name for good; the
//! video it is showing right now is learned from the server (`youtube:status`).
//!
//! the one ambiguous shape is a bare 11-character word (`examplename` is one). a real
//! video id is random base64: all but about 1 in 500 carry a capital, a `-` or a `_`. so
//! a bare 11-character word is a video id when it has one of those, and a handle when it
//! is plain lowercase letters and digits (the way nearly every handle is written): it gets
//! its `@`. a bare word of any other length is a handle too. an account's youtube value is
//! always a handle, whatever its shape (`account_name`). a handle that does carry a
//! capital and is exactly 11 long is spelled with its `@`.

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

/// where a youtube logo links for a video: `None` when the id is not a video id's shape. built from nothing but that
/// id.
pub fn watch_url(id: &str) -> Option<String> {
    video_id(id).then(|| format!("https://www.youtube.com/watch?v={id}"))
}

/// where a tab's youtube logo links when no video is known: the channel's page, by its `UC` id or its handle
/// (3 to 30 of `A-Za-z0-9_-.`), or, for a tab named by a video id, that video. built from nothing but the name.
pub fn page_url(name: &str) -> Option<String> {
    match kind(name) {
        Kind::Channel => Some(format!("https://www.youtube.com/channel/{name}")),
        Kind::Video => watch_url(name),
        Kind::Handle => {
            let h = name.strip_prefix('@').unwrap_or(name);
            ((3..=30).contains(&h.len())
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
            .then(|| format!("https://www.youtube.com/@{h}"))
        }
    }
}

/// where a youtube logo links: the first that passes its shape of the line's own video, the tab's live video, the
/// line's own channel, the tab's channel. a line of another youtube channel than the tab's never takes the tab's
/// video. `None` = no video and no channel: the letter stays.
pub fn link(own_video: &str, tab_video: &str, own_chan: &str, tab_chan: &str) -> Option<String> {
    let same = own_chan.is_empty() || own_chan.eq_ignore_ascii_case(tab_chan);
    watch_url(own_video)
        .or_else(|| watch_url(if same { tab_video } else { "" }))
        .or_else(|| page_url(own_chan))
        .or_else(|| page_url(tab_chan))
}

/// a youtube channel id: `UC` + 22. case matters.
pub fn channel_id(s: &str) -> bool {
    s.len() == 24
        && s.starts_with("UC")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 11 plain lowercase letters and digits: how a handle is written, not how a video id looks.
fn handle_shaped(s: &str) -> bool {
    video_id(s)
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// a bare word that is a real video id: id-shaped, and not handle-shaped.
fn bare_video(s: &str) -> bool {
    video_id(s) && !handle_shaped(s)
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
    if bare_video(t) || channel_id(t) {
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

/// the tab name for a youtube value the account holds. the account keeps a handle as a bare
/// name (the site wraps it as `youtube.com/@name/live`), so anything that is not a url or a
/// `UC` channel id is a handle, even 11 characters of it: `examplename` is a channel, not a video.
pub fn account_name(v: &str) -> String {
    let v = v.trim();
    if v.starts_with('@') || channel_id(v) || v.contains('/') {
        v.to_string()
    } else {
        format!("@{v}")
    }
}

/// which kind of tab this name is.
pub fn kind(name: &str) -> Kind {
    if name.starts_with('@') {
        Kind::Handle
    } else if channel_id(name) {
        Kind::Channel
    } else if handle_shaped(name) {
        // a tab opened by an older build, or any path that did not go through `name`
        Kind::Handle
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
        Kind::Handle => {
            let at = if name.starts_with('@') {
                name.to_string()
            } else {
                format!("@{name}")
            };
            (
                format!("https://www.youtube.com/{at}/live"),
                at.to_ascii_lowercase(),
            )
        }
        Kind::Channel => (
            format!("https://www.youtube.com/channel/{name}/live"),
            name.to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    const UC: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";

    // a channel page is youtube content: the logo links the line's video, the tab's, then the channel's page
    #[test]
    fn a_logo_links_the_video_then_the_tabs_video_then_the_channel() {
        let watch = |v: &str| Some(format!("https://www.youtube.com/watch?v={v}"));
        assert_eq!(
            link("dQw4w9WgXcQ", "aaaaaaaaaaa", UC, UC),
            watch("dQw4w9WgXcQ")
        );
        assert_eq!(link("", "aaaaaaaaaaa", UC, UC), watch("aaaaaaaaaaa"));
        assert_eq!(link("", "aaaaaaaaaaa", "", UC), watch("aaaaaaaaaaa"));
        // another channel's line never takes this tab's video
        assert_eq!(
            link("", "aaaaaaaaaaa", "@other.one", UC),
            Some("https://www.youtube.com/@other.one".into())
        );
        assert_eq!(
            link("", "", UC, ""),
            Some(format!("https://www.youtube.com/channel/{UC}"))
        );
        assert_eq!(
            link("", "", "", "@theburntpeanut"),
            Some("https://www.youtube.com/@theburntpeanut".into())
        );
        // a tab named by a video is that video
        assert_eq!(link("", "", "", "dQw4w9WgXcQ"), watch("dQw4w9WgXcQ"));
        // nothing, or ids of no shape: the letter stays
        for bad in [
            ("", "", "", ""),
            ("x", "short", "not a key!", "@a"),
            ("", "", "x_7", ""),
        ] {
            assert_eq!(link(bad.0, bad.1, bad.2, bad.3), None, "{bad:?}");
        }
    }

    use super::*;

    #[test]
    fn a_name_is_a_video_id_a_handle_or_a_channel_id() {
        let uc = "UCabcdefghijklmnopqrstuv";
        for (typed, want) in [
            ("4tDC0sKhTnA", Some("4tDC0sKhTnA")),
            ("@me_own", Some("@me_own")),
            ("me_own", Some("@me_own")),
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
            ("https://www.youtube.com/@me_own/live", Some("@me_own")),
            ("https://youtube.com/@me_own", Some("@me_own")),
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
    fn an_at_makes_any_eleven_character_word_a_handle() {
        assert_eq!(name("@abcdefghijk").as_deref(), Some("@abcdefghijk"));
        assert_eq!(kind("@abcdefghijk"), Kind::Handle);
        assert_eq!(name("@dQw4w9WgXcQ").as_deref(), Some("@dQw4w9WgXcQ"));
        assert_eq!(kind("@dQw4w9WgXcQ"), Kind::Handle);
        assert_eq!(kind("UCabcdefghijklmnopqrstuv"), Kind::Channel);
    }

    #[test]
    fn a_bare_lowercase_eleven_character_word_is_a_handle_and_a_real_video_id_stays_one() {
        // the shape of a video id, the spelling of a handle
        for typed in ["examplename", "abcow123456"] {
            assert_eq!(
                name(typed).as_deref(),
                Some(format!("@{typed}").as_str()),
                "{typed}"
            );
            assert_eq!(kind(typed), Kind::Handle, "{typed}");
            assert_eq!(kind(&format!("@{typed}")), Kind::Handle);
        }
        assert_eq!(
            subscribe("examplename"),
            (
                "https://www.youtube.com/@examplename/live".into(),
                "@examplename".into()
            )
        );
        assert_eq!(
            subscribe("@examplename"),
            subscribe("examplename"),
            "bare or with its at, one channel"
        );
        // real ids: a capital, a dash or an underscore says video
        for id in ["dQw4w9WgXcQ", "4tDC0sKhTnA", "abc-defghij", "abcdefgh_ij"] {
            assert_eq!(name(id).as_deref(), Some(id), "{id}");
            assert_eq!(kind(id), Kind::Video, "{id}");
            assert_eq!(
                subscribe(id),
                (format!("https://www.youtube.com/watch?v={id}"), id.into())
            );
        }
        // a video link is a video even when its id reads as a word
        assert_eq!(
            name("https://youtu.be/dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(kind("@examplename"), Kind::Handle);
        assert_eq!(kind("UCabcdefghijklmnopqrstuv"), Kind::Channel);
    }

    #[test]
    fn what_the_account_holds_is_a_handle_unless_it_is_a_url_or_a_channel_id() {
        let uc = "UCabcdefghijklmnopqrstuv";
        for (held, want) in [
            ("examplename", "@examplename"),
            ("@examplename", "@examplename"),
            ("me_own", "@me_own"),
            ("dQw4w9WgXcQ", "@dQw4w9WgXcQ"),
            (uc, uc),
            (
                "https://www.youtube.com/@x/live",
                "https://www.youtube.com/@x/live",
            ),
        ] {
            assert_eq!(account_name(held), want, "{held}");
        }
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
            subscribe("@Me_own"),
            (
                "https://www.youtube.com/@Me_own/live".into(),
                "@me_own".into()
            )
        );
        let uc = "UCabcdefghijklmnopqrstuv";
        assert_eq!(subscribe(uc).1, uc);
        assert!(subscribe(uc).0.ends_with(&format!("/channel/{uc}/live")));
    }
}
