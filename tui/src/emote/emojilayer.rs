//! an emoji as the bottom layer of a stack: an overlay emote typed right after an emoji lays on it
//! (core's `segments`), so the stack's base is the emoji's own picture, from the system's colour emoji
//! font (emojifont.rs), not a download. it goes in as png bytes, so the one compositor every stack uses
//! (build.rs) takes it like any other layer. no font (or not linux) = no picture, and the stack falls
//! back to its words as any failed stack does.

#[cfg(any(target_os = "linux", test))]
use image::{ImageFormat, RgbaImage};
#[cfg(any(target_os = "linux", test))]
use std::io::Cursor;

/// `img` as png bytes: the form the compositor takes a layer in.
#[cfg(any(target_os = "linux", test))]
pub(super) fn png(img: &RgbaImage) -> Option<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// `img` on a transparent square as wide as its longer side, centred: the picture of an emoji is as wide as
/// the footprint of a square emote, so a line holding one is laid out the same whether it is loading or drawn.
#[cfg(any(target_os = "linux", test))]
fn square(img: RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == h {
        return img;
    }
    let side = w.max(h);
    let mut out = RgbaImage::new(side, side);
    image::imageops::replace(
        &mut out,
        &img,
        i64::from((side - w) / 2),
        i64::from((side - h) / 2),
    );
    out
}

/// no colour emoji font was found on this machine (asked once, by the first emoji that wanted one).
#[cfg(target_os = "linux")]
static NO_FONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// can this machine never draw an emoji as a picture (no font file to take it from, or not linux)? a row
/// then keeps its emoji as text and holds no picture slot for one. the tests lay rows out against a store
/// with no loaders: there the answer is always no, whatever machine they run on.
pub(crate) fn missing() -> bool {
    !cfg!(test) && font_gone()
}

#[cfg(target_os = "linux")]
fn font_gone() -> bool {
    NO_FONT.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(target_os = "linux"))]
fn font_gone() -> bool {
    true
}

/// the picture of `cluster`, `px` tall, as png bytes.
#[cfg(target_os = "linux")]
pub(super) fn bytes(cluster: &str, px: u32) -> Option<Vec<u8>> {
    use super::emojifont::Font;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    // found on the first emoji (never at start-up), found again when the file is replaced on disk
    static FONT: Mutex<Option<Option<Font>>> = Mutex::new(None);
    let mut held = FONT.lock().ok()?;
    if held
        .as_ref()
        .is_some_and(|f| f.as_ref().is_some_and(Font::stale))
    {
        *held = None;
    }
    let found = held.get_or_insert_with(super::emojifind::find);
    NO_FONT.store(found.is_none(), Ordering::Relaxed);
    let img = found
        .as_ref()?
        .picture(cluster, u16::try_from(px).unwrap_or(u16::MAX))?;
    png(&square(img))
}

#[cfg(not(target_os = "linux"))]
pub(super) fn bytes(_cluster: &str, _px: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::decode::decode;
    use image::Rgba;

    #[test]
    fn a_picture_goes_in_as_png_and_comes_out_of_the_emote_decoder_the_same() {
        let img = RgbaImage::from_fn(5, 3, |x, y| Rgba([x as u8 * 40, y as u8 * 70, 9, 255]));
        let back = decode(&png(&img).unwrap()).unwrap();
        assert_eq!(back.frames.len(), 1);
        assert_eq!(back.frames[0].img, img);
    }

    /// the whole path with the system's font: an emoji under an overlay is one picture the size of the
    /// emoji's own, with the overlay on it. no font on this machine = nothing to prove (the other test
    /// holds the encoding).
    #[cfg(target_os = "linux")]
    #[test]
    fn an_emoji_stack_composites_the_overlay_on_the_emojis_own_picture() {
        let emoji = "\u{1F306}";
        let Some(font) = crate::emote::emojifind::find() else {
            eprintln!("SKIPPED: no colour emoji font on this machine");
            return;
        };
        // the stack's emoji sits on a square canvas, as every emoji picture does
        let alone = square(font.picture(emoji, 40).unwrap());
        let key = format!("{}\nmock:hsFire", heatsync_core::emoji::layer_url(emoji));
        let frames = crate::emote::render::composite_frames(&key, 40).expect("a stack");
        let (img, _) = &frames[0];
        assert_eq!(img.dimensions(), alone.dimensions(), "the emoji's canvas");
        // the overlay changed the picture, and the emoji shows where the overlay is clear
        assert_ne!(img, &alone);
        let same = img
            .pixels()
            .zip(alone.pixels())
            .filter(|(a, b)| a == b)
            .count();
        assert!(
            same > 0 && same < alone.pixels().len(),
            "{same} of the emoji's pixels kept"
        );
        if let Ok(dir) = std::env::var("HS_DUMP_STACK") {
            img.save(std::path::Path::new(&dir).join("stack.png"))
                .unwrap();
            alone
                .save(std::path::Path::new(&dir).join("emoji.png"))
                .unwrap();
        }
    }
}
