//! a twitch or kick channel address as pasted: `https://www.twitch.tv/x_7`, `kick.com/x_7`, a popout
//! chat page. youtube's addresses are read by `ytname`.

use crate::Platform;

/// the platform and channel a pasted address names. `None` = not a twitch or kick channel address.
pub fn channel(tok: &str) -> Option<(Platform, String)> {
    let t = tok.trim();
    let t = t
        .get(..8)
        .filter(|h| h.eq_ignore_ascii_case("https://"))
        .map(|_| &t[8..])
        .or_else(|| {
            t.get(..7)
                .filter(|h| h.eq_ignore_ascii_case("http://"))
                .map(|_| &t[7..])
        })
        .unwrap_or(t);
    let (host, path) = t.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host);
    let platform = match host {
        "twitch.tv" => Platform::Twitch,
        "kick.com" => Platform::Kick,
        _ => return None,
    };
    let mut parts = path.split(['/', '?', '#']).filter(|s| !s.is_empty());
    let mut name = parts.next()?;
    // a popout or embedded chat page names its channel one step in: twitch.tv/popout/x_7/chat
    if name.eq_ignore_ascii_case("popout") || name.eq_ignore_ascii_case("embed") {
        name = parts.next()?;
    }
    let name = name.to_ascii_lowercase();
    let page = match platform {
        Platform::Twitch => TWITCH_PAGES.contains(&name.as_str()),
        _ => KICK_PAGES.contains(&name.as_str()),
    };
    (!page && crate::tablegs::value_ok(platform, &name)).then_some((platform, name))
}

/// a channel's live page, as a player takes it (the desktop app's `/watch` plays the same pages): twitch
/// and kick by name, youtube by what its tab holds (a video id, a handle or a channel id). `None` = a
/// name no page can be made from.
pub fn stream(platform: Platform, name: &str) -> Option<String> {
    match platform {
        Platform::Twitch | Platform::Kick if !crate::tablegs::value_ok(platform, name) => None,
        Platform::Twitch => Some(format!("https://www.twitch.tv/{name}")),
        Platform::Kick => Some(format!("https://kick.com/{name}")),
        Platform::Youtube => crate::ytname::name(name).map(|n| crate::ytname::subscribe(&n).0),
    }
}

/// the site's own pages, which sit where a channel's name would: `twitch.tv/directory` is no channel.
const TWITCH_PAGES: &[&str] = &[
    "directory",
    "videos",
    "clips",
    "downloads",
    "settings",
    "search",
    "subscriptions",
    "inventory",
    "wallet",
    "drops",
    "friends",
    "messages",
    "turbo",
    "jobs",
    "p",
    "store",
    "prime",
    "login",
    "signup",
    "logout",
    "following",
    "moderator",
    "u",
    "team",
    "dashboard",
    "legal",
    "bits",
    "broadcast",
    "creatorcamp",
    "partners",
    "privacy",
    "terms",
    "user",
    "event",
    "events",
    "collections",
    "help",
];
const KICK_PAGES: &[&str] = &[
    "categories",
    "browse",
    "search",
    "following",
    "dashboard",
    "video",
    "clips",
    "settings",
    "terms-of-service",
    "privacy-policy",
    "community-guidelines",
    "login",
    "signup",
    "subscriptions",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_channel_address_names_its_platform_and_channel() {
        let tw = |n: &str| Some((Platform::Twitch, n.to_string()));
        let kk = |n: &str| Some((Platform::Kick, n.to_string()));
        assert_eq!(channel("https://www.twitch.tv/x_7"), tw("x_7"));
        assert_eq!(channel("twitch.tv/x_7?sr=a"), tw("x_7"));
        assert_eq!(channel("HTTPS://m.twitch.tv/x_7/"), tw("x_7"));
        assert_eq!(
            channel("https://www.twitch.tv/popout/x_7/chat?popout="),
            tw("x_7")
        );
        assert_eq!(channel("http://kick.com/t_demo-room"), kk("t_demo-room"));
        assert_eq!(channel("https://kick.com/popout/x_7/chat"), kk("x_7"));
        assert_eq!(
            channel("https://www.twitch.tv/embed/x_7/chat?parent=example.com"),
            tw("x_7")
        );
        assert_eq!(channel("www.kick.com/x_7#chat"), kk("x_7"));
    }

    #[test]
    fn a_tab_names_the_page_a_player_takes() {
        let uc = "UCabcdefghijklmnopqrstuv";
        for (p, n, want) in [
            (Platform::Twitch, "x_7", Some("https://www.twitch.tv/x_7")),
            (
                Platform::Kick,
                "t_demo-room",
                Some("https://kick.com/t_demo-room"),
            ),
            (
                Platform::Youtube,
                "@p_7",
                Some("https://www.youtube.com/@p_7/live"),
            ),
            (
                Platform::Youtube,
                "dQw4w9WgXcQ",
                Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            ),
            (
                Platform::Youtube,
                uc,
                Some("https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv/live"),
            ),
            // not a name: nothing is made from it
            (Platform::Twitch, "x/../y", None),
            (Platform::Twitch, "", None),
            (Platform::Kick, "a b", None),
            (Platform::Youtube, "a b/c", None),
        ] {
            assert_eq!(stream(p, n).as_deref(), want, "{p:?} {n}");
        }
    }

    #[test]
    fn anything_else_is_not_a_channel_address() {
        for t in [
            "x_7",
            "kick:x_7",
            "https://twitch.tv/",
            "https://twitch.tv",
            "https://evil.tv/x_7",
            "https://twitch.tv.evil.com/x_7",
            "https://www.youtube.com/@p_7",
            "https://twitch.tv/x%20q",
            "https://kick.com/a\u{1b}b",
            "https://www.twitch.tv/directory/game/Chess",
            "twitch.tv/videos/123",
            "https://kick.com/categories/irl",
            "https://www.twitch.tv/team/p_7",
            "twitch.tv/dashboard",
        ] {
            assert_eq!(channel(t), None, "{t}");
        }
    }
}
