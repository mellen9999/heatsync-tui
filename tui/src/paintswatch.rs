//! the colours across a 7TV paint's picture, read once off the draw path. a picture paint carries no
//! colour in its data (only an address), and a terminal cell has one colour, so the picture is boiled down
//! to a left-to-right strip of colours: 7TV stretches it over the name (`100% 100%`), so a name's first
//! letter wears the picture's left edge and its last letter the right. one picture is read once for every
//! chatter who wears it, kept on disk with the emote pictures, and never fetched by a draw.

use std::io::Cursor;

use heatsync_core::paint::Paint;

/// colours in a strip: more than a long name has letters.
const COLS: usize = 16;
/// rows looked at per column (a picture is sampled, not read pixel by pixel).
const ROWS: u32 = 24;
/// the most memory a decode may use: a paint picture is a few hundred pixels, a hostile one is not.
const MAX_DECODE: u64 = 64 * 1024 * 1024;

/// what reading one picture came to.
#[derive(Debug)]
pub(crate) enum Read {
    Got(Paint),
    /// the picture is there but is no usable paint (not an image, all clear).
    Bad,
    /// the picture could not be fetched: ask again later.
    Offline,
}

/// fetch and read one picture. the address is 7TV's still first frame (`1x_static.webp`, which only an
/// animated paint has): the whole picture (`1x.webp`) is read first, and when it moves the paint is its
/// frames ([`film`]); when it does not, or the whole picture cannot be had, the still stands.
pub(crate) fn read(url: &str) -> Read {
    let whole = url
        .strip_suffix("/1x_static.webp")
        .and_then(|d| crate::http::image_bytes(&format!("{d}/1x.webp")));
    match whole.or_else(|| crate::http::image_bytes(url)) {
        None => Read::Offline,
        Some(b) => of_bytes(&b),
    }
}

/// what a picture's bytes make: the frames of one that moves, else the colours across the one still.
pub(crate) fn of_bytes(bytes: &[u8]) -> Read {
    if let Some(p) = film(bytes).and_then(|f| Paint::from_film(&f)) {
        return Read::Got(p);
    }
    strip(bytes)
        .and_then(|c| Paint::from_strip(&c))
        .map_or(Read::Bad, Read::Got)
}

/// frames read from a moving picture, at most: the rest of a longer one is not looked at.
const MAX_READ_FRAMES: usize = 256;

/// the frames of an animated webp: how long each shows (ms) and the colours across it, with how opaque each
/// is. `None` for a picture that does not move, is not a webp, or is too large to decode.
pub(crate) fn film(bytes: &[u8]) -> Option<Vec<(u32, Vec<[u8; 4]>)>> {
    use image::AnimationDecoder;
    use image::ImageDecoder;
    let mut dec = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = dec.dimensions();
    if !dec.has_animation() || w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE);
    dec.set_limits(limits).ok()?;
    let mut out = Vec::new();
    for f in dec.into_frames().take(MAX_READ_FRAMES) {
        let f = f.ok()?;
        let (n, d) = f.delay().numer_denom_ms();
        let ms = (u64::from(n) / u64::from(d.max(1))).min(u64::from(u32::MAX)) as u32;
        out.push((ms, columns(f.buffer())?));
    }
    Some(out)
}

/// the strip of colours across an image's bytes: each column's average, weighted by how opaque it is.
/// `None` for anything that is not an image, or an image with nothing visible in it.
pub(crate) fn strip(bytes: &[u8]) -> Option<Vec<[u8; 3]>> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE);
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let img = reader.decode().ok()?.to_rgba8();
    strip_of(&img)
}

/// each column of a frame: its average colour (weighted by how opaque it is) and how opaque it is, so a
/// column that is clear keeps its place, unlike [`strip`], which lets a clear one take its neighbour's colour.
fn columns(img: &image::RgbaImage) -> Option<Vec<[u8; 4]>> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let step = (h / ROWS).max(1);
    let mut sums = [[0u64; 4]; COLS];
    let mut seen = [0u64; COLS];
    for x in 0..w {
        let col = (x as usize * COLS / w as usize).min(COLS - 1);
        for y in (0..h).step_by(step as usize) {
            let [r, g, b, a] = img.get_pixel(x, y).0;
            let a = u64::from(a);
            sums[col][0] += u64::from(r) * a;
            sums[col][1] += u64::from(g) * a;
            sums[col][2] += u64::from(b) * a;
            sums[col][3] += a;
            seen[col] += 1;
        }
    }
    Some(
        sums.iter()
            .zip(seen)
            .map(|(s, n)| {
                let rgb = |c: usize| s[c].checked_div(s[3]).unwrap_or(0) as u8;
                [
                    rgb(0),
                    rgb(1),
                    rgb(2),
                    s[3].checked_div(n).unwrap_or(0) as u8,
                ]
            })
            .collect(),
    )
}

