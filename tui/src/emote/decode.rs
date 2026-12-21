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

/// [`guard`] for work that yields an Option: a panic inside is a None (the console
/// tier's emoji pictures read a font file the person installed, not ours).
#[cfg(target_os = "linux")]
pub fn guarded<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    guard(|| f().ok_or_else(|| "nothing built".into())).ok()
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
                // a file names a background colour, but the format only hints at it: every browser
                // and libwebp's own animation decoder clear to see-through, and the decoder here
                // clears NOTHING unless it is told a colour, so each frame kept what the one before
                // it drew wherever it was see-through (the trail behind a moving emote).
                dec.set_background_color(image::Rgba([0, 0, 0, 0]))?;
                collect(dec)?
            } else {
                single(bytes)?
            }
        }
        _ => single(bytes)?,
    };
    if frames.is_empty() {
        return Err("decoded zero frames".into());
    }
    Ok(Decoded { frames })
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
        assert_eq!(d.frames[0].img.dimensions(), (8, 8));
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

    /// the lossless bitstream chunk of a picture (what an animation frame carries).
    fn vp8l(img: &RgbaImage) -> Vec<u8> {
        use image::codecs::webp::WebPEncoder;
        use image::ExtendedColorType;
        let mut buf = Vec::new();
        WebPEncoder::new_lossless(&mut buf)
            .encode(
                img.as_raw(),
                img.width(),
                img.height(),
                ExtendedColorType::Rgba8,
            )
            .unwrap();
        let mut at = 12;
        while at + 8 <= buf.len() {
            let n = u32::from_le_bytes(buf[at + 4..at + 8].try_into().unwrap()) as usize;
            if &buf[at..at + 4] == b"VP8L" {
                return buf[at + 8..at + 8 + n].to_vec();
            }
            at += 8 + n + (n & 1);
        }
        panic!("no VP8L chunk");
    }

    fn chunk(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut c = tag.to_vec();
        c.extend_from_slice(&(body.len() as u32).to_le_bytes());
        c.extend_from_slice(body);
        if body.len() % 2 == 1 {
            c.push(0);
        }
        c
    }

    fn le24(v: u32) -> [u8; 3] {
        [v as u8, (v >> 8) as u8, (v >> 16) as u8]
    }

    /// an animated webp the way an encoder writes one: a canvas, then frames that each cover a
    /// rectangle (`x`, `y`, picture) with their own dispose and blend flags. the file names an
    /// opaque white background, as the cdn's files do (a hint every browser ignores).
    fn animated_webp(canvas: (u32, u32), frames: &[(u32, u32, RgbaImage, bool, bool)]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        let mut vp8x = vec![0x12, 0, 0, 0];
        vp8x.extend_from_slice(&le24(canvas.0 - 1));
        vp8x.extend_from_slice(&le24(canvas.1 - 1));
        body.extend(chunk(b"VP8X", &vp8x));
        body.extend(chunk(b"ANIM", &[255, 255, 255, 255, 0, 0]));
        for (x, y, img, dispose, no_blend) in frames {
            let mut a = Vec::new();
            a.extend_from_slice(&le24(x / 2));
            a.extend_from_slice(&le24(y / 2));
            a.extend_from_slice(&le24(img.width() - 1));
            a.extend_from_slice(&le24(img.height() - 1));
            a.extend_from_slice(&le24(100));
            a.push(u8::from(*dispose) | (u8::from(*no_blend) << 1));
            a.extend(chunk(b"VP8L", &vp8l(img)));
            body.extend(chunk(b"ANMF", &a));
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    fn square(side: u32, px: [u8; 4]) -> RgbaImage {
        solid(side, side, px)
    }

    /// every frame is a lone 6x6 square somewhere on a 24x12 canvas and the picture says to
    /// dispose to background after each: so frame n shows its own square and nothing else.
    fn assert_only_its_own_square(frames: &[Frame], squares: &[(u32, u32)]) {
        assert_eq!(frames.len(), squares.len());
        for (f, (sx, sy)) in frames.iter().zip(squares) {
            for (x, y, px) in f.img.enumerate_pixels() {
                let inside = (*sx..*sx + 6).contains(&x) && (*sy..*sy + 6).contains(&y);
                assert_eq!(
                    px[3] == 255,
                    inside,
                    "pixel ({x},{y}) of the frame with its square at ({sx},{sy}) is {px:?}"
                );
            }
        }
    }

    #[test]
    fn a_webp_frame_that_disposes_to_background_leaves_no_trail() {
        // frames cover only their own square: the old square must be wiped, not kept
        let moves = [(0, 0), (6, 4), (14, 6)];
        let colours = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        let frames: Vec<_> = moves
            .iter()
            .zip(colours)
            .map(|((x, y), c)| (*x, *y, square(6, c), true, true))
            .collect();
        let d = decode(&animated_webp((24, 12), &frames)).unwrap();
        assert_only_its_own_square(&d.frames, &moves);
    }

    #[test]
    fn a_full_canvas_webp_frame_blends_onto_a_clear_canvas_after_dispose() {
        // each frame is the whole canvas, mostly see-through, one square drawn: with blending on,
        // what shows through is what the canvas holds, which dispose must have emptied
        let moves = [(0, 0), (6, 4), (14, 6)];
        let frames: Vec<_> = moves
            .iter()
            .map(|(sx, sy)| {
                let mut img = RgbaImage::new(24, 12);
                for y in *sy..*sy + 6 {
                    for x in *sx..*sx + 6 {
                        img.put_pixel(x, y, Rgba([200, 30, 30, 255]));
                    }
                }
                (0, 0, img, true, false)
            })
            .collect();
        let d = decode(&animated_webp((24, 12), &frames)).unwrap();
        assert_only_its_own_square(&d.frames, &moves);
    }

    #[test]
    fn a_webp_frame_that_keeps_the_last_picture_still_keeps_it() {
        // no dispose: the old square stays under the new one, that is the format
        let frames = vec![
            (0, 0, square(6, [255, 0, 0, 255]), false, false),
            (14, 6, square(6, [0, 255, 0, 255]), false, false),
        ];
        let d = decode(&animated_webp((24, 12), &frames)).unwrap();
        assert_eq!(d.frames[1].img.get_pixel(2, 2)[3], 255);
        assert_eq!(d.frames[1].img.get_pixel(16, 8)[3], 255);
    }

    /// 32x32, three opaque lossy frames (red 16x16 at 0,0; green at 8,4; blue at 16,16), each
    /// disposed to background and not blended. written by libwebp's own tools. the first
    /// decoder release that composited these cleared the wrong rectangle (a stride of 3 on a
    /// canvas of 4), so the old picture stayed.
    fn opaque_lossy_animation() -> Vec<u8> {
        let hex = concat!(
            "524946461401000057454250565038580a000000020000001f00001f0000414e494d06000000",
            "ffffffff0000414e4d46480000000000000000000f00000f0000640000015650382030000000",
            "d001009d012a1000100001402625a00274ba01f80003b000fef2eb7ffcd815cd73eff7ffd2e0",
            "fd2e0fd2e0ffd2900000414e4d464a0000000400000200000f00000f00006400000156503820",
            "32000000d001009d012a1000100001402625a00274ba01f80003b000fee9221ffbcf9fb9f3f7",
            "3e7fd19fff94fdf238fe471ffca04000414e4d46460000000800000800000f00000f00006400",
            "0001565038202e0000009001009d012a1000100001402625a00274ba00039800fefb55e3ffa5",
            "c1ffd2e0ffe9707fe9707f1bb2ce1ba40000",
        );
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn an_opaque_lossy_webp_frame_wipes_the_rectangle_it_disposed() {
        let d = decode(&opaque_lossy_animation()).unwrap();
        assert_eq!(d.frames.len(), 3);
        // frame 1 (green at 8,4): (2,2) was red in frame 0, outside green's rectangle now
        assert_eq!(d.frames[1].img.get_pixel(2, 2).0[..3], [0, 0, 0]);
        assert!(d.frames[1].img.get_pixel(12, 8)[1] > 200);
        // frame 2 (blue at 16,16): the green one is gone too
        assert_eq!(d.frames[2].img.get_pixel(10, 6).0[..3], [0, 0, 0]);
    }
}
