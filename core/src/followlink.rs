//! where a person follows or subscribes to a streamer: the streamer's own page on the platform.
//! "follow on twitch", "follow on kick", "subscribe on youtube" are links, never an api call: the
//! person does the following there themselves, nothing is sent to heatsync and no permission is asked.
//! every address is built here from a name that passed its platform's own rule, never from the text
//! a server or a chatter sent; a name that fails is no link at all.

use crate::i18n::tr;
use crate::Platform;

/// a twitch login: 1-25 of a-z 0-9 _ (a name in any case, the page is lowercase).
fn twitch(s: &str) -> bool {
    (1..=25).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// a kick slug: 1-60 of a-z 0-9 _ -, starting with a letter or digit.
fn kick(s: &str) -> bool {
    (1..=60).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !s.starts_with(['_', '-'])
}

/// a youtube channel id: `UC` and 22 of a-z A-Z 0-9 _ - (case matters, never lowercased).
fn yt_id(s: &str) -> bool {
    s.len() == 24
        && s.starts_with("UC")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// a youtube handle without its `@`: 3-30 of a-z A-Z 0-9 _ . -
fn yt_handle(s: &str) -> bool {
    (3..=30).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// the streamer's own page: `name` is their login (twitch), slug (kick), or channel id / handle (youtube).
pub fn page(platform: Platform, name: &str) -> Option<String> {
    let name = name.trim();
    match platform {
        Platform::Twitch if twitch(name) => Some(format!(
            "https://www.twitch.tv/{}",
            name.to_ascii_lowercase()
        )),
        Platform::Kick if kick(name) => {
            Some(format!("https://kick.com/{}", name.to_ascii_lowercase()))
        }
        Platform::Youtube if yt_id(name) => Some(format!("https://www.youtube.com/channel/{name}")),
        Platform::Youtube => {
            let bare = name.strip_prefix('@').unwrap_or(name);
            yt_handle(bare).then(|| format!("https://www.youtube.com/@{bare}"))
        }
        _ => None,
    }
}

/// the link's words: "follow on twitch", "follow on kick", "subscribe on youtube".
pub fn label(platform: Platform) -> &'static str {
    match platform {
        Platform::Twitch => tr("card.follow_twitch"),
        Platform::Kick => tr("card.follow_kick"),
        Platform::Youtube => tr("card.subscribe_youtube"),
    }
}

/// the link as a line of words with its address in them (`follow on kick: https://kick.com/x`):
/// the address stays on screen for a terminal that makes nothing of a hyperlink, and is the same
/// text the hyperlink points at.
pub fn words(platform: Platform, name: &str) -> Option<String> {
    Some(format!("{}: {}", label(platform), page(platform, name)?))
}

/// the words of a followers-only refusal in a room: twitch and kick only (youtube has no such room).
pub fn refusal_words(platform: Platform, room: &str) -> Option<String> {
    match platform {
        Platform::Youtube => None,
        p => words(p, room),
    }
}

/// a followers-only refusal's line with the way to follow after it: `{said} · follow on kick: https://kick.com/x`.
/// the line as it was when the room is not one with a page (a name that fails its platform's rule).
pub fn with_follow(said: &str, platform: Platform, room: &str) -> String {
    match refusal_words(platform, room) {
        Some(w) => format!("{said} · {w}"),
        None => said.to_string(),
    }
}

/// is this exactly one of the pages [`page`] writes? a hyperlink may point only at such an address, and
/// only when the words on screen are the whole of it: a name cut short by a wrap is another channel's page.
pub fn is_page(url: &str) -> bool {
    let name_of = |prefix: &str| url.strip_prefix(prefix);
    let made = if let Some(n) = name_of("https://www.twitch.tv/") {
        page(Platform::Twitch, n)
    } else if let Some(n) = name_of("https://kick.com/") {
        page(Platform::Kick, n)
    } else if let Some(n) = name_of("https://www.youtube.com/channel/") {
        page(Platform::Youtube, n)
    } else if let Some(n) = name_of("https://www.youtube.com/@") {
        page(Platform::Youtube, &format!("@{n}"))
    } else {
        None
    };
    made.as_deref() == Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_this_module_wrote_counts_as_one() {
        for url in [
            "https://www.twitch.tv/zq_7",
            "https://kick.com/zq-7",
            "https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv",
            "https://www.youtube.com/@zq7",
        ] {
            assert!(is_page(url), "{url}");
        }
        for url in [
            "https://www.twitch.tv/ZQ7",
            "https://www.twitch.tv/zq7/videos",
            "https://www.twitch.tv/",
            "https://twitch.tv/zq7",
            "http://kick.com/zq7",
            "https://kick.com.evil.example/zq7",
            "https://kick.com/zq7?x=1",
            "https://www.youtube.com/watch?v=abc",
            "https://www.youtube.com/channel/UCshort",
            "https://evil.example/https://kick.com/zq7",
        ] {
            assert!(!is_page(url), "{url}");
        }
    }

    use super::*;

    #[test]
    fn each_platform_names_its_own_page() {
        assert_eq!(
            page(Platform::Twitch, "Zq_7").as_deref(),
            Some("https://www.twitch.tv/zq_7")
        );
        assert_eq!(
            page(Platform::Kick, "zq-7").as_deref(),
            Some("https://kick.com/zq-7")
        );
        let uc = "UCabcdefghijklmnopqrstuv";
        assert_eq!(
            page(Platform::Youtube, uc).as_deref(),
            Some("https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv")
        );
        assert_eq!(
            page(Platform::Youtube, "@zq7").as_deref(),
            Some("https://www.youtube.com/@zq7")
        );
        assert_eq!(
            page(Platform::Youtube, "zq7").as_deref(),
            Some("https://www.youtube.com/@zq7")
        );
    }

    #[test]
    fn a_name_that_is_not_a_name_is_no_link() {
        for bad in [
            "", " ", "a b", "a/b", "../x", "a?x=1", "a#x", "<x>", "a\nb", "é", "\"><a",
        ] {
            for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
                assert_eq!(page(p, bad), None, "{bad:?} {p:?}");
            }
        }
        assert_eq!(page(Platform::Twitch, &"a".repeat(26)), None);
        assert_eq!(page(Platform::Kick, "-lead"), None);
        assert_eq!(page(Platform::Kick, &"a".repeat(61)), None);
        assert_eq!(page(Platform::Youtube, "@@x"), None);
        assert_eq!(page(Platform::Youtube, "ab"), None);
        assert_eq!(page(Platform::Youtube, "UC/../x"), None);
    }

    #[test]
    fn the_words_carry_the_address() {
        assert_eq!(
            words(Platform::Twitch, "zq7").as_deref(),
            Some("follow on twitch: https://www.twitch.tv/zq7")
        );
        assert_eq!(
            words(Platform::Kick, "zq7").as_deref(),
            Some("follow on kick: https://kick.com/zq7")
        );
        assert_eq!(
            words(Platform::Youtube, "@zq7").as_deref(),
            Some("subscribe on youtube: https://www.youtube.com/@zq7")
        );
        assert_eq!(words(Platform::Kick, "a/b"), None);
    }

    #[test]
    fn a_followers_only_room_is_twitch_or_kick() {
        assert!(refusal_words(Platform::Twitch, "zq7").is_some());
        assert!(refusal_words(Platform::Kick, "zq7").is_some());
        assert_eq!(refusal_words(Platform::Youtube, "@zq7"), None);
        assert_eq!(
            with_follow("only followers", Platform::Kick, "zq7"),
            "only followers · follow on kick: https://kick.com/zq7"
        );
        assert_eq!(
            with_follow("only followers", Platform::Kick, "a/b"),
            "only followers"
        );
    }
}
