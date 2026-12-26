//! a youtube video's still: which video a chat link names, and where its picture is. the same rule
//! the desktop app and the browser extension use, so one link shows one picture on every client. the
//! link is a stranger's text: only a watch, youtu.be, shorts or live link of youtube itself counts, and
//! only an id of exactly 11 url-safe characters, so nothing else can ever be put in the picture's address.

/// the video id a youtube link names: `youtube.com/watch?v=<id>`, `youtu.be/<id>`, `/shorts/<id>` or
/// `/live/<id>` (https or http, with or without `www.` / `m.`), else `None`. the id is borrowed from `url`.
pub fn video_id(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let host = host.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host);
    let tail = tail.split('#').next().unwrap_or("");
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let id = match host {
        "youtu.be" => path.strip_prefix('/')?,
        "youtube.com" if path == "/watch" => {
            query.split('&').find_map(|kv| kv.strip_prefix("v="))?
        }
        "youtube.com" => ["/shorts/", "/live/"]
            .iter()
            .find_map(|p| path.strip_prefix(p))?,
        _ => return None,
    };
    // the id is the whole segment: a path that goes on (`/shorts/<id>/x`) names something else
    let id = id.strip_suffix('/').unwrap_or(id);
    valid_id(id).then_some(id)
}

/// is this a youtube video id: 11 of `[A-Za-z0-9_-]`.
pub fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// the 320x180 still youtube keeps for a video (what the desktop app shows), for a valid id.
pub fn still_url(id: &str) -> Option<String> {
    valid_id(id).then(|| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "dQw4w9WgXcQ";

    #[test]
    fn the_four_link_shapes_name_their_video() {
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?v=dQw4w9WgXcQ&t=30s",
            "https://www.youtube.com/watch?list=PL1&v=dQw4w9WgXcQ",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ#t=5",
            "http://youtu.be/dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?t=5",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ?feature=share",
            "https://YouTube.com/live/dQw4w9WgXcQ/",
        ] {
            assert_eq!(video_id(u), Some(ID), "{u}");
        }
    }

    #[test]
    fn anything_else_names_no_video() {
        for u in [
            "",
            "dQw4w9WgXcQ",
            "youtube.com/watch?v=dQw4w9WgXcQ",
            "ftp://youtu.be/dQw4w9WgXcQ",
            "https://youtube.com/embed/dQw4w9WgXcQ",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQx",
            "https://www.youtube.com/watch?v=dQw4w9WgXc!",
            "https://www.youtube.com/watch?x=v=dQw4w9WgXcQ",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ/extra",
            "https://www.youtube.com/channel/UCl9i0hDNBdZMxxxxxxxxxx",
            "https://www.youtube.com/playlist?list=PLl9i0hDNBdZMxx",
            "https://notyoutube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com.evil.example/watch?v=dQw4w9WgXcQ",
            "https://evil.example/youtu.be/dQw4w9WgXcQ",
            "https://youtu.be/",
            "https://youtu.be/dQw4w9WgXcQ/../../x",
        ] {
            assert_eq!(video_id(u), None, "{u:?}");
        }
    }

    #[test]
    fn an_id_is_eleven_url_safe_characters_and_nothing_goes_into_the_address_unchecked() {
        assert!(valid_id("a_B-9zZ0aaa"));
        for bad in [
            "",
            "abc",
            "dQw4w9WgXcQx",
            "dQw4w9WgXc ",
            "dQw4w9WgXc/",
            "dQw4w9WgXc%",
            "dQw4w9WgXcé",
        ] {
            assert!(!valid_id(bad), "{bad:?}");
            assert_eq!(still_url(bad), None);
        }
        assert_eq!(
            still_url(ID).as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg"),
            "the one the desktop app shows"
        );
    }
}
