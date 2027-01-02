//! the platform logos that stand where `[T]` `[K]` `[Y]` stood, on a terminal that can draw pictures: twitch's glitch,
//! the K of kick's logo and youtube's icon, each as the brand's own file drawn unmodified in its official colours
//! (`assets/logos/source` holds the files and their sha256; the png beside each is that svg rasterised once). they are
//! inside the binary: asked for by a made-up address, never fetched. youtube's rules say its icon must link to youtube
//! content, and a channel page is youtube content: a click on it (the mouse, where the terminal reports clicks) opens
//! the line's own video, else the tab's live video, else the channel's page; only a line with no video and no channel
//! keeps the letter `[Y]`. a terminal cell has no link of its own that is safe to write into the grid, so the click is
//! the link.
//!
//! a mark is one text row tall (the badge height) and the leftmost badge, at its own width in whole cells (two on a
//! common 8x16 cell), never stretched; the next badge follows at the badges' own spacing (none): no gap is added.
//! [`fits`] holds a terminal whose cells are under 12px tall to letters, so the row never mixes.

use heatsync_core::Platform;

/// the mark's height, in text rows: the badge height
pub(crate) const ROWS: u16 = super::render::BADGE_H;
/// the smallest row, in pixels, a logo is drawn in: under it the letters stay
const MIN_PX: u32 = 12;

const TWITCH: &[u8] = include_bytes!("../../assets/logos/twitch.png");
const KICK: &[u8] = include_bytes!("../../assets/logos/kick.png");
const YOUTUBE: &[u8] = include_bytes!("../../assets/logos/youtube.png");
const SCHEME: &str = "heatsync-logo:";
/// ends the address of a logo that stands on its own black square (`plate::behind` lays it): on a filled row the
/// fill would show through the logo's clear pixels, and the house rule is that the mark sits on black there, as
/// the extension's and the site's do (`.hs-filled .hs-plat-logo { background: var(--hs-bg) }`)
const BACKED: &str = "/black";

/// whether a platform's mark is drawn as its logo on this line: twitch and kick always, youtube only on a line with
/// a video to link to (`link`: the watch address its click opens)
pub(crate) fn pictured(p: Platform, link: Option<&str>) -> bool {
    p != Platform::Youtube || link.is_some()
}

/// a platform's logo address
pub(crate) fn url(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "heatsync-logo:twitch",
        Platform::Kick => "heatsync-logo:kick",
        Platform::Youtube => "heatsync-logo:youtube",
    }
}

/// a platform's logo address on its black square, for a row that wears a fill
pub(crate) fn url_on_black(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "heatsync-logo:twitch/black",
        Platform::Kick => "heatsync-logo:kick/black",
        Platform::Youtube => "heatsync-logo:youtube/black",
    }
}

/// the address a row's logo is asked for by: on black when the row wears a fill
pub(crate) fn url_for(p: Platform, on_fill: bool) -> &'static str {
    if on_fill {
        url_on_black(p)
    } else {
        url(p)
    }
}

/// does this logo address name the one on its black square?
pub(crate) fn on_black(url: &str) -> bool {
    url.strip_prefix(SCHEME)
        .and_then(|n| n.strip_suffix(BACKED))
        .is_some_and(|n| matches!(n, "twitch" | "kick" | "youtube"))
}

/// where a line's youtube logo links: its own video, else the tab's live video, else its channel's page, else the
/// tab's (`tab`: the tab's youtube channel and the video it is on now, `""` for none; `heatsync_core::ytname::link`).
/// a twitch or kick row that wears the youtube mark (a send on several chats) has no youtube fields of its own, so it
/// takes the tab's. `None` = nothing to link: the letter stays
pub(crate) fn link_of(m: &heatsync_core::Message, tab: (&str, &str)) -> Option<String> {
    let own = m.platform == Platform::Youtube;
    heatsync_core::ytname::link(
        if own { &m.extra.video } else { "" },
        tab.1,
        if own { &m.extra.channel } else { "" },
        tab.0,
    )
}

/// the logo an address names, as the png it is drawn from; `None` for any other address
pub(crate) fn bytes(url: &str) -> Option<&'static [u8]> {
    let name = url.strip_prefix(SCHEME)?;
    match name.strip_suffix(BACKED).unwrap_or(name) {
        "twitch" => Some(TWITCH),
        "kick" => Some(KICK),
        "youtube" => Some(YOUTUBE),
        _ => None,
    }
}

/// width over height of a platform's mark, as its file says
pub(crate) fn aspect(p: Platform) -> f32 {
    match p {
        Platform::Twitch => 124.0 / 144.0,
        Platform::Kick => 128.0 / 144.0,
        Platform::Youtube => 206.0 / 144.0,
    }
}

