//! the tile behind a channel's own mod and vip badge. ffz serves those as a glyph on transparency, and twitch,
//! ffz, the extension and the desktop app all draw them on the role's own square: mod green (`#00ad03`, the
//! twitch mod badge's brand token, the extension's `HS_MOD_GREEN`), vip black. the role is in the address
//! ffz serves the art from (`.../room-badge/mod/...`, `.../room-badge/vip/...`), so every path that decodes a
//! picture (a lone badge, a tmux run, the framebuffer) lays the tile down the same way, before the picture is
//! scaled: the square is the badge's own size, with square corners and no padding.
//!
//! two more pictures wear a tile the same way. a chatter's own ffz badge (`cdn.frankerfacez.com/badge/...`) is also a
//! white glyph on transparency, on the colour ffz gives the badge in its list: that colour rides the address as
//! `?tile=rrggbb` ([`user_badge`]), which is cut off again before the picture is asked for ([`source`]). and a
//! platform's logo on a row that wears a fill sits on black (`logo::url_for`), as it does in the extension.

use image::RgbaImage;

use super::pixels::flatten_onto;
use crate::badgepics::FFZ_ROOM_CDN;

/// twitch's moderator green: the one brand-exception token for the mod badge (the letter's ground in `palette`).
const MOD: [u8; 3] = [0x00, 0xad, 0x03];
/// a vip's ground is the plain background, as in the extension and desktop app.
const VIP: [u8; 3] = [0, 0, 0];

/// where a chatter's own ffz badge pictures live.
pub(crate) const FFZ_USER_CDN: &str = "https://cdn.frankerfacez.com/badge/";
/// what a chatter's ffz badge address carries after the picture's own path: its tile colour, six hex digits.
const TILE_Q: &str = "?tile=";

/// a chatter's ffz badge `art` (an address on ffz's badge path, as its list gives it) with the tile `rgb` ffz
/// gives that badge, as the address the picture is drawn from.
pub(crate) fn user_badge(art: &str, rgb: [u8; 3]) -> String {
    format!("{art}{TILE_Q}{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// the address a picture is fetched from: its own, without the tile colour an address may carry.
pub(super) fn source(url: &str) -> &str {
    match url.split_once(TILE_Q) {
        Some((art, hex)) if hex.len() == 6 && art.starts_with(FFZ_USER_CDN) => art,
        _ => url,
    }
}

/// the tile a badge picture at this address sits on; `None` for any other picture.
fn tile(url: &str) -> Option<[u8; 3]> {
    if super::logo::on_black(url) {
        return Some([0, 0, 0]);
    }
    if let Some(rest) = url.strip_prefix(FFZ_USER_CDN) {
        let hex = rest.split_once(TILE_Q)?.1;
        let c = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        return match (hex.len(), c(0), c(2), c(4)) {
            (6, Some(r), Some(g), Some(b)) => Some([r, g, b]),
            _ => None,
        };
    }
    match url.strip_prefix(FFZ_ROOM_CDN)?.split('/').next()? {
        "mod" => Some(MOD),
        "vip" => Some(VIP),
        _ => None,
    }
}

/// lay the tile of the badge at `url` behind `img`, in place. a picture that wears no tile is untouched.
pub(super) fn behind(url: &str, img: &mut RgbaImage) {
    if let Some(px) = tile(url) {
        flatten_onto(img, px);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const MOD_URL: &str = "https://cdn.frankerfacez.com/room-badge/mod/id/62300805/v/34d671b9/2";
    const VIP_URL: &str = "https://cdn.frankerfacez.com/room-badge/vip/id/62300805/v/a1dcd27b/2";

    #[test]
    fn only_a_rooms_own_mod_and_vip_art_wears_a_tile() {
        assert_eq!(tile(MOD_URL), Some(MOD));
        assert_eq!(tile(VIP_URL), Some(VIP));
        assert_eq!(
            tile("https://cdn.frankerfacez.com/room-badge/other/id/1/v/a/1"),
            None
        );
        assert_eq!(tile("https://static-cdn.jtvnw.net/badges/v1/x/2"), None);
        assert_eq!(tile("https://evil.example/room-badge/mod/id/1"), None);
        assert_eq!(tile("https://cdn.frankerfacez.com/room-badge/"), None);
    }

    #[test]
    fn a_chatters_ffz_badge_wears_the_tile_colour_its_address_carries() {
        let url = user_badge("https://cdn.frankerfacez.com/badge/3/2", [0x75, 0x50, 0x00]);
        assert_eq!(url, "https://cdn.frankerfacez.com/badge/3/2?tile=755000");
        assert_eq!(tile(&url), Some([0x75, 0x50, 0x00]));
        assert_eq!(source(&url), "https://cdn.frankerfacez.com/badge/3/2");
        // no colour, a short or broken one, or another host: no tile, and the address is asked for as it is
        for plain in [
            "https://cdn.frankerfacez.com/badge/3/2",
            "https://cdn.frankerfacez.com/badge/3/2?tile=7550",
            "https://cdn.frankerfacez.com/badge/3/2?tile=zzzzzz",
            "https://evil.example/badge/3/2?tile=755000",
        ] {
            assert_eq!(tile(plain), None, "{plain}");
        }
        assert_eq!(
            source("https://evil.example/badge/3/2?tile=755000"),
            "https://evil.example/badge/3/2?tile=755000"
        );
        let mut img = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 0]));
        img.put_pixel(1, 1, Rgba([255, 255, 255, 255]));
        behind(&url, &mut img);
        assert_eq!(*img.get_pixel(0, 0), Rgba([0x75, 0x50, 0x00, 255]));
        assert_eq!(*img.get_pixel(1, 1), Rgba([255, 255, 255, 255]));
    }

    // a platform's logo on a row that wears a fill is a picture on its own black square
    #[test]
    fn a_logo_on_a_filled_row_sits_on_black() {
        use crate::emote::logo;
        use heatsync_core::Platform;
        for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
            assert_eq!(tile(logo::url_for(p, true)), Some([0, 0, 0]), "{p:?}");
            assert_eq!(
                tile(logo::url_for(p, false)),
                None,
                "{p:?}: a plain row keeps its clear pixels"
            );
        }
        let mut img = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 0]));
        behind(logo::url_on_black(Platform::Twitch), &mut img);
        assert_eq!(*img.get_pixel(0, 0), Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn the_tile_shows_wherever_the_art_is_clear_and_the_art_stays_on_top() {
        let mut img = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
        img.put_pixel(1, 1, Rgba([255, 255, 255, 255]));
        behind(MOD_URL, &mut img);
        assert_eq!(*img.get_pixel(0, 0), Rgba([0x00, 0xad, 0x03, 255]));
        assert_eq!(*img.get_pixel(1, 1), Rgba([255, 255, 255, 255]));
        let mut other = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 0]));
        behind("https://static-cdn.jtvnw.net/badges/v1/x/2", &mut other);
        assert_eq!(
            *other.get_pixel(0, 0),
            Rgba([0, 0, 0, 0]),
            "no tile, no change"
        );
    }
}
