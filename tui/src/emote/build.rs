//! the loader threads: fetchers download a stack's layers, builders decode, composite, scale and encode them.

use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::Mutex;

use super::decode;
use super::kittycells::KittyPic;
use super::native::{centred_at, own_size, place, rung_factor};
use super::pixels::{
    alpha_over, cut_out, fit_center_in, sample_frame, stabilize_palette, subsample, width_cells_in,
};
use super::render::{
    aspect_for, is_mark_key, is_run_key, split_big, Built, Done, Fetched, FrameProto, Job, BADGE_H,
    MAX_FRAMES, MIN_DELAY_MS,
};
use super::stillkey::split_still;
use super::wrap::{
    end_without_newline, fix_tmux_passthrough, peel_iterm2_clear, unwrap_tmux_passthrough,
    SixelWrap,
};
use crate::http;
use heatsync_core::emote::Layer;
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use ratatui::layout::Rect;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::Resize;

/// emote CDNs serve fixed size tiers and the emote set hands us the smallest
/// (1x = 32px). that's pixel-perfect on an 8×16 cell but has to be UPSCALED —
/// i.e. blurred — on terminals with larger cells. pick the smallest tier that
/// covers `min_px`. None → the url shape is unknown, or 1x already covers it.
pub(super) fn source_url(url: &str, min_px: u32) -> Option<String> {
    if min_px <= 34 {
        return None; // 1x is 32px — already at or above the target
    }
    let swap = |from: &str, to: &str| {
        let s = url.replacen(from, to, 1);
        (s != url).then_some(s)
    };
    if url.contains("cdn.7tv.app") {
        let t = if min_px > 96 {
            "/4x"
        } else if min_px > 64 {
            "/3x"
        } else {
            "/2x"
        };
        return swap("/1x", t);
    }
    if url.contains("betterttv.net") {
        return swap("/1x", if min_px > 64 { "/3x" } else { "/2x" });
    }
    if url.contains("frankerfacez.com") {
        // ffz publishes 1, 2 and 4 only.
        let t = if min_px > 64 { "4" } else { "2" };
        return url.strip_suffix("/1").map(|s| format!("{s}/{t}"));
    }
    if url.contains("jtvnw.net") {
        let t = if min_px > 64 { "3.0" } else { "2.0" };
        return url.strip_suffix("/1.0").map(|s| format!("{s}/{t}"));
    }
    None
}

/// fetch an emote at a resolution that covers `min_px`, falling back to the url
/// we were given if the higher tier 404s or the host is unknown. with the bytes, how many times its 1x
/// the file that answered is (`None`: a logo, an emoji or a host whose rungs are not known).
fn fetch_at(url: &str, min_px: u32) -> Option<(Vec<u8>, Option<u32>)> {
    // a chatter's ffz badge carries its tile colour in its address: the file is asked for without it
    let url = super::plate::source(url);
    // a platform's logo is inside the binary, never downloaded
    if let Some(bytes) = super::logo::bytes(url) {
        return Some((bytes.to_vec(), None));
    }
    // an emoji under an overlay is made from the system's font, never downloaded
    if let Some(cluster) = heatsync_core::emoji::layer_cluster(url) {
        return Some((super::emojilayer::bytes(cluster, min_px)?, None));
    }
    if let Some(alt) = source_url(url, min_px) {
        if let Some(bytes) = http::image_bytes(&alt) {
            return Some((bytes, rung_factor(&alt)));
        }
    }
    Some((http::image_bytes(url)?, rung_factor(url)))
}

/// the next item off a queue the pool shares. the lock is held only while receiving: the holder
/// blocks on recv, takes one, releases, and works, so its siblings take the next ones. `None` once
/// the store is gone (the app is closing).
fn take<T>(queue: &Mutex<Receiver<T>>) -> Option<T> {
    queue.lock().ok()?.recv().ok()
}

/// one of the LOADERS fetchers: a job's layers, downloaded at the cdn tier its block needs
/// (`cell_h` pixels a row), handed on to the builders.
pub(super) fn fetcher(cell_h: u16, jobs: &Mutex<Receiver<Job>>, out: &SyncSender<Fetched>) {
    while let Some(job) = take(jobs) {
        let (stack, rows) = split_big(&job.key);
        let (layers, rung) = fetch_stack(stack, u32::from(rows) * u32::from(cell_h.max(1)));
        if out
            .send(Fetched {
                key: job.key,
                layers,
                rung,
            })
            .is_err()
        {
            return;
        }
    }
}

