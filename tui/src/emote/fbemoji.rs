//! console emoji pictures: built on their own thread from the system's colour
//! emoji font (emojifont.rs), packed into the device's bytes like an emote, and
//! kept in the same cache. the heatsync badges (hsmark.rs) ride the same path. their own thread, so an emoji never waits behind an
//! emote download; the font is found on the first emoji, never at start-up.
//!
//! chat is untrusted, and every new emoji sequence is a new key, so what they
//! hold is bounded here: pictures by bytes (oldest built goes first), and
//! sequences no font draws by count.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use image::RgbaImage;

use super::emojifind::find;
use super::emojifont::Font;
use super::emojikey;
use super::fbload::{Anim, Done, FbFrame, Job};
use super::fbpack::{pack_image, Format};
use super::pixels::{fit_center_in, flatten_onto};
use super::render::{split_under, MIN_DELAY_MS};

/// the emoji picture thread: one job at a time, the font found on the first.
pub fn loader(cw: u16, ch: u16, fmt: Format, jobs: Receiver<Job>, done: Sender<Done>) {
    let mut font: Option<Option<Font>> = None;
    for job in jobs {
        let anim = super::decode::guarded(|| {
            build(cw, ch, &fmt, &job.url, |c, px| {
                // a heatsync badge is drawn here, no font asked
                if let Some(img) = super::hsmark::picture(c, px) {
                    return Some(img);
                }
                // a font replaced on disk (an update) is found again, never read half-written
                if font
                    .as_ref()
                    .is_some_and(|f| f.as_ref().is_some_and(Font::stale))
                {
                    font = None;
                }
                font.get_or_insert_with(find).as_ref()?.picture(c, px)
            })
        });
        if done.send(Done { url: job.url, anim }).is_err() {
            return;
        }
    }
}

/// one emoji key → its picture at the exact pixel block its cells hold: `W` cells
/// (times the rows) wide, its rows tall, centred, edges blended onto what the
/// cells show (black, or a stripe's grey).
pub fn build(
    cw: u16,
    ch: u16,
    fmt: &Format,
    key: &str,
    picture: impl FnOnce(&str, u16) -> Option<RgbaImage>,
) -> Option<Anim> {
    let (cluster, rows) = emojikey::parse(key)?;
    let w_cells = emojikey::width(rows);
    let (tw, th) = (
        u32::from(w_cells) * u32::from(cw.max(1)),
        u32::from(rows) * u32::from(ch.max(1)),
    );
    let img = picture(cluster, u16::try_from(th).ok()?)?;
    let mut placed = fit_center_in(&img, tw, th, true);
    flatten_onto(&mut placed, split_under(key).1.unwrap_or([0, 0, 0]));
    Some(Anim {
        frames: vec![FbFrame {
            packed: Arc::new(pack_image(fmt, &placed)),
            delay_ms: MIN_DELAY_MS,
        }],
        w_cells,
        total_ms: u64::from(MIN_DELAY_MS),
    })
}

/// sequences no font draws kept at most: past it the oldest is asked again if seen again.
const MAX_MISSING: usize = 4096;

/// what the emoji in the cache hold, oldest first.
pub struct Ledger {
    built: VecDeque<(String, usize)>,
    bytes: usize,
    cap: usize,
    missing: VecDeque<String>,
}

impl Ledger {
    /// `cap`: picture bytes kept; [`Ledger::for_screen`] sizes it.
    pub fn new(cap: usize) -> Ledger {
        Ledger {
            built: VecDeque::new(),
            bytes: 0,
            cap,
            missing: VecDeque::new(),
        }
    }

    /// twice a screen of pixels, at least 16MB: a screen full of different emoji
    /// all fit, and a flood of new ones only pushes out the oldest.
    pub fn for_screen(fmt: &Format) -> Ledger {
        Ledger::new((fmt.xres * fmt.yres * fmt.bpp * 2).max(16 << 20))
    }

