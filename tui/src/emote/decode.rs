//! emote frame decode — webp/gif/png → a flat list of rgba frames + delays.
//! pure-Rust (`image` crate), no libwebp/libgif C deps. static images decode to a
//! single frame; animated webp/gif expand to their real frames. the render layer
//! resizes to cell-pixel dims — decode stays terminal-agnostic and testable.

use std::io::Cursor;

use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};

type BoxErr = Box<dyn std::error::Error + Send + Sync>;

/// one decoded frame: pixels + how long to show it.
#[derive(Clone)]
pub struct Frame {
    pub img: RgbaImage,
    pub delay_ms: u32,
}

/// a fully decoded emote — one or more frames.
pub struct Decoded {
    pub frames: Vec<Frame>,
    /// native pixel dims (frame 0) — used by tests + future aspect handling.
    #[allow(dead_code)]
    pub width: u32,
    #[allow(dead_code)]
    pub height: u32,
}

impl Decoded {
    #[allow(dead_code)]
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
}

/// the longest side a decoded picture may declare. the download is capped in bytes (8 MiB), but a
/// few KB of gif or webp can declare a canvas of gigabytes: this refuses it before anything is made.
const MAX_SIDE: u32 = 2048;
/// every decoded frame together, in bytes of rgba (a hostile file's thousands of frames).
const MAX_BYTES: u64 = 128 << 20;
/// frames kept of one animation.
const MAX_FRAMES: usize = 1000;

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_SIDE);
    l.max_image_height = Some(MAX_SIDE);
    l.max_alloc = Some(MAX_BYTES);
    l
}

/// decode raw image bytes into frames. animated formats expand; everything else
/// is a single frame. a zero-delay animation frame is floored to 20ms so a
/// malformed emote can't spin the animator at infinite fps (bulletproof).
pub fn decode(bytes: &[u8]) -> Result<Decoded, BoxErr> {
    guard(|| decode_inner(bytes))
}

thread_local!(static DECODING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// run a decode so a panic inside it (untrusted bytes from strangers) becomes an
/// error — the emote shows as text — instead of taking the app down.
fn guard<T>(f: impl FnOnce() -> Result<T, BoxErr>) -> Result<T, BoxErr> {
    DECODING.with(|d| d.set(true));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    DECODING.with(|d| d.set(false));
    r.unwrap_or_else(|_| Err("decoder panicked".into()))
}

/// call once after the terminal hook is installed. a panic inside `guard` is
/// swallowed (no terminal restore, no stderr noise on the live screen); any
/// other panic runs the previous hook and, off the main thread, aborts as the
/// release profile used to — a dead worker must not leave a half-alive app on a
/// restored terminal.
pub fn install_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if DECODING.with(|d| d.get()) {
            return;
        }
        prev(info);
        if std::thread::current().name() != Some("main") {
            std::process::abort();
        }
    }));
}

fn decode_inner(bytes: &[u8]) -> Result<Decoded, BoxErr> {
    let fmt = image::guess_format(bytes)?;
    let frames = match fmt {
        ImageFormat::Gif => {
            let mut dec = GifDecoder::new(Cursor::new(bytes))?;
            dec.set_limits(limits())?;
            collect(dec)?
        }
        ImageFormat::WebP => {
            let mut dec = WebPDecoder::new(Cursor::new(bytes))?;
            dec.set_limits(limits())?;
            if dec.has_animation() {
                collect(dec)?
            } else {
                single(bytes)?
            }
        }
        _ => single(bytes)?,
    };
    let (width, height) = frames.first().map(|f| f.img.dimensions()).unwrap_or((0, 0));
    if frames.is_empty() {
        return Err("decoded zero frames".into());
    }
    Ok(Decoded {
        frames,
        width,
        height,
    })
}

fn single(bytes: &[u8]) -> Result<Vec<Frame>, BoxErr> {
    let mut r = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    r.limits(limits());
    let img = r.decode()?.to_rgba8();
    Ok(vec![Frame { img, delay_ms: 0 }])
}

