//! picture maths: fit and centre in a cell block, cut-out and flatten, one shared palette, frame timing.

use std::collections::HashMap;

use super::decode;
use super::render::{FrameProto, EMOTE_H, MIN_DELAY_MS, PALETTE_COLORS};
use image::imageops::FilterType;
use image::RgbaImage;

/// the frame showing at `now_ms` (cumulative-delay window, looping) and how many
/// ms remain before it flips. `(0, u64::MAX)` for a static image — nothing to
/// schedule.
pub(super) fn frame_at(frames: &[FrameProto], now_ms: u64, total_ms: u64) -> (usize, u64) {
    frame_in(frames.iter().map(|f| f.delay_ms), now_ms, total_ms)
}

/// [`frame_at`] over bare delays: the one copy of the cumulative-delay window, for every tier's
/// frame type and for the layer sampler.
pub(crate) fn frame_in(
    delays: impl ExactSizeIterator<Item = u32>,
    now_ms: u64,
    total_ms: u64,
) -> (usize, u64) {
    // a still picture, or every animation held on its first frame: nothing to schedule
    if delays.len() <= 1 || total_ms == 0 || super::switch::still() {
        return (0, u64::MAX);
    }
    let mut t = now_ms % total_ms;
    for (i, d) in delays.enumerate() {
        let d = d.max(MIN_DELAY_MS) as u64;
        if t < d {
            return (i, d - t);
        }
        t -= d;
    }
    (0, 1)
}

/// how wide, in cells, an emote of this aspect ratio should be so that it renders
/// at its true proportions in a terminal whose cells are `cw`×`ch` pixels. this is
/// the whole fix for "square emotes look squashed": cells are ~1:2, so a square
/// emote spanning EMOTE_H rows needs ≈ EMOTE_H·ch/cw columns, not a fixed 3.
pub(crate) fn width_cells(aspect: f32, cw: u16, ch: u16) -> u16 {
    width_cells_in(aspect, cw, ch, EMOTE_H)
}

/// [`width_cells`] for an emote `rows` cells tall (EMOTE_H, or BIG_H for a big one,
/// whose width cap grows with it).
pub(crate) fn width_cells_in(aspect: f32, cw: u16, ch: u16, rows: u16) -> u16 {
    let block_h = (rows as f32) * (ch.max(1) as f32);
    let want_px = block_h * aspect.max(0.01);
    (want_px / cw.max(1) as f32)
        .round()
        .clamp(1.0, f32::from(max_cells(cw, ch, rows))) as u16
}

/// widest an emote may get, in cells: 96 CSS px like the site's cap, and the block stands for 32 of them (see
/// `native::place`), so three blocks' worth of height, at most. a hostile 20:1 image can't eat the row, and a
/// 3:1 one like `hiii` is whole at any cell size. a big line's block is taller, so its cap is as many times wider.
pub(crate) fn max_cells(cw: u16, ch: u16, rows: u16) -> u16 {
    let px = 3 * u64::from(rows) * u64::from(ch.max(1));
    px.div_ceil(u64::from(cw.max(1)))
        .clamp(1, u64::from(u16::MAX)) as u16
}

/// scale `src` to fit inside `tw`×`th` preserving aspect, then CENTRE it on a
/// fully transparent canvas of exactly that size. two things matter here:
/// the output is always exactly the cell block in pixels (so the encoder does no
/// resizing of its own and the cell footprint is deterministic), and the image is
/// centred rather than shoved into the top-left with dead space below it.
pub(crate) fn fit_center(src: &RgbaImage, tw: u32, th: u32) -> RgbaImage {
    fit_center_in(src, tw, th, false)
}

