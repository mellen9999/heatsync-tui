//! an emote at its real size: the site's rule, in cells. a picture is drawn at its own 1x pixels, never
//! stretched up to the row's block, and the block keeps its height (two rows, four on a big line): the
//! picture sits centred in it and spans the cells its pixels need. the 1x is read off the file that was
//! fetched (its height over the rung it came from), so the 1x file and the 4x of one emote give one footprint.
//!
//! only a lone picture with no effect on it is sized this way: a stack of overlays, a modifier that stretches
//! or turns it, an emoji and every cdn whose rungs are not known keep the block-filling fit.

use image::imageops::FilterType;
use image::RgbaImage;

use super::pixels::resize_straight;

/// how many times its 1x size the file at `url` is, or `None` for a file whose cdn has no known rungs. the
/// ladders are the providers': 7tv 1-4x, bttv 1x 2x 3x (the 3x is a 4x), ffz 1 2 4, twitch 1.0 2.0 3.0 (the 3.0 is a 4x).
pub(super) fn rung_factor(url: &str) -> Option<u32> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let path = path.split(['?', '#']).next()?;
    let last = path.rsplit('/').next()?;
    // `2x`, `2x.webp`, `2x_static.webp` -> `2`; `1.0` -> `1`; `4` -> `4`
    let token = |suffix: &[&str]| -> Option<u32> {
        let stem = last.split('.').next()?;
        let stem = suffix
            .iter()
            .fold(stem, |s, x| s.strip_suffix(x).unwrap_or(s));
        stem.parse().ok()
    };
    match host {
        "cdn.7tv.app" if path.starts_with("emote/") => {
            token(&["_static", "x"]).filter(|n| (1..=4).contains(n))
        }
        "cdn.betterttv.net" if path.starts_with("emote/") => match token(&["x"])? {
            n @ (1 | 2) => Some(n),
            3 => Some(4),
            _ => None,
        },
        "cdn.frankerfacez.com" if path.starts_with("emote/") => {
            token(&[]).filter(|n| matches!(n, 1 | 2 | 4))
        }
        "static-cdn.jtvnw.net" if path.starts_with("emoticons/") => {
            // `1.0`: the dot is the twitch token's own, so it is the whole last segment
            match last.strip_suffix(".0")?.parse::<u32>().ok()? {
                n @ (1 | 2) => Some(n),
                3 => Some(4),
                _ => None,
            }
        }
        _ => None,
    }
}

/// the emote's own 1x size in pixels: a decoded picture `(w, h)` from a file `factor` times its 1x.
pub(super) fn own_size((w, h): (u32, u32), factor: u32) -> (u32, u32) {
    let f = factor.max(1);
    ((w + f / 2) / f, (h + f / 2) / f)
}

/// where a native emote lands in a block `rows` tall whose cells are `cw`x`ch` pixels: the cells it spans
/// and the pixel size it is drawn at. a terminal cannot report a display scale, so the block itself is the
/// unit, as the site's cap is: a normal line's block is 32 CSS px tall (16 a row), a big line's twice that. an
/// emote `own` px tall is `own`/32 of a normal block, whatever the cell is in device pixels: 20px is 20/32 of
/// the block, centred, never stretched. `None` at 32px or taller: it fills the block, as it always did.
/// the width is the same share of the block, ceil(pixels / cell) cells; past 96 CSS px (three blocks' height) a wider
/// picture shrinks to the cap, aspect kept.
pub(super) fn place(own: (u32, u32), cw: u16, ch: u16, rows: u16) -> Option<(u16, (u32, u32))> {
    let (cw, ch) = (u64::from(cw.max(1)), u64::from(ch.max(1)));
    if own.1 >= NATIVE_CAP {
        return None;
    }
    // device pixels per CSS px: the block's own height over the 32 it stands for
    let block_h = u64::from(rows) * ch;
    let px = |n: u32| {
        ((u64::from(n.max(1)) * block_h + u64::from(NATIVE_CAP) / 2) / u64::from(NATIVE_CAP)).max(1)
    };
    let (w, h) = (px(own.0), px(own.1));
    // 96 CSS px, the site's cap: three blocks' height (see `max_cells`)
    let cap_w = 3 * block_h;
    let (w, h) = if w > cap_w {
        (cap_w, ((h * cap_w + w / 2) / w).max(1))
    } else {
        (w, h)
    };
    Some((w.div_ceil(cw).max(1) as u16, (w as u32, h as u32)))
}