/// the cells a logo of this shape takes at a cell size: the width its height gives it, rounded to a whole cell
/// (twitch and kick two cells on a common 8x16, youtube three)
pub(crate) fn cells_for(aspect: f32, cw: u16, ch: u16) -> u16 {
    let px = aspect * f32::from(ch) * f32::from(ROWS);
    ((px / f32::from(cw.max(1))).round() as u16).max(1)
}

/// the cells a platform's mark is laid out at before its picture has landed (the picture, once built, is the
/// same width: both read the file's shape)
pub(crate) fn cells(p: Platform, cw: u16, ch: u16) -> u16 {
    cells_for(aspect(p), cw, ch)
}

/// a cell `ch` pixels tall can hold the marks: a row at least 12px tall
pub(crate) fn fits(ch: u16) -> bool {
    u32::from(ch) * u32::from(ROWS) >= MIN_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/logos/source");

    fn file(name: &str) -> String {
        std::fs::read_to_string(format!("{SOURCE}/{name}")).unwrap()
    }

    #[test]
    fn the_logo_files_are_the_recorded_bytes() {
        for l in file("SHA256SUMS").lines() {
            let (sum, name) = l.split_once("  ").unwrap();
            let got = ring::digest::digest(&ring::digest::SHA256, file(name).as_bytes());
            let hex: String = got.as_ref().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, sum, "{name}");
        }
    }

    // kick's K is the first glyph of the wordmark file: its path, byte for byte
    #[test]
    fn kicks_k_is_the_wordmarks_first_glyph() {
        let d = |s: &str| {
            s.split(" d=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .to_owned()
        };
        let word = d(&file("kick-wordmark-green-site.svg"));
        assert_eq!(
            word.split("ZM").next().unwrap().to_owned() + "Z",
            d(&file("kick-mark-k.svg"))
        );
    }

    #[test]
    fn every_logo_is_a_png_of_its_recorded_shape() {
        for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
            let b = bytes(url(p)).expect("inside the binary");
            let d = crate::emote::decode::decode(b).unwrap();
            let (w, h) = d.frames[0].img.dimensions();
            assert!((w as f32 / h as f32 - aspect(p)).abs() < 0.01, "{p:?}");
        }
        // the same file on its black square, and only for a logo there is
        for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
            assert_eq!(bytes(url_on_black(p)), bytes(url(p)), "{p:?}");
            assert!(on_black(url_on_black(p)) && !on_black(url(p)), "{p:?}");
        }
        assert!(
            bytes("heatsync-logo:mixer/black").is_none() && !on_black("heatsync-logo:mixer/black")
        );
        assert!(bytes("heatsync-logo:mixer").is_none());
        assert!(bytes("https://x.example/a.png").is_none());
    }

    // youtube's icon must link to youtube content: it is drawn only where the line has a video to open
    #[test]
    fn youtube_is_drawn_only_with_a_video_and_a_small_row_keeps_every_letter() {
        let link = Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert!(pictured(Platform::Youtube, link) && !pictured(Platform::Youtube, None));
        assert!(pictured(Platform::Twitch, None) && pictured(Platform::Kick, None));
        assert!(fits(16), "a common cell");
        assert!(fits(20) && fits(14) && fits(12));
        assert!(!fits(11), "a row under 12px tall: letters");
        // three cells on a common 8x16 cell: wider than the others, never shrunk
        assert_eq!(
            (
                cells(Platform::Twitch, 8, 16),
                cells(Platform::Youtube, 8, 16)
            ),
            (2, 3)
        );
    }

    #[test]
    fn a_line_links_only_its_own_valid_video() {
        let mut m = crate::sendmark::stand_in(Platform::Youtube, "x_7", "amy", "gg", 1);
        m.extra.video = "dQw4w9WgXcQ".into();
        assert_eq!(
            link_of(&m, ("", "")).as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        m.extra.video = "dQw4w9WgXc?".into();
        assert!(link_of(&m, ("", "")).is_none(), "the wrong shape");
        m.extra.video = "dQw4w9WgXcQ".into();
        m.platform = Platform::Twitch;
        assert!(
            link_of(&m, ("", "")).is_none(),
            "another platform's line has no video"
        );
        // a youtube line with no video links the channel it came from
        m.platform = Platform::Youtube;
        m.extra.video.clear();
        m.extra.channel = "@theburntpeanut".into();
        assert_eq!(
            link_of(&m, ("", "")).as_deref(),
            Some("https://www.youtube.com/@theburntpeanut")
        );
    }
}