/// `straight`: the scaling weighs colour by how opaque each pixel is, so an edge pixel keeps the
/// emote's own colour. a plain resize mixes in the colour of the see-through pixels beside it
/// (usually black), which draws a dark ring round a picture on any bright background.
pub(crate) fn fit_center_in(src: &RgbaImage, tw: u32, th: u32, straight: bool) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let mut canvas = RgbaImage::new(tw.max(1), th.max(1));
    if sw == 0 || sh == 0 {
        return canvas;
    }
    let ratio = (tw as f32 / sw as f32).min(th as f32 / sh as f32);
    let nw = ((sw as f32 * ratio).round() as u32).clamp(1, tw.max(1));
    let nh = ((sh as f32 * ratio).round() as u32).clamp(1, th.max(1));
    // Lanczos3 for downscales (crisp, and — unlike Nearest — stable frame to
    // frame, so a moving edge doesn't pop pixels on and off); Triangle when
    // enlarging, which stays smooth instead of ringing.
    let filter = if ratio < 1.0 {
        FilterType::Lanczos3
    } else {
        FilterType::Triangle
    };
    let scaled = if (nw, nh) == (sw, sh) {
        src.clone()
    } else if straight {
        resize_straight(src, nw, nh, filter)
    } else {
        image::imageops::resize(src, nw, nh, filter)
    };
    // replace, not overlay — copy alpha verbatim onto the empty canvas.
    image::imageops::replace(
        &mut canvas,
        &scaled,
        ((tw - nw) / 2) as i64,
        ((th - nh) / 2) as i64,
    );
    canvas
}

