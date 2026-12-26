//! a video's still as it is drawn: the picture fitted into its block of cells, a play mark in the middle
//! (white on a black square with a white edge, the desktop app's own mark). one copy of it for every tier
//! that draws one: the terminal builders and the console's.

use image::{Rgba, RgbaImage};

const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);
const BLACK: Rgba<u8> = Rgba([0, 0, 0, 255]);

/// `src` fitted and centred in a `tw`x`th` pixel block, the play mark on it. `cut`: the tier cuts
/// see-through pixels out (sixel), so edges are weighed by their opacity as for any emote.
pub(crate) fn canvas(src: &RgbaImage, tw: u32, th: u32, cut: bool) -> RgbaImage {
    let mut c = super::pixels::fit_center_in(src, tw, th, cut);
    play_mark(&mut c);
    c
}

/// a right-pointing triangle on a black square with a white edge, in the middle of `img`: a third of the
/// shorter side, between 12 and 48 pixels (the desktop app's `play_mark`).
fn play_mark(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    let side = (w.min(h) / 3).clamp(12, 48);
    if w < side || h < side {
        return;
    }
    let (x, y) = ((w - side) / 2, (h - side) / 2);
    let edge = (side / 16).max(1);
    for py in y..y + side {
        for px in x..x + side {
            let on_edge =
                px < x + edge || px >= x + side - edge || py < y + edge || py >= y + side - edge;
            img.put_pixel(px, py, if on_edge { WHITE } else { BLACK });
        }
    }
    // half the square tall, drawn one row at a time
    let tri_h = side / 2;
    let tri_w = tri_h * 7 / 8;
    let (x0, y0) = (x + (side - tri_w) / 2 + 1, y + (side - tri_h) / 2);
    for i in 0..tri_h {
        let from_mid = (2 * i as i64 - tri_h as i64 + 1).unsigned_abs() as u32;
        let len = (tri_w * (tri_h - from_mid) / tri_h).max(1);
        for px in x0..(x0 + len).min(x + side) {
            img.put_pixel(px, y0 + i, WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([200, 40, 40, 255]))
    }

    #[test]
    fn the_mark_is_in_the_middle_white_on_black_and_the_rest_is_the_picture() {
        let c = canvas(&photo(320, 180), 224, 128, false);
        assert_eq!(c.dimensions(), (224, 128));
        // side = 128/3 = 42, square at (91, 43); its first pixel is the white edge, inside it black
        assert_eq!(*c.get_pixel(91, 43), WHITE, "the edge");
        assert_eq!(
            *c.get_pixel(95, 47),
            BLACK,
            "inside the square, off the triangle"
        );
        assert_eq!(*c.get_pixel(112, 64), WHITE, "the triangle, in the middle");
        assert_eq!(
            *c.get_pixel(5, 5),
            Rgba([200, 40, 40, 255]),
            "the corner stays the picture"
        );
    }

    #[test]
    fn a_block_too_small_for_a_mark_keeps_the_picture_whole() {
        let c = canvas(&photo(320, 180), 10, 6, false);
        assert_eq!(c.dimensions(), (10, 6));
        assert!(
            c.pixels().all(|p| *p != WHITE),
            "no mark where it cannot fit"
        );
    }

    #[test]
    fn the_mark_never_leaves_its_square() {
        let mut c = RgbaImage::from_pixel(100, 100, Rgba([9, 9, 9, 255]));
        play_mark(&mut c);
        let side = 33;
        let (lo, hi) = ((100 - side) / 2, (100 - side) / 2 + side);
        for (x, y, p) in c.enumerate_pixels() {
            let inside = (lo..hi).contains(&x) && (lo..hi).contains(&y);
            assert_eq!(*p == Rgba([9, 9, 9, 255]), !inside, "{x},{y}");
        }
    }
}