/// the height in CSS px an emote fills a normal block at: the site's cap.
const NATIVE_CAP: u32 = 32;

/// a frame drawn at `size` on a clear `tw`x`th` canvas, centred, with no scaling past `size`.
pub(super) fn centred_at(
    src: &RgbaImage,
    size: (u32, u32),
    (tw, th): (u32, u32),
    straight: bool,
) -> RgbaImage {
    let mut canvas = RgbaImage::new(tw.max(1), th.max(1));
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return canvas;
    }
    let (w, h) = (size.0.clamp(1, tw.max(1)), size.1.clamp(1, th.max(1)));
    let filter = if (w, h) == (sw, sh) || w * h < sw * sh {
        FilterType::Lanczos3
    } else {
        FilterType::Triangle
    };
    let scaled = if (w, h) == (sw, sh) {
        src.clone()
    } else if straight {
        resize_straight(src, w, h, filter)
    } else {
        image::imageops::resize(src, w, h, filter)
    };
    image::imageops::replace(
        &mut canvas,
        &scaled,
        i64::from((tw.max(1) - w) / 2),
        i64::from((th.max(1) - h) / 2),
    );
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn a_rung_is_its_multiple_of_the_1x_on_every_cdn() {
        let f = |u: &str| rung_factor(u);
        assert_eq!(f("https://cdn.7tv.app/emote/01H235/1x.webp"), Some(1));
        assert_eq!(f("https://cdn.7tv.app/emote/01H235/2x.avif"), Some(2));
        assert_eq!(f("https://cdn.7tv.app/emote/01H235/3x.webp"), Some(3));
        assert_eq!(
            f("https://cdn.7tv.app/emote/01H235/4x_static.webp"),
            Some(4)
        );
        assert_eq!(f("https://cdn.betterttv.net/emote/5f1b/1x.webp"), Some(1));
        assert_eq!(f("https://cdn.betterttv.net/emote/5f1b/2x"), Some(2));
        assert_eq!(f("https://cdn.betterttv.net/emote/5f1b/3x.webp"), Some(4));
        assert_eq!(f("https://cdn.frankerfacez.com/emote/540081/1"), Some(1));
        assert_eq!(f("https://cdn.frankerfacez.com/emote/540081/2"), Some(2));
        assert_eq!(f("https://cdn.frankerfacez.com/emote/540081/4"), Some(4));
        assert_eq!(
            f("https://static-cdn.jtvnw.net/emoticons/v2/25/static/dark/1.0"),
            Some(1)
        );
        assert_eq!(
            f("https://static-cdn.jtvnw.net/emoticons/v2/25/static/dark/2.0"),
            Some(2)
        );
        assert_eq!(
            f("https://static-cdn.jtvnw.net/emoticons/v2/25/static/dark/3.0"),
            Some(4)
        );
    }

    #[test]
    fn a_file_whose_rungs_are_not_known_has_no_factor() {
        for u in [
            "https://cdn.heatsync.org/uploads/abc.webp",
            "https://files.kick.com/emotes/777/fullsize",
            "https://cdn.7tv.app/emote/01H235/5x.webp",
            "https://cdn.7tv.app/emote/01H235/x.webp",
            "https://cdn.7tv.app.evil.com/emote/a/1x.webp",
            "https://evil.com/cdn.7tv.app/emote/a/1x.webp",
            "http://cdn.7tv.app/emote/a/1x.webp",
            "https://cdn.betterttv.net/emote/5f1b/4x",
            "https://cdn.frankerfacez.com/emote/540081/3",
            "",
        ] {
            assert_eq!(rung_factor(u), None, "{u}");
        }
    }

    #[test]
    fn the_own_size_is_the_file_over_its_rung() {
        assert_eq!(own_size((20, 20), 1), (20, 20));
        assert_eq!(own_size((40, 40), 2), (20, 20));
        assert_eq!(own_size((80, 80), 4), (20, 20));
        assert_eq!(own_size((112, 112), 4), (28, 28));
        // a 20x19 emote's 2x is 40x38
        assert_eq!(own_size((40, 38), 2), (20, 19));
        assert_eq!(own_size((5, 5), 0), (5, 5));
    }

    /// 8x16 cells, the test picker's: a 2-row block is 32px tall, one CSS px a pixel.
    #[test]
    fn a_small_emote_spans_the_cells_its_pixels_need_inside_the_block() {
        // 20x20: 3 cells (24px), drawn 20x20
        assert_eq!(place((20, 20), 8, 16, 2), Some((3, (20, 20))));
        // twitch's 28: 4 cells
        assert_eq!(place((28, 28), 8, 16, 2), Some((4, (28, 28))));
        // wide: 41x31 -> 6 cells
        assert_eq!(place((41, 31), 8, 16, 2), Some((6, (41, 31))));
        // a big line doubles the picture: 40x40 in 5 cells of a 4-row (64px) block
        assert_eq!(place((20, 20), 8, 16, 4), Some((5, (40, 40))));
        // at 32px or more: the block-filling fit
        assert_eq!(place((32, 32), 8, 16, 2), None);
        assert_eq!(place((64, 64), 8, 16, 2), None);
        assert_eq!(place((32, 32), 8, 16, 4), None);
    }

    /// a terminal cannot say what its display scale is, so the block stands for 32 CSS px whatever its cells are
    /// in device pixels: 10x20 cells make a 40px block, and 20px is 20/32 of it, 25px.
    #[test]
    fn a_taller_cell_scales_the_emote_with_the_block() {
        assert_eq!(place((32, 32), 10, 20, 2), None, "32px fills the block");
        assert_eq!(place((20, 20), 10, 20, 2), Some((3, (25, 25))));
        // twice the cell: a 20px emote is 20/32 of an 64px block, 40px
        assert_eq!(place((20, 20), 16, 32, 2), Some((3, (40, 40))));
        // the same share on a big line: 20/32 of a 4-row block of 20px cells (80px), 50px
        assert_eq!(place((20, 20), 10, 20, 4), Some((5, (50, 50))));
    }

    #[test]
    fn a_very_wide_emote_is_capped_and_keeps_its_shape() {
        // 96x16 native is at the site's 96px cap: 12 cells of 8, whole
        assert_eq!(place((96, 16), 8, 16, 2), Some((12, (96, 16))));
        // 192x16 is twice it: 96 wide, half as tall
        assert_eq!(place((192, 16), 8, 16, 2), Some((12, (96, 8))));
        // the cap is the block's: 12x24 cells make a 48px block and 144px of width
        assert_eq!(place((192, 16), 12, 24, 2), Some((12, (144, 12))));
    }

    #[test]
    fn a_frame_is_centred_at_its_size_and_never_scaled_up_to_the_block() {
        let red = RgbaImage::from_pixel(40, 40, Rgba([255, 0, 0, 255]));
        // the 2x file of a 20px emote, drawn 20x20 in 3 cells x 2 rows of 8x16
        let c = centred_at(&red, (20, 20), (24, 32), false);
        assert_eq!(c.dimensions(), (24, 32));
        let inside = |x: u32, y: u32| c.get_pixel(x, y)[3] == 255;
        assert!(
            inside(12, 16) && inside(2, 6) && inside(21, 25),
            "the picture"
        );
        assert!(
            !inside(1, 16) && !inside(22, 16) && !inside(12, 5) && !inside(12, 27),
            "clear around it"
        );
        let painted = c.pixels().filter(|p| p[3] == 255).count();
        assert_eq!(painted, 20 * 20);
    }
}