fn strip_of(img: &image::RgbaImage) -> Option<Vec<[u8; 3]>> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let step = (h / ROWS).max(1);
    let mut sums = [[0u64; 4]; COLS];
    for x in 0..w {
        let col = (x as usize * COLS / w as usize).min(COLS - 1);
        for y in (0..h).step_by(step as usize) {
            let [r, g, b, a] = img.get_pixel(x, y).0;
            let a = u64::from(a);
            sums[col][0] += u64::from(r) * a;
            sums[col][1] += u64::from(g) * a;
            sums[col][2] += u64::from(b) * a;
            sums[col][3] += a;
        }
    }
    let seen: Vec<Option<[u8; 3]>> = sums
        .iter()
        .map(|s| {
            (s[3] > 0).then(|| {
                [
                    (s[0] / s[3]) as u8,
                    (s[1] / s[3]) as u8,
                    (s[2] / s[3]) as u8,
                ]
            })
        })
        .collect();
    // a column with nothing in it takes its nearest neighbour's colour
    let first = seen.iter().position(Option::is_some)?;
    let mut out = Vec::with_capacity(COLS);
    let mut last = seen[first]?;
    for s in &seen {
        if let Some(c) = s {
            last = *c;
        }
        out.push(last);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageFormat, Rgba};

    fn png(w: u32, h: u32, px: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let img = ImageBuffer::from_fn(w, h, |x, y| Rgba(px(x, y)));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn a_picture_reads_left_to_right() {
        // red on the left half, blue on the right
        let b = png(64, 8, |x, _| {
            if x < 32 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let s = strip(&b).unwrap();
        assert_eq!(s.len(), COLS);
        assert_eq!(s[0], [255, 0, 0]);
        assert_eq!(s[COLS - 1], [0, 0, 255]);
        let p = Paint::from_strip(&s).unwrap();
        let c = p.colors(10);
        assert!(c[0][0] > 200 && c[9][2] > 200);
    }

    #[test]
    fn real_webp_files_read_lossy_and_lossless_the_way_7tv_serves_them() {
        // a red to blue ramp as cwebp wrote it, both ways (7tv's paint pictures are webp)
        for bytes in [
            &include_bytes!("../tests/fixtures/paint-lossy.webp")[..],
            &include_bytes!("../tests/fixtures/paint-lossless.webp")[..],
        ] {
            let s = strip(bytes).unwrap();
            assert_eq!(s.len(), COLS);
            assert!(s[0][0] > 200 && s[0][2] < 60, "{:?}", s[0]);
            assert!(
                s[COLS - 1][2] > 200 && s[COLS - 1][0] < 60,
                "{:?}",
                s[COLS - 1]
            );
        }
    }

    #[test]
    fn clear_pixels_do_not_dim_the_colour() {
        // half the pixels of every column are see-through: the colour of the rest is what is read
        let b = png(16, 16, |_, y| {
            if y % 2 == 0 {
                [10, 200, 30, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let s = strip(&b).unwrap();
        assert!(s.iter().all(|c| *c == [10, 200, 30]));
    }

    #[test]
    fn a_column_with_nothing_in_it_takes_its_neighbours_colour() {
        let b = png(
            32,
            4,
            |x, _| if x < 16 { [9, 9, 9, 255] } else { [0, 0, 0, 0] },
        );
        let s = strip(&b).unwrap();
        assert!(s.iter().all(|c| *c == [9, 9, 9]));
    }

    #[test]
    fn nothing_visible_and_not_an_image_are_none() {
        assert!(strip(&png(8, 8, |_, _| [1, 2, 3, 0])).is_none());
        assert!(strip(b"<html>not a picture</html>").is_none());
        assert!(strip(&[]).is_none());
    }

    #[test]
    fn a_huge_picture_is_refused_before_it_is_decoded() {
        // 5000 wide is past the cap: the header alone says no
        let b = png(5000, 1, |_, _| [1, 2, 3, 255]);
        assert!(strip(&b).is_none());
    }
}
