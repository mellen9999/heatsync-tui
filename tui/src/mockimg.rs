//! the pictures of a `--mock` run, made here so a run with no network still shows emote rows: the demo's
//! own art by name (`mock:hsFire`, see `mockart`), and for the test scene `mock:sq:<0-6>` (a palette
//! square), `mock:wide` (3:1), `mock:band` (3:1, a frame round a clear middle) and `mock:spin` (two frames). a url the live feed hands out is never
//! `mock:`, so nothing outside `--mock` reaches this.

use image::codecs::gif::GifEncoder;
use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

/// the seven palette colours, as the app draws them.
const INKS: [[u8; 3]; 7] = [
    [255, 0, 0],
    [0, 255, 0],
    [255, 255, 0],
    [136, 136, 255],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
];

/// a solid block with a one-eighth white border, so a cut or a stretched picture shows.
fn block(w: u32, h: u32, ink: [u8; 3]) -> RgbaImage {
    let edge = (h / 8).max(1);
    RgbaImage::from_fn(w, h, |x, y| {
        let on = x < edge || y < edge || x >= w - edge || y >= h - edge;
        let c = if on { [255, 255, 255] } else { ink };
        Rgba([c[0], c[1], c[2], 255])
    })
}

/// a frame round a see-through middle: laid over a narrow picture, it shows how wide the stack is and
/// that the base under it sits in the centre.
fn band(w: u32, h: u32, ink: [u8; 3]) -> RgbaImage {
    let edge = (h / 4).max(1);
    RgbaImage::from_fn(w, h, |x, y| {
        let on = x < edge || y < edge || x >= w - edge || y >= h - edge;
        Rgba([ink[0], ink[1], ink[2], if on { 255 } else { 0 }])
    })
}

/// a test's slow cdn: how many ms a fetch is served late. 0 = off, every other url goes to the network as ever.
#[cfg(test)]
pub(crate) static LATE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// the clock tests share `LATE_MS` and the cache folder a test pins: one runs at a time, holding this.
#[cfg(test)]
pub(crate) static CLOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// while `LATE_MS` is set, every picture the loaders fetch is a palette square served that many ms late.
#[cfg(test)]
pub(crate) fn served_late(_url: &str) -> Option<Vec<u8>> {
    let ms = LATE_MS.load(std::sync::atomic::Ordering::Relaxed);
    (ms > 0).then(|| {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        bytes("mock:sq:2").expect("a palette square")
    })
}

/// the bytes behind a `mock:` url; None for any other.
pub(crate) fn bytes(url: &str) -> Option<Vec<u8>> {
    let what = url.strip_prefix("mock:")?;
    let mut out = Cursor::new(Vec::new());
    if let Some((frames, ms)) = crate::mockart::art(what) {
        if let [one] = &frames[..] {
            one.write_to(&mut out, ImageFormat::Png).ok()?;
        } else {
            let mut enc = GifEncoder::new(&mut out);
            for img in frames {
                let f = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1));
                enc.encode_frame(f).ok()?;
            }
            drop(enc);
        }
        return Some(out.into_inner());
    }
    if what == "spin" {
        let mut enc = GifEncoder::new(&mut out);
        for ink in [INKS[2], INKS[4]] {
            let f = Frame::from_parts(block(64, 64, ink), 0, 0, Delay::from_numer_denom_ms(400, 1));
            enc.encode_frame(f).ok()?;
        }
        drop(enc);
        return Some(out.into_inner());
    }
    let img = match what.split_once(':') {
        Some(("sq", n)) => block(64, 64, INKS[n.parse::<usize>().ok()? % INKS.len()]),
        None if what == "wide" => block(192, 64, INKS[5]),
        None if what == "band" => band(192, 64, INKS[2]),
        _ => return None,
    };
    img.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::decode::decode;

    #[test]
    fn the_three_pictures_decode_to_a_square_a_wide_and_two_frames() {
        let d = decode(&bytes("mock:sq:1").unwrap()).unwrap();
        assert_eq!(d.frames[0].img.dimensions(), (64, 64));
        assert_eq!(d.frames.len(), 1);
        let d = decode(&bytes("mock:wide").unwrap()).unwrap();
        assert_eq!(d.frames[0].img.dimensions(), (192, 64));
        let d = decode(&bytes("mock:band").unwrap()).unwrap();
        assert_eq!(d.frames[0].img.dimensions(), (192, 64));
        assert_eq!(
            d.frames[0].img.get_pixel(96, 32)[3],
            0,
            "the middle is clear"
        );
        let d = decode(&bytes("mock:spin").unwrap()).unwrap();
        assert_eq!(d.frames.len(), 2);
    }

    #[test]
    fn every_demo_emote_is_a_picture_and_the_moving_ones_move() {
        let mut moving = 0;
        for e in heatsync_core::mock::emotes() {
            let d = decode(&bytes(&e.url).unwrap_or_else(|| panic!("{} has no picture", e.name)))
                .unwrap_or_else(|_| panic!("{} does not decode", e.name));
            assert_eq!(d.frames[0].img.dimensions(), (64, 64), "{}", e.name);
            assert_eq!(d.frames.len() > 1, e.animated, "{}", e.name);
            moving += usize::from(e.animated);
            let drawn = d.frames[0].img.pixels().filter(|p| p.0[3] == 255).count();
            assert!(
                (600..3600).contains(&drawn),
                "{} draws {drawn} of 4096 pixels",
                e.name
            );
            for f in &d.frames {
                assert!(f.img.pixels().all(|p| p.0[3] == 0 || p.0[3] == 255));
            }
        }
        assert_eq!(moving, 3);
    }

    #[test]
    fn a_moving_demo_emote_differs_between_its_frames() {
        for name in ["hsFire", "hsWave", "hsParty"] {
            let d = decode(&bytes(&format!("mock:{name}")).unwrap()).unwrap();
            assert!(
                d.frames.windows(2).all(|w| w[0].img != w[1].img),
                "{name} repeats a frame"
            );
        }
    }

    #[test]
    fn a_url_off_the_network_is_not_ours() {
        assert!(bytes("https://cdn.example/x.png").is_none());
        assert!(bytes("mock:nope").is_none());
    }
}
