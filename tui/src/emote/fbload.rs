//! building console emotes off the main thread: decode, scale to the exact
//! pixel block the cells reserve, and pack into the device's own bytes once.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use super::fbpack::{pack_image, Format, PackedFrame};
use super::native::{centred_at, place};
use super::render::{
    aspect_for, composite_frames, composite_own, fit_center, flatten_onto, frame_in, split_big,
    split_under, subsample, width_cells_in, MAX_FRAMES, MIN_DELAY_MS,
};
use super::stillkey::split_still;

pub struct FbFrame {
    pub packed: Arc<PackedFrame>, // at the emote's cell footprint in pixels
    pub delay_ms: u32,
}

/// a built emote: frames already at their exact cell-block pixel size, plus
/// the footprint the layout needs to reserve.
pub struct Anim {
    pub frames: Vec<FbFrame>,
    pub w_cells: u16,
    pub total_ms: u64,
}

pub enum Entry {
    /// `fails`: how many loads of it failed before this one.
    Loading {
        fails: u8,
    },
    Ready(Anim),
    Failed(crate::emote::retry::Failed),
}

pub struct Job {
    pub url: String,
}

pub struct Done {
    pub url: String,
    pub anim: Option<Anim>,
}

pub fn loader(cw: u16, ch: u16, fmt: Format, jobs: Receiver<Job>, done: Sender<Done>) {
    for job in jobs {
        let anim = build(cw, ch, &fmt, &job.url);
        if done.send(Done { url: job.url, anim }).is_err() {
            return;
        }
    }
}

fn build(cw: u16, ch: u16, fmt: &Format, key: &str) -> Option<Anim> {
    if let Some((url, cols, rows)) = split_still(key) {
        return build_still(cw, ch, fmt, url, (cols, rows));
    }
    // a big emote's key says so: the same stack, drawn BIG_H rows tall
    // on a stripe or a fill the picture is flattened onto the pixel its key names, as the console shows it
    let under = split_under(key).1;
    let (key, rows) = split_big(key);
    let block_h = rows as u32 * ch.max(1) as u32;
    // key is one url or a '\n'-joined overlay stack — composite_frames
    // handles both (base at the bottom, zero-width overlays on top).
    let (frames, own) = composite_own(key, block_h)?;
    let frames = subsample(frames, MAX_FRAMES);
    let (sw, sh) = frames[0].0.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    // an emote smaller than its block is drawn at its own size, centred, in the cells its pixels need
    let fitted = own.and_then(|o| place(o, cw, ch, rows));
    // width from the emote's REAL aspect — the old code stretched every emote
    // onto a fixed 3x2 block, so square emotes came out squashed and wide ones
    // came out mangled.
    let w_cells = fitted.map_or_else(
        || width_cells_in(aspect_for(rows, sw, sh), cw, ch, rows),
        |(c, _)| c,
    );
    let (tw, th) = (w_cells as u32 * cw.max(1) as u32, block_h);
    let mut out = Vec::with_capacity(frames.len());
    let mut total_ms = 0u64;
    for (canvas, delay_ms) in frames {
        let delay_ms = delay_ms.max(MIN_DELAY_MS);
        total_ms += delay_ms as u64;
        let mut placed = match fitted {
            Some((_, size)) => centred_at(&canvas, size, (tw, th), false),
            None => fit_center(&canvas, tw, th),
        };
        if let Some(px) = under {
            flatten_onto(&mut placed, px);
        }
        out.push(FbFrame {
            packed: Arc::new(pack_image(fmt, &placed)),
            delay_ms,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(Anim {
            frames: out,
            w_cells,
            total_ms,
        })
    }
}

/// a video's still: its picture fitted into the block of cells the layout reserved, the play mark on it.
fn build_still(
    cw: u16,
    ch: u16,
    fmt: &Format,
    url: &str,
    (cols, rows): (u16, u16),
) -> Option<Anim> {
    let (tw, th) = (
        u32::from(cols) * u32::from(cw.max(1)),
        u32::from(rows) * u32::from(ch.max(1)),
    );
    let first = composite_frames(url, th)?.into_iter().next()?.0;
    let mut canvas = super::stillpic::canvas(&first, tw, th, false);
    // the console has no see-through: a sliver of letterbox is black
    flatten_onto(&mut canvas, [0, 0, 0]);
    Some(Anim {
        frames: vec![FbFrame {
            packed: Arc::new(pack_image(fmt, &canvas)),
            delay_ms: MIN_DELAY_MS,
        }],
        w_cells: cols,
        total_ms: u64::from(MIN_DELAY_MS),
    })
}

/// the frame showing at `now_ms` and how many ms until it flips.
pub fn frame_at(frames: &[FbFrame], now_ms: u64, total_ms: u64) -> (usize, u64) {
    frame_in(frames.iter().map(|f| f.delay_ms), now_ms, total_ms)
}
