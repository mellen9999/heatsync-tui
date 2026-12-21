//! the heatsync badges as pictures on the console tier. the console's own font has none of their
//! shapes (`★ ◆ ◇ ▲ ●` are in no font the kernel ships, so they stood in as ascii), and no colour
//! emoji font has them either, so they are drawn here: one flat shape in the badge's own ansi hue,
//! antialiased, on a square the size of the cells it fills. nothing is fetched, nothing needs a
//! font, and the shape and hue come from the one catalogue (`heatsync_core::hsbadge`) the text
//! glyph does, so the two can never disagree. the picture goes through the emoji path (a cluster in,
//! rgba out), so it is placed, flattened onto its row's backdrop and cached like any emoji.

use heatsync_core::heat::Hue;
use heatsync_core::hsbadge::{by_id, HsBadge};
use image::{Rgba, RgbaImage};

use super::emojikey::MARK;

/// subsamples per pixel edge: 4x4 = 16 coverage steps, smooth at a 16px cell.
const SS: u32 = 4;
/// the smallest and largest square drawn.
const MIN_PX: u32 = 8;
const MAX_PX: u32 = 256;

/// the badge a cluster names; None for any other cluster (an emoji: the font's).
fn badge_of(cluster: &str) -> Option<&'static HsBadge> {
    by_id(cluster.strip_prefix(MARK)?)
}

/// the colour of a hue, as the console shows it: the exact brand set (`conpaint::slots::EXACT`).
fn rgb(h: Hue) -> [u8; 3] {
    match h {
        Hue::Black => [0x00, 0x00, 0x00],
        Hue::Red => [0xff, 0x00, 0x00],
        Hue::Green => [0x00, 0xff, 0x00],
        Hue::Yellow => [0xff, 0xff, 0x00],
        Hue::Blue => [0x88, 0x88, 0xff],
        Hue::Magenta => [0xff, 0x00, 0xff],
        Hue::Cyan => [0x00, 0xff, 0xff],
        Hue::White => [0xff, 0xff, 0xff],
    }
}

/// the five-point star's ten corners, apex up, in a box of -1..1 (y grows downward).
fn star() -> [(f32, f32); 10] {
    let mut p = [(0.0, 0.0); 10];
    for (i, c) in p.iter_mut().enumerate() {
        let r = if i % 2 == 0 { 0.98 } else { 0.4 };
        let a = std::f32::consts::PI * (i as f32) / 5.0;
        *c = (r * a.sin(), -r * a.cos());
    }
    p
}

/// is (x, y) inside the polygon (even-odd rule)?
fn within(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let ((xi, yi), (xj, yj)) = (poly[i], poly[j]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// is the point (x, y) of the -1..1 box part of this glyph's shape?
fn covers(glyph: char, star: &[(f32, f32); 10], x: f32, y: f32) -> bool {
    match glyph {
        '■' => x.abs() <= 0.66 && y.abs() <= 0.66,
        '★' => within(star, x, y),
        '◆' => x.abs() + y.abs() <= 0.95,
        '◇' => (0.62..=0.95).contains(&(x.abs() + y.abs())),
        '▲' => within(&[(0.0, -0.85), (0.9, 0.75), (-0.9, 0.75)], x, y),
        '●' => x * x + y * y <= 0.72 * 0.72,
        _ => false,
    }
}

/// the picture of the badge `cluster` names, `px` tall (and wide): its shape in its hue, the rest
/// transparent. None for a cluster that is not a badge's.
pub fn picture(cluster: &str, px: u16) -> Option<RgbaImage> {
    let b = badge_of(cluster)?;
    let n = u32::from(px).clamp(MIN_PX, MAX_PX);
    let [r, g, bl] = rgb(b.hue);
    let star = star();
    let mut img = RgbaImage::new(n, n);
    let edge = (n * SS) as f32;
    for (px_x, px_y, out) in img.enumerate_pixels_mut() {
        let mut hit = 0u32;
        for sy in 0..SS {
            for sx in 0..SS {
                let x = ((px_x * SS + sx) as f32 + 0.5) / edge * 2.0 - 1.0;
                let y = ((px_y * SS + sy) as f32 + 0.5) / edge * 2.0 - 1.0;
                hit += u32::from(covers(b.glyph, &star, x, y));
            }
        }
        let a = (hit * 255 / (SS * SS)) as u8;
        *out = Rgba([r, g, bl, a]);
    }
    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::hsbadge::BADGES;

    fn alpha(img: &RgbaImage, x: u32, y: u32) -> u8 {
        img.get_pixel(x, y)[3]
    }

    #[test]
    fn every_catalogue_badge_has_a_picture_in_its_own_hue() {
        for b in &BADGES {
            let img = picture(&super::super::emojikey::mark(b.id), 16).unwrap();
            let [r, g, bl] = rgb(b.hue);
            let lit: Vec<_> = img.pixels().filter(|p| p[3] > 0).collect();
            assert!(lit.len() > 20, "{}: nearly empty", b.id);
            assert!(
                lit.iter().all(|p| p.0[..3] == [r, g, bl]),
                "{}: not its hue",
                b.id
            );
        }
    }

    #[test]
    fn the_shapes_are_told_apart_by_what_they_cover() {
        let at = |id: &str| picture(&super::super::emojikey::mark(id), 16).unwrap();
        // a filled shape holds its centre, the hollow diamond does not
        assert_eq!(alpha(&at("plus_3m"), 8, 8), 255);
        assert_eq!(alpha(&at("plus_1m"), 8, 8), 0);
        assert!(alpha(&at("plus_1m"), 8, 3) > 0, "its outline is there");
        // a diamond and a star of one hue are not the same picture
        assert_ne!(at("plus_6m"), at("plus_12m"));
        // the circle leaves the corners, the square reaches nearer them
        assert_eq!(alpha(&at("early_supporter"), 2, 2), 0);
        assert!(alpha(&at("staff"), 3, 3) > 0);
        // the triangle points up: wide at the foot, a point at the top
        let up = at("ember");
        let row = |y| (0..16).filter(|&x| alpha(&up, x, y) > 0).count();
        assert!(row(3) < row(12), "{} vs {}", row(3), row(12));
    }

    #[test]
    fn an_emoji_or_an_unknown_id_is_not_ours() {
        assert!(picture("🔥", 16).is_none());
        assert!(picture(&super::super::emojikey::mark("nope"), 16).is_none());
        assert!(picture("", 16).is_none());
    }

    #[test]
    fn any_size_draws_inside_its_own_square() {
        for px in [0u16, 1, 7, 16, 32, 64, u16::MAX] {
            let img = picture(&super::super::emojikey::mark("plus_24m"), px).unwrap();
            let n = u32::from(px).clamp(MIN_PX, MAX_PX);
            assert_eq!(img.dimensions(), (n, n));
        }
    }
}