fn collect<'a>(dec: impl AnimationDecoder<'a>) -> Result<Vec<Frame>, BoxErr> {
    let mut out = Vec::new();
    let mut bytes = 0u64;
    for f in dec.into_frames() {
        let f = f?;
        bytes += u64::from(f.buffer().width()) * u64::from(f.buffer().height()) * 4;
        if out.len() >= MAX_FRAMES || bytes > MAX_BYTES {
            return Err("animation too large".into());
        }
        let (num, den) = f.delay().numer_denom_ms();
        let ms = num.checked_div(den).unwrap_or(0);
        out.push(Frame {
            img: f.into_buffer(),
            delay_ms: ms.max(20), // floor: never spin faster than 50fps per frame
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame as IFrame, Rgba};

    fn solid(w: u32, h: u32, px: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba(px))
    }

    #[test]
    fn static_png_is_one_frame() {
        let mut buf = Vec::new();
        solid(8, 8, [255, 135, 0, 255])
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        let d = decode(&buf).unwrap();
        assert_eq!(d.frames.len(), 1);
        assert!(!d.animated());
        assert_eq!((d.width, d.height), (8, 8));
    }

    #[test]
    fn animated_gif_expands_to_all_frames() {
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            for px in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
                let frame =
                    IFrame::from_parts(solid(4, 4, px), 0, 0, Delay::from_numer_denom_ms(100, 1));
                enc.encode_frame(frame).unwrap();
            }
        }
        let d = decode(&buf).unwrap();
        assert_eq!(d.frames.len(), 3);
        assert!(d.animated());
        assert!(d.frames.iter().all(|f| f.delay_ms >= 20));
    }

    #[test]
    fn a_panicking_decode_is_an_error_and_the_app_lives() {
        let r: Result<(), BoxErr> = guard(|| panic!("hostile image"));
        assert_eq!(r.unwrap_err().to_string(), "decoder panicked");
        // the flag is cleared and the next decode works
        assert!(!DECODING.with(|d| d.get()));
        assert!(guard(|| Ok(7)).unwrap() == 7);
    }

    /// a one-pixel gif whose header declares a canvas of `side` x `side`.
    fn gif_declaring(side: u16, frames: usize) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            for _ in 0..frames {
                let f = IFrame::from_parts(
                    solid(1, 1, [9, 9, 9, 255]),
                    0,
                    0,
                    Delay::from_numer_denom_ms(100, 1),
                );
                enc.encode_frame(f).unwrap();
            }
        }
        // the logical screen size sits right after "GIF89a"
        buf[6..8].copy_from_slice(&side.to_le_bytes());
        buf[8..10].copy_from_slice(&side.to_le_bytes());
        buf
    }

    #[test]
    fn a_small_file_declaring_a_huge_canvas_is_refused_not_decoded() {
        let buf = gif_declaring(20_000, 1);
        assert!(buf.len() < 1024);
        let e = decode(&buf).err().expect("refused");
        assert!(e.to_string().to_lowercase().contains("limit"), "{e}");
    }

    #[test]
    fn a_canvas_at_the_cap_still_decodes() {
        assert!(decode(&gif_declaring(64, 1)).is_ok());
    }

    #[test]
    fn a_png_declaring_a_huge_canvas_is_refused() {
        let mut buf = Vec::new();
        solid(1, 1, [1, 2, 3, 255])
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        // ihdr width/height (bytes 16..24), then its crc over type + data (12..29) put right again
        buf[16..20].copy_from_slice(&40_000u32.to_be_bytes());
        buf[20..24].copy_from_slice(&40_000u32.to_be_bytes());
        let mut crc = !0u32;
        for b in &buf[12..29] {
            crc ^= u32::from(*b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
            }
        }
        buf[29..33].copy_from_slice(&(!crc).to_be_bytes());
        let e = decode(&buf).err().expect("refused");
        assert!(e.to_string().to_lowercase().contains("limit"), "{e}");
    }

    #[test]
    fn an_animation_past_the_frame_cap_is_refused() {
        let buf = gif_declaring(8, MAX_FRAMES + 1);
        let e = decode(&buf).err().expect("refused");
        assert!(e.to_string().contains("too large"), "{e}");
    }

    #[test]
    fn garbage_bytes_error_not_panic() {
        assert!(decode(b"not an image at all").is_err());
    }
}