/// one of the few builders: decode, composite, scale and encode what a fetcher brought.
pub(super) fn builder(
    picker: &Picker,
    fetched: &Mutex<Receiver<Fetched>>,
    done: &Sender<Done>,
    wrap: SixelWrap,
) {
    // a sixel pixel is on or off: the see-through ones are cut out so the cell's own colour shows
    // (see `cut_out`). kitty and iterm2 blend alpha themselves.
    let flatten = picker.protocol_type() == ProtocolType::Sixel;
    while let Some(Fetched { key, layers, rung }) = take(fetched) {
        let (_, rows) = split_big(&key);
        let built = if is_run_key(&key) {
            layers.and_then(|l| compose_run(picker, l, flatten, wrap))
        } else if let Some((_, cols, rows)) = split_still(&key) {
            layers
                .and_then(composite_fetched)
                .and_then(|frames| still(picker, frames, (cols, rows), flatten, wrap))
        } else if is_mark_key(&key) {
            layers
                .and_then(composite_fetched)
                .and_then(|frames| encode_mark(picker, frames, flatten, wrap))
        } else {
            layers
                .and_then(|l| composite_native(l, rung))
                .and_then(|(frames, own)| encode_native(picker, frames, own, rows, flatten, wrap))
        };
        if done.send(Done { key, built }).is_err() {
            return;
        }
    }
}

/// fetch + decode + composite a stack into RGBA frames (base at the bottom,
/// overlays on top), driven by the longest-animating layer, each layer with
/// the effects its key line carries (`#codes@hue` — see core's stack keys).
/// `key` is layer urls joined by '\n'; `min_px` is the pixel size the caller
/// will render at, used to pick a CDN size tier that never needs upscaling. no
/// encoding — the builders do the same in two halves; shared by the framebuffer tier and the
/// render-test harness. any fetch/decode failure → None.
pub fn composite_frames(key: &str, min_px: u32) -> Option<Vec<(RgbaImage, u32)>> {
    Some(composite_own(key, min_px)?.0)
}

/// [`composite_frames`] and the emote's own 1x size in pixels when it has one (see [`composite_native`]).
pub fn composite_own(key: &str, min_px: u32) -> Option<Composed> {
    let (layers, rung) = fetch_stack(key, min_px);
    composite_native(layers?, rung)
}

/// a stack's layers with their bytes.
type Stack = Vec<(Layer, Vec<u8>)>;

/// frames with their delays, and the own size `(w, h)` in pixels of a plain picture from a known rung.
pub type Composed = (Vec<(RgbaImage, u32)>, Option<(u32, u32)>);

/// every layer of a stack with its bytes: the network half of [`composite_frames`]. with them the rung of the
/// file when the stack is one plain picture (no overlay, no effect, no tint), else `None`: only that one is
/// drawn at its own size, the rest fill their block.
fn fetch_stack(key: &str, min_px: u32) -> (Option<Stack>, Option<u32>) {
    let specs = heatsync_core::emote::split_key(key);
    let plain = specs.len() == 1 && specs[0].fx.is_empty() && specs[0].hue.is_none();
    let mut rung = None;
    let layers = specs
        .into_iter()
        .map(|spec| {
            let (bytes, f) = fetch_at(&spec.url, min_px)?;
            rung = f;
            Some((spec, bytes))
        })
        .collect();
    (layers, rung.filter(|_| plain))
}

/// [`composite_fetched`], and the own size of a plain picture whose file has a known rung: the first
/// decoded frame over that rung.
fn composite_native(fetched: Vec<(Layer, Vec<u8>)>, rung: Option<u32>) -> Option<Composed> {
    let frames = composite_fetched(fetched)?;
    let own = rung.and_then(|f| frames.first().map(|(img, _)| own_size(img.dimensions(), f)));
    Some((frames, own))
}

