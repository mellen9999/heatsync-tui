//! the tile behind a channel's own mod and vip badge. ffz serves those as a glyph on transparency, and twitch,
//! ffz, the extension and the desktop app all draw them on the role's own square: mod green (`#00ad03`, the
//! twitch mod badge's brand token, the extension's `HS_MOD_GREEN`), vip black. the role is in the address
//! ffz serves the art from (`.../room-badge/mod/...`, `.../room-badge/vip/...`), so every path that decodes a
//! picture (a lone badge, a tmux run, the framebuffer) lays the tile down the same way, before the picture is
//! scaled: the square is the badge's own size, with square corners and no padding.

use image::RgbaImage;

use super::pixels::flatten_onto;
use crate::badgepics::FFZ_ROOM_CDN;

/// twitch's moderator green: the one brand-exception token for the mod badge (the letter's ground in `palette`).
const MOD: [u8; 3] = [0x00, 0xad, 0x03];
/// a vip's ground is the plain background, as in the extension and desktop app.
const VIP: [u8; 3] = [0, 0, 0];

/// the tile a badge picture at this address sits on; `None` for any other picture.
fn tile(url: &str) -> Option<[u8; 3]> {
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