    /// a picture of `bytes` was built: the keys to drop from the cache to stay in budget.
    pub fn built(&mut self, key: &str, bytes: usize) -> Vec<String> {
        self.built.push_back((key.to_string(), bytes));
        self.bytes += bytes;
        let mut out = Vec::new();
        while self.bytes > self.cap && self.built.len() > 1 {
            let Some((k, b)) = self.built.pop_front() else {
                break;
            };
            self.bytes -= b;
            out.push(k);
        }
        out
    }

    /// a sequence had no picture: the key to drop, past the count.
    pub fn missing(&mut self, key: &str) -> Option<String> {
        self.missing.push_back(key.to_string());
        if self.missing.len() > MAX_MISSING {
            return self.missing.pop_front();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::fbpack::test_format;
    use image::Rgba;

    fn red(_: &str, px: u16) -> Option<RgbaImage> {
        Some(RgbaImage::from_pixel(
            u32::from(px) * 17 / 16,
            u32::from(px),
            Rgba([255, 0, 0, 255]),
        ))
    }

    #[test]
    fn an_emoji_fills_two_cells_for_each_row_it_is_tall() {
        let fmt = test_format(4);
        let a = build(8, 16, &fmt, &emojikey::key("🌇", 1), red).unwrap();
        assert_eq!(a.w_cells, 2);
        assert_eq!((a.frames[0].packed.w, a.frames[0].packed.h), (16, 16));
        let big = build(8, 16, &fmt, &emojikey::key("🌇", 2), red).unwrap();
        assert_eq!(big.w_cells, 4);
        assert_eq!((big.frames[0].packed.w, big.frames[0].packed.h), (32, 32));
        // the emotes' height: four cells, two rows; a big line's, eight and four
        let body = build(8, 16, &fmt, &emojikey::key("🌇", 2), red).unwrap();
        assert_eq!(body.w_cells, 4);
        assert_eq!((body.frames[0].packed.w, body.frames[0].packed.h), (32, 32));
        let giga = build(8, 16, &fmt, &emojikey::key("🌇", 4), red).unwrap();
        assert_eq!(giga.w_cells, 8);
        assert_eq!((giga.frames[0].packed.w, giga.frames[0].packed.h), (64, 64));
        // a cell twice as wide as tall still holds two cells: the picture is centred in them
        let wide = build(16, 16, &fmt, &emojikey::key("🌇", 1), red).unwrap();
        assert_eq!((wide.w_cells, wide.frames[0].packed.w), (2, 32));
    }

    #[test]
    fn no_picture_or_another_key_builds_nothing() {
        let fmt = test_format(4);
        assert!(build(8, 16, &fmt, &emojikey::key("🌇", 1), |_, _| None).is_none());
        assert!(build(8, 16, &fmt, "u/Kappa", red).is_none());
    }

    #[test]
    fn the_oldest_pictures_go_first_and_the_budget_holds() {
        let mut l = Ledger::new(100);
        assert!(l.built("a", 40).is_empty());
        assert!(l.built("b", 40).is_empty());
        assert_eq!(l.built("c", 40), vec!["a".to_string()]);
        assert!(l.bytes <= 100);
        // one picture bigger than the budget is still kept, alone
        assert_eq!(l.built("huge", 500), vec!["b".to_string(), "c".to_string()]);
        assert_eq!(l.built.len(), 1);
    }

    #[test]
    fn a_flood_of_sequences_no_font_draws_stays_bounded() {
        let mut l = Ledger::new(1 << 20);
        let dropped = (0..MAX_MISSING + 10)
            .filter_map(|i| l.missing(&format!("k{i}")))
            .count();
        assert_eq!(dropped, 10);
        assert_eq!(l.missing.len(), MAX_MISSING);
    }

    #[test]
    fn the_budget_is_twice_the_screen_with_a_floor() {
        let fmt = test_format(4);
        assert_eq!(Ledger::for_screen(&fmt).cap, 16 << 20);
        let big = Format {
            xres: 3840,
            yres: 2160,
            line_len: 3840 * 4,
            ..fmt
        };
        assert_eq!(Ledger::for_screen(&big).cap, 3840 * 2160 * 4 * 2);
    }
}