/// decode, effects and composite: the cpu half of [`composite_frames`].
fn composite_fetched(fetched: Vec<(Layer, Vec<u8>)>) -> Option<Vec<(RgbaImage, u32)>> {
    let mut layers: Vec<decode::Decoded> = Vec::new();
    for (spec, bytes) in fetched {
        let mut layer = decode::decode(&bytes).ok()?;
        for f in &mut layer.frames {
            super::plate::behind(&spec.url, &mut f.img);
        }
        // each layer carries its own effects — applied BEFORE compositing, so
        // `Kappa RainTime ffzX` flips the overlay and leaves the base alone.
        // geometry on an overlay is undone by the resize onto the base canvas.
        if !spec.fx.is_empty() || spec.hue.is_some() {
            let frames = layer
                .frames
                .into_iter()
                .map(|f| (f.img, f.delay_ms))
                .collect();
            layer.frames = super::fx::apply(frames, &spec.fx, spec.hue)
                .into_iter()
                .map(|(img, delay_ms)| decode::Frame { img, delay_ms })
                .collect();
            if layer.frames.is_empty() {
                return None;
            }
        }
        layers.push(layer);
    }
    if layers.is_empty() {
        return None;
    }
    // canvas = the base's height and the WIDEST layer's width: every layer is scaled to the base's
    // height at its own proportions and centred, so a wide overlay is whole over a narrow base and a
    // narrow overlay sits in the middle of a wide one. the cells the line reserves follow this width.
    let (_, th) = layers[0].frames.first()?.img.dimensions();
    let th = th.max(1);
    let mut wide = Vec::with_capacity(layers.len());
    for layer in &layers {
        wide.push(width_at(layer.frames.first()?.img.dimensions(), th));
    }
    let tw = wide.iter().copied().max().unwrap_or(1);
    let single = layers.len() == 1;
    let driver = layers
        .iter()
        .max_by_key(|l| l.frames.len())
        .expect("≥1 layer");
    let mut out = Vec::with_capacity(driver.frames.len());
    let mut t = 0u64;
    for df in &driver.frames {
        let canvas = if single {
            layers[0].frames[sample_frame(&layers[0].frames, t)]
                .img
                .clone()
        } else {
            let mut c = RgbaImage::new(tw, th);
            for (layer, w) in layers.iter().zip(&wide) {
                let f = &layer.frames[sample_frame(&layer.frames, t)];
                alpha_over(&mut c, &centred(&f.img, *w, tw, th));
            }
            c
        };
        out.push((canvas, df.delay_ms));
        t += df.delay_ms.max(MIN_DELAY_MS) as u64;
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// how wide a `(w, h)` picture is once scaled to height `th` at its own proportions.
fn width_at((w, h): (u32, u32), th: u32) -> u32 {
    if h == th {
        return w.max(1);
    }
    let w = (u64::from(w) * u64::from(th) + u64::from(h) / 2) / u64::from(h.max(1));
    // a sliver of a picture would make a canvas wider than any row
    w.clamp(1, u64::from(th) * 16) as u32
}

/// `img` scaled to height `th` (`w` wide), centred on a clear `tw`x`th` canvas.
fn centred(img: &RgbaImage, w: u32, tw: u32, th: u32) -> RgbaImage {
    let scaled;
    let img = if img.dimensions() == (w, th) {
        img
    } else {
        scaled = image::imageops::resize(img, w, th, FilterType::Lanczos3);
        &scaled
    };
    if w == tw {
        return img.clone();
    }
    let mut c = RgbaImage::new(tw, th);
    image::imageops::replace(&mut c, img, i64::from((tw - w) / 2), 0);
    c
}

/// a badge run (see `run_key`) as ONE picture: every badge decoded, its first frame scaled into its own
/// square slot exactly as a lone badge is, the slots side by side. the picture is as many badge slots wide
/// as the run has badges, so it covers the cells the slots reserve. a platform's logo at the front of the run
/// (`logo.rs`) takes its own width in whole cells, as it does alone, never a square slot. a badge that does not
/// decode fails the whole run (the layout then falls back to one picture per badge).
fn compose_run(
    picker: &Picker,
    fetched: Vec<(Layer, Vec<u8>)>,
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let tiles = run_tiles(&fetched, cw, ch)?;
    let cell_w = u32::from(cw.max(1));
    let strip = side_by_side(&tiles, cell_w, u32::from(ch.max(1)), cut);
    let w_cells = tiles
        .iter()
        .try_fold(0u16, |sum, (_, c)| sum.checked_add(*c))?;
    encode_cells(
        picker,
        vec![(strip, MIN_DELAY_MS)],
        BADGE_H,
        w_cells,
        cut,
        wrap,
    )
}

/// a run's pictures, each decoded to its first frame (a channel's own mod and vip art on its tile, see `plate`) with
/// the cells its slot takes: a logo its own width, a badge a square slot. a picture that does not decode fails the run.
fn run_tiles(fetched: &[(Layer, Vec<u8>)], cw: u16, ch: u16) -> Option<Vec<(RgbaImage, u16)>> {
    let slot = width_cells_in(1.0, cw, ch, BADGE_H);
    let mut tiles = Vec::with_capacity(fetched.len());
    for (spec, bytes) in fetched {
        let mut img = decode::decode(bytes).ok()?.frames.into_iter().next()?.img;
        // a logo on a filled row stands on its black square inside a run too
        super::plate::behind(&spec.url, &mut img);
        let cells = if super::logo::bytes(&spec.url).is_some() {
            let (w, h) = img.dimensions();
            if w == 0 || h == 0 {
                return None;
            }
            super::logo::cells_for(w as f32 / h as f32, cw, ch)
        } else {
            slot
        };
        tiles.push((img, cells));
    }
    Some(tiles)
}

/// a video's still (see `stillkey`): its picture fitted into exactly the `cols` x `rows` cells the layout
/// reserved before it was fetched, the play mark on it. one frame.
fn still(
    picker: &Picker,
    frames: Vec<(RgbaImage, u32)>,
    (cols, rows): (u16, u16),
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let (tw, th) = (
        u32::from(cols) * u32::from(cw.max(1)),
        u32::from(rows) * u32::from(ch.max(1)),
    );
    let first = frames.into_iter().next()?.0;
    let canvas = super::stillpic::canvas(&first, tw, th, cut);
    encode_cells(picker, vec![(canvas, MIN_DELAY_MS)], rows, cols, cut, wrap)
}

/// the tiles, each fitted and centred in a block of its own cells (`cell_w` pixels a cell, `h` tall), the blocks in a row.
fn side_by_side(tiles: &[(RgbaImage, u16)], cell_w: u32, h: u32, cut: bool) -> RgbaImage {
    let wide = |c: u16| u32::from(c) * cell_w;
    let mut strip = RgbaImage::new(tiles.iter().map(|(_, c)| wide(*c)).sum::<u32>().max(1), h);
    let mut x = 0i64;
    for (img, cells) in tiles {
        let tile = fit_center_in(img, wide(*cells), h, cut);
        image::imageops::replace(&mut strip, &tile, x, 0);
        x += i64::from(wide(*cells));
    }
    strip
}

/// scale every frame to exactly its `rows`-tall cell block, share one palette
/// across the animation, and encode to the terminal's inline-graphics protocol.
/// the frames' delays are kept as they are, so a big and a normal build of one
/// emote have the same timeline. any failure → None.
pub(super) fn encode(
    picker: &Picker,
    frames: Vec<(RgbaImage, u32)>,
    rows: u16,
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let frames = subsample(frames, MAX_FRAMES);
    let (sw, sh) = frames.first()?.0.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let w_cells = width_cells_in(aspect_for(rows, sw, sh), cw, ch, rows);
    encode_cells(picker, frames, rows, w_cells, cut, wrap)
}

/// [`encode`] for an emote with an own size: when it is smaller than its block, it is drawn at that size
/// centred, in the cells its pixels need, never stretched to the block (see `native::place`). one with no own
/// size, or as big as its block, is [`encode`]'s fit.
pub(super) fn encode_native(
    picker: &Picker,
    frames: Vec<(RgbaImage, u32)>,
    own: Option<(u32, u32)>,
    rows: u16,
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let Some((w_cells, size)) = own.and_then(|o| place(o, cw, ch, rows)) else {
        return encode(picker, frames, rows, cut, wrap);
    };
    let (tw, th) = (
        u32::from(w_cells) * u32::from(cw.max(1)),
        u32::from(rows) * u32::from(ch.max(1)),
    );
    let frames = subsample(frames, MAX_FRAMES)
        .into_iter()
        .map(|(f, ms)| (centred_at(&f, size, (tw, th), cut), ms))
        .collect();
    encode_cells(picker, frames, rows, w_cells, cut, wrap)
}

/// a platform's logo: one row tall, as wide in whole cells as its own shape says (never shrunk to match another, never stretched).
pub(super) fn encode_mark(
    picker: &Picker,
    frames: Vec<(RgbaImage, u32)>,
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let (sw, sh) = frames.first()?.0.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let w_cells = super::logo::cells_for(sw as f32 / sh as f32, cw, ch);
    encode_cells(picker, frames, super::logo::ROWS, w_cells, cut, wrap)
}

/// [`encode`] at a footprint of `w_cells` x `rows` cells.
pub(super) fn encode_cells(
    picker: &Picker,
    frames: Vec<(RgbaImage, u32)>,
    rows: u16,
    w_cells: u16,
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let block_h = rows as u32 * ch.max(1) as u32;
    let (tw, th) = (w_cells as u32 * cw.max(1) as u32, block_h);

    let mut canvases: Vec<RgbaImage> = frames
        .iter()
        .map(|(f, _)| fit_center_in(f, tw, th, cut))
        .collect();
    if cut {
        for c in &mut canvases {
            cut_out(c);
        }
        // sixel dithers per image — without a shared palette the static parts of
        // an animation shimmer. see stabilize_palette.
        stabilize_palette(&mut canvases);
    }

    let size = Rect::new(0, 0, w_cells, rows);
    let mut out = Vec::with_capacity(canvases.len());
    let mut total_ms = 0u64;
    for (canvas, (_, delay_ms)) in canvases.into_iter().zip(frames.iter()) {
        // the canvas is ALREADY exactly `size` in pixels, so this encodes without
        // resizing and the protocol's footprint is exactly `size` — no letterbox,
        // no surprise cell count.
        let mut proto = picker
            .new_protocol(DynamicImage::ImageRgba8(canvas), size, Resize::Fit(None))
            .ok()?;
        peel_iterm2_clear(&mut proto);
        end_without_newline(&mut proto);
        match wrap {
            SixelWrap::Passthrough => fix_tmux_passthrough(&mut proto),
            SixelWrap::Native => unwrap_tmux_passthrough(&mut proto),
            SixelWrap::Bare => {}
        }
        let kitty = match picker.protocol_type() {
            ProtocolType::Kitty => {
                let k = KittyPic::from_protocol(&proto, w_cells, rows)?;
                // the cells draw it from here on: the crate's own copy of the upload would only
                // double what the frame holds
                proto = Protocol::Halfblocks(Default::default());
                Some(k)
            }
            _ => None,
        };
        let delay_ms = (*delay_ms).max(MIN_DELAY_MS);
        total_ms += delay_ms as u64;
        out.push(FrameProto {
            proto,
            kitty,
            delay_ms,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(Built {
            frames: out,
            w_cells,
            total_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};
    use std::io::Cursor;

    fn png(img: &RgbaImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn run_of(colours: &[[u8; 4]]) -> Vec<(Layer, Vec<u8>)> {
        colours
            .iter()
            .enumerate()
            .map(|(i, c)| {
                (
                    heatsync_core::emote::split_key(&format!("u/b{i}")).remove(0),
                    png(&RgbaImage::from_pixel(36, 36, Rgba(*c))),
                )
            })
            .collect()
    }

    /// a badge run is ONE picture, as many badge slots wide as it has badges, one row tall.
    #[test]
    fn a_badge_run_is_one_picture_as_wide_as_its_slots() {
        let picker = super::super::render::test_picker();
        let built = compose_run(
            &picker,
            run_of(&[[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]]),
            true,
            SixelWrap::Bare,
        )
        .expect("a run of three badges composes");
        let slot = width_cells_in(1.0, 8, 16, BADGE_H);
        assert_eq!(built.w_cells, slot * 3);
        assert_eq!(built.frames.len(), 1, "one picture, not one per badge");
        assert!(
            compose_run(&picker, run_of(&[[1, 2, 3, 255]]), true, SixelWrap::Bare).is_some(),
            "even a lone badge builds"
        );
    }

    /// each badge sits in its own slot, in order, scaled as a lone badge is; one that is not a picture
    /// fails the whole run (the layout then falls back to a picture per badge).
    #[test]
    fn a_run_keeps_each_badge_in_its_own_slot_and_a_bad_one_fails_the_run() {
        let red = RgbaImage::from_pixel(36, 36, Rgba([255, 0, 0, 255]));
        let blue = RgbaImage::from_pixel(10, 5, Rgba([0, 0, 255, 255]));
        let strip = side_by_side(&[(red, 2), (blue, 2)], 8, 16, false);
        assert_eq!(strip.dimensions(), (32, 16));
        assert_eq!(*strip.get_pixel(8, 8), Rgba([255, 0, 0, 255]), "first slot");
        assert_eq!(
            *strip.get_pixel(24, 8),
            Rgba([0, 0, 255, 255]),
            "second slot"
        );
        assert_eq!(*strip.get_pixel(15, 8), Rgba([255, 0, 0, 255]), "no spill");
        assert_eq!(
            *strip.get_pixel(24, 0),
            Rgba([0, 0, 0, 0]),
            "a wide badge is centred in its slot, as a lone badge is"
        );
        let mut bad = run_of(&[[255, 0, 0, 255], [0, 0, 255, 255]]);
        bad[1].1 = b"not a picture".to_vec();
        let picker = super::super::render::test_picker();
        assert!(compose_run(&picker, bad, true, SixelWrap::Bare).is_none());
    }

    const FFZ_MOD: &str = "https://cdn.frankerfacez.com/room-badge/mod/id/62300805/v/34d671b9/2";

    /// a glyph on transparency, as ffz serves a channel's mod art: one white dot, the rest clear.
    fn glyph() -> Vec<u8> {
        let mut img = RgbaImage::from_pixel(36, 36, Rgba([0, 0, 0, 0]));
        img.put_pixel(18, 18, Rgba([255, 255, 255, 255]));
        png(&img)
    }

    /// a channel's own mod badge sits on twitch's mod green wherever its art is clear: alone (kitty, sixel, the
    /// framebuffer all build from this), and as a tile of a tmux run.
    #[test]
    fn a_channels_mod_badge_is_drawn_on_the_mod_green_square() {
        let green = Rgba([0x00, 0xad, 0x03, 255]);
        let layers = heatsync_core::emote::split_key(FFZ_MOD);
        let frames =
            composite_fetched(layers.into_iter().zip([glyph()]).collect()).expect("a badge");
        let img = &frames[0].0;
        assert_eq!(img.dimensions(), (36, 36), "the badge's own size");
        for (x, y) in [(0, 0), (35, 0), (0, 35), (35, 35), (5, 20)] {
            assert_eq!(
                *img.get_pixel(x, y),
                green,
                "clear at {x},{y} shows the green"
            );
        }
        assert_eq!(
            *img.get_pixel(18, 18),
            Rgba([255, 255, 255, 255]),
            "the art on top"
        );

        let run = vec![
            (
                heatsync_core::emote::split_key("u/other").remove(0),
                glyph(),
            ),
            (heatsync_core::emote::split_key(FFZ_MOD).remove(0), glyph()),
        ];
        let tiles = run_tiles(&run, 8, 16).expect("a run");
        let strip = side_by_side(&tiles, 8, 16, true);
        let slot = u32::from(tiles[0].1) * 8;
        assert_eq!(
            *strip.get_pixel(1, 1),
            Rgba([0, 0, 0, 0]),
            "another badge stays clear"
        );
        assert_eq!(
            *strip.get_pixel(slot + 1, 1),
            green,
            "the mod badge's slot is the green square"
        );
        assert_eq!(
            *strip.get_pixel(slot + slot - 2, 14),
            green,
            "to its far corner"
        );
    }

    /// a platform's logo at the front of a run keeps its own width, not a badge's square: the run is the logo's
    /// cells plus a slot for each badge.
    #[test]
    fn a_logo_at_the_front_of_a_run_keeps_its_own_width() {
        let picker = super::super::render::test_picker();
        let url = super::super::logo::url(heatsync_core::Platform::Youtube);
        let mut run = run_of(&[[255, 0, 0, 255]]);
        run.insert(
            0,
            (
                heatsync_core::emote::split_key(url).remove(0),
                super::super::logo::bytes(url).expect("bundled").to_vec(),
            ),
        );
        let built =
            compose_run(&picker, run, true, SixelWrap::Bare).expect("logo and badge compose");
        let slot = width_cells_in(1.0, 8, 16, BADGE_H);
        let logo = super::super::logo::cells(heatsync_core::Platform::Youtube, 8, 16);
        assert!(logo > slot, "youtube's icon is wider than a badge's slot");
        assert_eq!(built.w_cells, logo + slot);
    }

    /// `Kappa fog0` is ONE picture: the overlay lies on the base, and where the overlay is see-through the
    /// base shows (the same composite the chat rows and the message box both draw).
    #[test]
    fn an_overlay_lies_on_its_base_and_its_clear_pixels_show_it() {
        let base = RgbaImage::from_pixel(32, 32, Rgba([255, 0, 0, 255]));
        // the overlay: clear on the left half, solid blue on the right
        let over = RgbaImage::from_fn(32, 32, |x, _| {
            if x < 16 {
                Rgba([0, 0, 0, 0])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let layers = heatsync_core::emote::split_key("u/Kappa\nu/fog0");
        let frames = composite_fetched(layers.into_iter().zip([png(&base), png(&over)]).collect())
            .expect("a stack composites");
        assert_eq!(frames.len(), 1, "one picture, not one per layer");
        let img = &frames[0].0;
        assert_eq!(img.dimensions(), (32, 32));
        assert_eq!(
            *img.get_pixel(4, 16),
            Rgba([255, 0, 0, 255]),
            "the base shows through"
        );
        assert_eq!(
            *img.get_pixel(28, 16),
            Rgba([0, 0, 255, 255]),
            "the overlay is on top"
        );
    }

    /// the stack's footprint is its WIDEST picture: a wide overlay on a narrow base keeps its own width
    /// (it was cut to the base's), and the base sits centred under it.
    #[test]
    fn a_wide_overlay_keeps_its_width_and_the_narrow_base_is_centred_under_it() {
        let base = RgbaImage::from_pixel(32, 32, Rgba([255, 0, 0, 255]));
        // 96 wide: solid blue at both ends, clear between
        let over = RgbaImage::from_fn(96, 32, |x, _| {
            if !(16..80).contains(&x) {
                Rgba([0, 0, 255, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let layers = heatsync_core::emote::split_key("u/Kappa\nu/band0");
        let frames = composite_fetched(layers.into_iter().zip([png(&base), png(&over)]).collect())
            .expect("a stack composites");
        let img = &frames[0].0;
        assert_eq!(
            img.dimensions(),
            (96, 32),
            "the widest picture sets the width"
        );
        assert_eq!(
            *img.get_pixel(4, 16),
            Rgba([0, 0, 255, 255]),
            "the overlay is whole"
        );
        assert_eq!(
            *img.get_pixel(92, 16),
            Rgba([0, 0, 255, 255]),
            "the overlay is whole"
        );
        assert_eq!(
            *img.get_pixel(48, 16),
            Rgba([255, 0, 0, 255]),
            "the base is centred"
        );
        assert_eq!(
            *img.get_pixel(20, 16),
            Rgba([0, 0, 0, 0]),
            "nothing left of the base"
        );
        assert_eq!(
            *img.get_pixel(76, 16),
            Rgba([0, 0, 0, 0]),
            "nothing right of the base"
        );
    }

    /// an overlay served as the biggest file (a 4x of a 96x32 emote is 384x128) is scaled to the base's height
    /// like any other: the stack is 96 wide, not 384.
    #[test]
    fn an_overlay_from_a_big_file_is_drawn_at_the_bases_height() {
        let base = RgbaImage::from_pixel(32, 32, Rgba([255, 0, 0, 255]));
        let over = RgbaImage::from_pixel(384, 128, Rgba([0, 0, 255, 255]));
        let layers = heatsync_core::emote::split_key("u/dogo\nu/lift0");
        let frames = composite_fetched(layers.into_iter().zip([png(&base), png(&over)]).collect())
            .expect("a stack composites");
        assert_eq!(frames[0].0.dimensions(), (96, 32));
    }

    /// and the other way round: a narrow overlay is centred on a wide base, at its own proportions.
    #[test]
    fn a_narrow_overlay_is_centred_on_a_wide_base() {
        let base = RgbaImage::from_pixel(96, 32, Rgba([255, 0, 0, 255]));
        let over = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 255, 255]));
        let layers = heatsync_core::emote::split_key("u/Wide\nu/dot0");
        let frames = composite_fetched(layers.into_iter().zip([png(&base), png(&over)]).collect())
            .expect("a stack composites");
        let img = &frames[0].0;
        assert_eq!(img.dimensions(), (96, 32));
        assert_eq!(
            *img.get_pixel(4, 16),
            Rgba([255, 0, 0, 255]),
            "the base shows at the sides"
        );
        assert_eq!(
            *img.get_pixel(48, 16),
            Rgba([0, 0, 255, 255]),
            "the overlay is in the middle"
        );
        assert_eq!(
            *img.get_pixel(20, 16),
            Rgba([255, 0, 0, 255]),
            "not stretched across the base"
        );
    }

    /// nl_kripp 12-30: `ouhh`, a 31x32 7tv emote, drew half size on a phone from its 1x file while the same
    /// emote, named another way, drew full. A picture here is built to its row's cells from its shape alone: the
    /// file's own pixels (the 1x or the 4x of the same emote) never change the footprint.
    #[test]
    fn an_emote_fills_its_rows_whatever_the_files_pixels() {
        let picker = super::super::render::test_picker();
        let load = |b: &[u8]| {
            image::load_from_memory(b)
                .expect("the real file")
                .to_rgba8()
        };
        let one = load(include_bytes!("../../tests/fixtures/ouhh-1x.webp"));
        let four = load(include_bytes!("../../tests/fixtures/ouhh-4x.webp"));
        assert_eq!(
            (one.dimensions(), four.dimensions()),
            ((31, 32), (124, 128))
        );
        for rows in [crate::emote::render::EMOTE_H, crate::emote::render::BIG_H] {
            let small = encode(
                &picker,
                vec![(one.clone(), 0)],
                rows,
                false,
                SixelWrap::Bare,
            )
            .expect("the 1x builds");
            let large = encode(
                &picker,
                vec![(four.clone(), 0)],
                rows,
                false,
                SixelWrap::Bare,
            )
            .expect("the 4x builds");
            assert_eq!(small.w_cells, large.w_cells, "{rows} rows: one footprint");
            assert_eq!(
                small.w_cells,
                width_cells_in(31.0 / 32.0, 8, 16, rows),
                "{rows} rows: its own shape"
            );
        }
    }

    /// a 20x20 emote (a 7tv 1x) is drawn at 20 pixels, centred in the cells its pixels need, in a block as tall as
    /// any other row: 3 cells of 8 across on a normal line, 5 on a big one. one as tall as its block, or one whose
    /// file has no known rung, fills the block as before.
    #[test]
    fn an_emote_smaller_than_its_block_spans_the_cells_its_pixels_need() {
        use crate::emote::render::{BIG_H, EMOTE_H};
        let picker = super::super::render::test_picker();
        let small = RgbaImage::from_pixel(20, 20, image::Rgba([255, 0, 0, 255]));
        let wide = |own, rows| {
            encode_native(
                &picker,
                vec![(small.clone(), 0)],
                own,
                rows,
                false,
                SixelWrap::Bare,
            )
            .expect("builds")
            .w_cells
        };
        assert_eq!(wide(Some((20, 20)), EMOTE_H), 3);
        assert_eq!(wide(Some((20, 20)), BIG_H), 5);
        assert_eq!(wide(None, EMOTE_H), width_cells_in(1.0, 8, 16, EMOTE_H));
        assert_eq!(
            wide(Some((32, 32)), EMOTE_H),
            width_cells_in(1.0, 8, 16, EMOTE_H)
        );
    }

    /// the block is the unit, not the device pixel: in 10x20 cells (a 40px block) a 32px emote fills it exactly as
    /// it did before native sizes, and a 20px one is 20/32 of it.
    #[test]
    fn a_32px_emote_fills_the_block_and_a_20px_one_is_20_32_of_it_in_any_cell() {
        use crate::emote::render::{BIG_H, EMOTE_H};
        #[allow(deprecated)] // the one constructor that never asks stdin
        let mut picker = Picker::from_fontsize((10, 20));
        picker.set_protocol_type(ProtocolType::Sixel);
        let img = |n| RgbaImage::from_pixel(n, n, image::Rgba([255, 0, 0, 255]));
        let cells = |n, own, rows| {
            encode_native(
                &picker,
                vec![(img(n), 0)],
                own,
                rows,
                false,
                SixelWrap::Bare,
            )
            .expect("builds")
            .w_cells
        };
        for rows in [EMOTE_H, BIG_H] {
            let filled = encode(&picker, vec![(img(32), 0)], rows, false, SixelWrap::Bare)
                .expect("the old fit")
                .w_cells;
            assert_eq!(filled, width_cells_in(1.0, 10, 20, rows), "{rows} rows");
            assert_eq!(
                cells(32, Some((32, 32)), rows),
                filled,
                "{rows} rows: as before"
            );
            assert_eq!(
                cells(128, Some((32, 32)), rows),
                filled,
                "{rows} rows: its 4x file"
            );
        }
        // 20px: 25px of a 40px block is 3 cells of 10; on a big line 50px of 80 is 5
        assert_eq!(cells(20, Some((20, 20)), EMOTE_H), 3);
        assert_eq!(cells(20, Some((20, 20)), BIG_H), 5);
    }

    /// a wide emote (`hiii`, 96x32, 3:1) is whole at any cell size: the width cap is 96 CSS px, three blocks' height,
    /// not a fixed eight cells. in 12x24 cells (a 48px block) it is 144px, 12 cells; in 8x16 the same 12. one twice as
    /// wide is capped there.
    #[test]
    fn a_wide_emote_is_as_wide_as_the_block_says_not_eight_cells() {
        use crate::emote::render::EMOTE_H;
        let wide = |cw: u16, ch: u16, w: u32, h: u32| {
            #[allow(deprecated)] // the one constructor that never asks stdin
            let mut picker = Picker::from_fontsize((cw, ch));
            picker.set_protocol_type(ProtocolType::Sixel);
            let img = RgbaImage::from_pixel(w, h, image::Rgba([255, 0, 0, 255]));
            encode_native(
                &picker,
                vec![(img, 0)],
                Some((96, 32)),
                EMOTE_H,
                false,
                SixelWrap::Bare,
            )
            .expect("builds")
            .w_cells
        };
        assert_eq!(wide(12, 24, 96, 32), 12);
        assert_eq!(wide(12, 24, 384, 128), 12, "its 4x file");
        assert_eq!(wide(8, 16, 96, 32), 12);
        assert_eq!(
            wide(12, 24, 960, 160),
            12,
            "a 6:1 one is capped at the same 144px"
        );
    }
}
