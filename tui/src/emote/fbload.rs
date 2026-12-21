//! building console emotes off the main thread: decode, scale to the exact
//! pixel block the cells reserve, and pack into the device's own bytes once.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use super::fbpack::{pack_image, Format, PackedFrame};
use super::render::{
    aspect_for, composite_frames, fit_center, flatten_onto, frame_in, split_big, split_under,
    subsample, width_cells_in, MAX_FRAMES, MIN_DELAY_MS,
};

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
    // a big emote's key says so: the same stack, drawn BIG_H rows tall
    // on a stripe or a fill the picture is flattened onto the pixel its key names, as the console shows it
    let under = split_under(key).1;
    let (key, rows) = split_big(key);
    let block_h = rows as u32 * ch.max(1) as u32;
    // key is one url or a '\n'-joined overlay stack — composite_frames
    // handles both (base at the bottom, zero-width overlays on top).
    let frames = subsample(composite_frames(key, block_h)?, MAX_FRAMES);
    let (sw, sh) = frames[0].0.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    // width from the emote's REAL aspect — the old code stretched every emote
    // onto a fixed 3x2 block, so square emotes came out squashed and wide ones
    // came out mangled.
    let w_cells = width_cells_in(aspect_for(rows, sw, sh), cw, ch, rows);
    let (tw, th) = (w_cells as u32 * cw.max(1) as u32, block_h);
    let mut out = Vec::with_capacity(frames.len());
    let mut total_ms = 0u64;
    for (canvas, delay_ms) in frames {
        let delay_ms = delay_ms.max(MIN_DELAY_MS);
        total_ms += delay_ms as u64;
        let mut placed = fit_center(&canvas, tw, th);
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

/// the frame showing at `now_ms` and how many ms until it flips.
pub fn frame_at(frames: &[FbFrame], now_ms: u64, total_ms: u64) -> (usize, u64) {
    frame_in(frames.iter().map(|f| f.delay_ms), now_ms, total_ms)
}