/// a resize in premultiplied colour, handed back as straight colour (see `fit_center_in`).
pub(super) fn resize_straight(src: &RgbaImage, nw: u32, nh: u32, filter: FilterType) -> RgbaImage {
    let mut pre = src.clone();
    for px in pre.pixels_mut() {
        let a = px[3] as u16;
        for c in 0..3 {
            px[c] = ((px[c] as u16 * a + 127) / 255) as u8;
        }
    }
    let mut out = image::imageops::resize(&pre, nw, nh, filter);
    for px in out.pixels_mut() {
        let a = px[3] as u32;
        if a == 0 {
            continue;
        }
        for c in 0..3 {
            px[c] = ((px[c] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    out
}

/// alpha-composite an rgba frame onto black (premultiply), making it opaque. the app no longer
/// draws sixel this way (see [`cut_out`]); `render-test` still measures it, so its numbers are of
/// the old opaque pipeline.
pub(crate) fn flatten_onto_black(img: &mut RgbaImage) {
    flatten_onto(img, [0, 0, 0]);
}

/// a sixel picture keeps its see-through pixels: the terminal leaves them alone (P2=1), so the cells'
/// own colour (a row's fill, a stripe, the terminal's own theme) shows through. a sixel pixel is on or
/// off, so a pixel more than half see-through is off and the rest are on, in their own colour (the
/// picture was scaled in straight colour, so an edge is no darker than the emote: no fringe on a light
/// background, and nothing here depends on what is behind the picture).
pub(crate) fn cut_out(img: &mut RgbaImage) {
    for px in img.pixels_mut() {
        if px[3] < 128 {
            *px = image::Rgba([0, 0, 0, 0]);
        } else {
            px[3] = 255;
        }
    }
}

/// the same, onto `bg`: a picture on a zebra stripe sits on the stripe, not in a black box.
pub(crate) fn flatten_onto(img: &mut RgbaImage, bg: [u8; 3]) {
    for px in img.pixels_mut() {
        let a = px[3] as u16;
        for c in 0..3 {
            px[c] = ((px[c] as u16 * a + bg[c] as u16 * (255 - a)) / 255) as u8;
        }
        px[3] = 255;
    }
}

/// pixels NeuQuant should see before it is allowed to start skipping any.
const TRAIN_PX: usize = 20_000;

/// NeuQuant's sampling factor: it learns the palette from a 1-in-N pixel
/// sample, so N trades quality for speed. a FIXED factor is the trap — it reads
/// as cheap on a photo and ruinous here, because an emote block is tiny (a 4x2
/// cell block is ~1.4k pixels, so a two-frame animation at 1-in-10 trains a
/// 200-colour palette on ~280 pixels and comes back banded and muddy). scale
/// the factor to the pixel count instead: small emotes train on everything,
/// long animations still get the order-of-magnitude skip they were given it for.
pub(super) fn train_factor(px: usize) -> i32 {
    (px / TRAIN_PX).clamp(1, 10) as i32
}

/// collapse every frame of ONE emote onto a single shared palette.
///
/// this is the anti-flash fix. sixel encoders pick a palette per image and
/// error-diffuse (dither) into it; run that independently on consecutive frames
/// of an animation and identical regions come out with different dither noise
/// every frame — the emote boils/shimmers even where nothing moves. quantising
/// all frames against one palette up front leaves the encoder with ≤256 exact
/// colors and ~zero diffusion error, so unchanged pixels encode identically and
/// only real motion changes on screen.
pub(crate) fn stabilize_palette(frames: &mut [RgbaImage]) {
    if frames.len() < 2 {
        return;
    }
    let total: usize = frames.iter().map(|f| f.as_raw().len()).sum();
    let mut sample: Vec<u8> = Vec::with_capacity(total);
    for f in frames.iter() {
        sample.extend_from_slice(f.as_raw());
    }
    if sample.is_empty() {
        return;
    }
    let nq = color_quant::NeuQuant::new(
        train_factor(sample.len() / 4),
        PALETTE_COLORS as usize,
        &sample,
    );
    let map = nq.color_map_rgba();
    // memoize color→palette lookups: index_of is a search per call, and an
    // animation repeats the same few hundred distinct colors across every
    // frame. one lookup per distinct color instead of one per pixel.
    let mut memo: HashMap<[u8; 4], [u8; 3]> = HashMap::new();
    for f in frames.iter_mut() {
        for px in f.pixels_mut() {
            let key = px.0;
            let rgb = *memo.entry(key).or_insert_with(|| {
                let i = nq.index_of(&key) * 4;
                if i + 2 < map.len() {
                    [map[i], map[i + 1], map[i + 2]]
                } else {
                    [key[0], key[1], key[2]]
                }
            });
            px.0 = [rgb[0], rgb[1], rgb[2], key[3]];
        }
    }
}

/// alpha-composite `over` onto `base` in place (standard src-over). both must be
/// the same dimensions. used to stack zero-width (overlay) emotes on their base.
pub(super) fn alpha_over(base: &mut RgbaImage, over: &RgbaImage) {
    for (b, o) in base.pixels_mut().zip(over.pixels()) {
        let oa = o[3] as u16;
        let ia = 255 - oa;
        for c in 0..3 {
            b[c] = ((o[c] as u16 * oa + b[c] as u16 * ia) / 255) as u8;
        }
        b[3] = (oa + b[3] as u16 * ia / 255) as u8;
    }
}

/// which frame of a decoded layer is showing at `t_ms` (cumulative-delay window,
/// looping) — lets overlay layers be sampled against the driver's timeline.
pub(super) fn sample_frame(frames: &[decode::Frame], t_ms: u64) -> usize {
    let total: u64 = frames
        .iter()
        .map(|f| f.delay_ms.max(MIN_DELAY_MS) as u64)
        .sum();
    frame_in(frames.iter().map(|f| f.delay_ms), t_ms, total).0
}

/// resample a long animation onto at most `max` frames, preserving total loop
/// duration — a 150-frame emote plays at the same speed on a third the handles.
pub(crate) fn subsample(frames: Vec<(RgbaImage, u32)>, max: usize) -> Vec<(RgbaImage, u32)> {
    if frames.len() <= max || max == 0 {
        return frames;
    }
    let total: u64 = frames.iter().map(|f| f.1.max(MIN_DELAY_MS) as u64).sum();
    let per = ((total / max as u64) as u32).max(MIN_DELAY_MS);
    let last = frames.len() - 1;
    let step = frames.len() as f64 / max as f64;
    let keep: Vec<usize> = (0..max)
        .map(|i| ((i as f64 * step).round() as usize).min(last))
        .collect();
    frames
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep.binary_search(i).is_ok())
        .map(|(_, f)| (f.0, per))
        .collect()
}
