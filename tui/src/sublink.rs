//! `/subscribe [twitch|kick|youtube]`: the tab's streamer's subscribe page in the browser (the site's `$`
//! on a tab): twitch's own checkout, kick's channel page, a youtube channel with its subscribe confirm. a
//! tab with more than one leg opens the one named, else its first.

use crate::app::App;
use heatsync_core::i18n::tr;
use heatsync_core::ytname::{self, Kind};
use heatsync_core::Platform;

/// the subscribe page of one leg, when its name is one a page can be built from.
pub(crate) fn url(p: Platform, name: &str) -> Option<String> {
    let ok = |n: &str| {
        (1..=64).contains(&n.len())
            && n.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    };
    match p {
        Platform::Twitch => {
            ok(name).then(|| format!("https://www.twitch.tv/subs/{}", name.to_lowercase()))
        }
        Platform::Kick => ok(name).then(|| format!("https://kick.com/{}", name.to_lowercase())),
        Platform::Youtube => match ytname::kind(name) {
            Kind::Handle if ok(&name[1..]) => {
                Some(format!("https://www.youtube.com/{name}?sub_confirmation=1"))
            }
            Kind::Channel => Some(format!(
                "https://www.youtube.com/channel/{name}?sub_confirmation=1"
            )),
            _ => None,
        },
    }
}

pub(crate) fn run(app: &mut App, which: Option<&str>) {
    let want = match which {
        None => None,
        Some(w) => match Platform::from_id(w) {
            Some(p) => Some(p),
            None => {
                app.status = Some(tr("slash.usage_subscribe").into());
                return;
            }
        },
    };
    let Some(ch) = app.channels.get(app.focus).filter(|c| !c.kind.is_special()) else {
        app.status = Some(tr("sublink.none").into());
        return;
    };
    let page = ch
        .subs()
        .filter(|(p, _)| want.is_none_or(|w| w == *p))
        .find_map(|(p, n)| url(p, n));
    match page {
        Some(u) => crate::input::open_link(app, &u),
        None => app.status = Some(tr("sublink.none").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_platform_has_its_page_and_a_video_has_none() {
        assert_eq!(
            url(Platform::Twitch, "XQC").as_deref(),
            Some("https://www.twitch.tv/subs/xqc")
        );
        assert_eq!(
            url(Platform::Kick, "train").as_deref(),
            Some("https://kick.com/train")
        );
        assert_eq!(
            url(Platform::Youtube, "@lofi").as_deref(),
            Some("https://www.youtube.com/@lofi?sub_confirmation=1")
        );
        assert_eq!(url(Platform::Youtube, "dQw4w9WgXcQ"), None, "a video id");
        assert_eq!(url(Platform::Twitch, "a/b"), None);
    }

    #[test]
    fn the_tab_opens_its_first_legs_page_or_the_one_named() {
        let mut a = crate::special::tests::app();
        a.focus = 0;
        run(&mut a, None);
        let opened = crate::openurl::opened();
        assert!(
            opened
                .last()
                .is_some_and(|u| u.starts_with("https://www.twitch.tv/subs/")),
            "{opened:?}"
        );
        run(&mut a, Some("nope"));
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_subscribe")));
    }
}
