//! emote image layer — lazy background load (fetch → decode → scale → encode
//! protocols off the render thread), a shared animation clock, and visible-only
//! draw. the render thread only ever blits already-built frames; a raid can't
//! stall it.
//!
//! tier: ratatui-image auto-detects (sixel on foot, kitty where present). a terminal that offers
//! only half-blocks gets text names instead (see `new`). we hand it decoded frames, so no image
//! codecs pulled here.
//!
//! three properties this module is responsible for:
//!   * DIMENSIONS — every emote is scaled to exactly its cell block in pixels and
//!     centred, so nothing is letterboxed into a corner, stretched, or upscaled
//!     from a too-small source. width is per-emote (real aspect), height uniform.
//!   * NO FLASH — frames of one emote share a single quantised palette, so the
//!     sixel encoder's error diffusion has nothing to diffuse and static regions
//!     encode byte-identically frame to frame (that shimmer IS the flashing).
//!     the draw budget freezes animation instead of blanking an emote.
//!   * FULL FPS — the event loop sleeps until the next frame boundary of the
//!     soonest-flipping emote, so playback runs at the emote's authored rate.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::blit::Blitter;
use super::build::{builder, fetcher};
use super::detect::{
    answer_is_trusted, cell_pixels, graphics_capable_env, kitty_placeholders_ok,
    terminal_says_sixel, tmux_outer_protocol, tmux_outer_protocol_live, tmux_outer_protocol_now,
};
use super::kittycells::KittyPic;
use super::lastrow::{self, LastRow};
use super::pixels::frame_at;
use super::wrap::{
    bg_sgr, in_place_payload, pane_offset, payload_at, under_colour, Around, Offset, SixelWrap,
    NO_OFFSET,
};
use heatsync_core::emote::Layer;
use ratatui::layout::Rect;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;

/// what stands between a frame and the pictures written again after tmux has drawn its own copies.
/// tmux reads a pane's output a piece at a time (4096 bytes at most: libevent's read, and a linux pty
/// hands over 4095) and draws what a piece made due before it reads the next; a picture that goes
/// around it is passed on the moment its last byte is read. so a picture right behind a frame could
/// end in the frame's own piece, be passed on first and then be drawn over by tmux's old copy. these
/// bytes are NUL, which tmux reads and drops: two pieces of them, and what follows is read after the
/// frame's piece was drawn. where that ever fails the old copy shows until the next frame of the
/// animation, which is what every frame did before.
const AFTER_TMUX: [u8; 8192] = [0; 8192];

// every name the rest of the program reaches through `render::` stays reachable here
pub use super::build::composite_frames;
// the console framebuffer's own-size read (linux only)
#[cfg(target_os = "linux")]
pub use super::build::composite_own;
pub use super::detect::tier_report;
pub(crate) use super::pixels::{
    fit_center, flatten_onto_black, stabilize_palette, width_cells, width_cells_in,
};
// the console framebuffer (linux only) and the zebra tests
#[cfg(any(target_os = "linux", test))]
pub(crate) use super::pixels::flatten_onto;
// frame_in: the framebuffer, and the settings tests on every system (animate_emotes=off)
#[cfg(any(target_os = "linux", test))]
pub(crate) use super::pixels::frame_in;
#[cfg(target_os = "linux")]
pub(crate) use super::pixels::subsample;
// what the unit tests below reach by name, `super::` paths in them included
#[cfg(test)]
use super::{build::*, decode, detect::*, pixels::*, wrap::*};
#[cfg(test)]
use image::{DynamicImage, RgbaImage};

/// inline emote height in cells. 2 rows so emotes read big; messages containing
/// a ready emote get EMOTE_H rows in the layout. WIDTH is per-emote — derived
/// from the emote's real aspect and the terminal's cell aspect — so a square
/// emote renders square and a wide one isn't crushed into a square hole.
pub const EMOTE_H: u16 = 2;
/// a big emote-only line's emote height in cells: EMOTE_H times the rule's scale.
pub const BIG_H: u16 = EMOTE_H * heatsync_core::only::BIG_SCALE;

/// the cache key of a stack drawn BIG: its own key plus a tag no url, effect
/// line or overlay can hold (a control byte; chat text never carries one). a big
/// emote is a separate image, encoded for 4 rows, that the one clock plays.
const BIG_TAG: &str = "\n\u{1}big";

pub(crate) fn big_key(key: &str) -> String {
    format!("{key}{BIG_TAG}")
}

/// a name badge's picture height in cells: one text row, so a line never grows for it.
pub const BADGE_H: u16 = 1;
/// the cache key of a badge picture: its url plus a tag no url can hold. a
/// badge is the same pipeline as an emote, built one row tall and always square.
const BADGE_TAG: &str = "\n\u{1}badge";

pub(crate) fn badge_key(url: &str) -> String {
    format!("{url}{BADGE_TAG}")
}

pub(crate) fn is_badge_key(key: &str) -> bool {
    let key = split_under(key).0;
    key.ends_with(BADGE_TAG) || key.ends_with(RUN_TAG) || key.ends_with(MARK_TAG)
}

/// the cache key of a platform's logo (`logo.rs`): its address plus a tag no url can hold. one row tall like a
/// badge, but built at the picture's own shape (a badge is always square), so youtube's wide icon is not shrunk
/// into a square slot.
const MARK_TAG: &str = "\n\u{1}mark";

pub(crate) fn mark_key(url: &str) -> String {
    format!("{url}{MARK_TAG}")
}

pub(crate) fn is_mark_key(key: &str) -> bool {
    split_under(key).0.ends_with(MARK_TAG)
}

/// the cache key of a badge RUN: the urls of every picture in a line's badge row, in order, one per line,
/// plus a tag no url can hold. inside tmux's own sixel one picture is far cheaper than one per badge (see
/// picbudget.rs): the run is built as ONE image, each badge in its own square slot side by side, so it is
/// exactly as wide as the slots it replaces and nothing moves.
const RUN_TAG: &str = "\n\u{1}run";

/// the run key for these badge pictures, or `None` for fewer than two (one badge is its own picture) or a
/// url that could be read as something else: the key is split on newlines.
pub(crate) fn run_key(urls: &[&str]) -> Option<String> {
    let fit = |u: &&str| !u.is_empty() && !u.starts_with('#') && !u.contains(['\n', '\u{1}']);
    (urls.len() >= 2 && urls.iter().all(fit)).then(|| format!("{}{RUN_TAG}", urls.join("\n")))
}

/// how many badges a run key joins (1 for any other key).
#[cfg(test)]
pub(crate) fn run_len(key: &str) -> u16 {
    match split_under(key).0.strip_suffix(RUN_TAG) {
        Some(urls) => urls.split('\n').count().min(usize::from(u16::MAX)) as u16,
        None => 1,
    }
}

pub(crate) fn is_run_key(key: &str) -> bool {
    split_under(key).0.ends_with(RUN_TAG)
}

/// the cache key of a picture drawn on a stripe or a fill: its own key plus a tag and the pixel it is
/// flattened onto (six hex digits), so it is its own image, flattened onto what the cells show instead of
/// black. only the tiers that cannot blend alpha (sixel, the console) ever ask for one. the pixel is in
/// the key, not read at build time, so a picture is always the one the key names.
const UNDER_TAG: &str = "\n\u{1}z";

pub(crate) fn under_key(key: &str, px: [u8; 3]) -> String {
    format!("{key}{UNDER_TAG}{:02x}{:02x}{:02x}", px[0], px[1], px[2])
}

/// a key's own part and the pixel its picture sits on (`None` = black, the key has no tag).
pub(crate) fn split_under(key: &str) -> (&str, Option<[u8; 3]>) {
    let n = key.len();
    if n >= UNDER_TAG.len() + 6 && key.is_char_boundary(n - 6) {
        let (head, hex) = key.split_at(n - 6);
        if let Some(base) = head.strip_suffix(UNDER_TAG) {
            if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                let c = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
                return (base, Some([c(0), c(2), c(4)]));
            }
        }
    }
    (key, None)
}

/// a cache key's own stack key and the rows it is drawn at.
pub(crate) fn split_big(key: &str) -> (&str, u16) {
    if let Some((url, _, rows)) = super::stillkey::split_still(key) {
        return (url, rows);
    }
    let key = split_under(key).0;
    if let Some(k) = key
        .strip_suffix(BADGE_TAG)
        .or(key.strip_suffix(RUN_TAG))
        .or(key.strip_suffix(MARK_TAG))
    {
        return (k, BADGE_H);
    }
    match key.strip_suffix(BIG_TAG) {
        Some(k) => (k, BIG_H),
        None => (key, EMOTE_H),
    }
}

/// the aspect a build lays its width out by: an emote's own, a badge's always
/// square — every badge slot is the same width, so nothing waits on a decode.
pub(crate) fn aspect_for(rows: u16, w: u32, h: u32) -> f32 {
    if rows == BADGE_H {
        1.0
    } else {
        w as f32 / h as f32
    }
}
/// frames kept per emote. longer animations are resampled onto this many slots
/// at the same total duration — bounds memory and terminal-side image handles
/// without changing playback speed.
pub(crate) const MAX_FRAMES: usize = 120;
/// total encoded frames held across all emotes; the LRU trims past this. also
/// caps how many image ids live in a kitty terminal at once.
const MAX_LIVE_FRAMES: usize = 6000;
/// and their bytes: a frame is ~7KB on an everyday font, but grows with the cell (a big font on a 4k
/// screen makes it several times that), so the frame count alone would let memory run to 100s of MB.
const MAX_LIVE_BYTES: usize = 48 << 20;
/// picture fetchers: downloads at once. a fetch is a wait on a cdn's round trip (150 to 200ms to 7tv's from the us
/// west coast) and no work of ours, so a room of 50 new emotes costs round trips divided by this: 8 was seven
/// of them, 16 is four. a browser opens as many to one host over h2. the cpu half of a load runs on a few
/// builders apart (see `EmoteStore::new`).
pub(crate) const LOADERS: usize = 16;
/// pictures a layout may note as missing between two pumps.
const MAX_WANTED: usize = 64;
/// graphics blits per draw. exceeding it FREEZES animation on the frames already
/// shown — it never blanks an emote (a blank frame is exactly the flash we're
/// removing). a raid still can't firehose the pty.
const DRAW_BUDGET: usize = 96;
/// per-frame delay floor (50fps ceiling) — matches decode's floor so a malformed
/// emote can't spin the animator.
pub(crate) const MIN_DELAY_MS: u32 = 20;
/// colors in the shared per-emote palette. under sixel's 256 with headroom.
pub(super) const PALETTE_COLORS: u32 = 200;

/// how a picture gets onto the screen (see `EmoteStore::pic_kind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PicKind {
    /// sixel: NBSP cells, the picture written after the text (blit.rs).
    Blit,
    /// kitty: placeholder cells in the buffer, the upload beside the frame.
    Cells,
    /// anything else goes through ratatui-image's own widget.
    Widget,
}

pub(super) struct FrameProto {
    pub(super) proto: Protocol,
    /// kitty tier: this frame as placeholder cells + its upload (see kittycells). `proto` is not drawn then.
    pub(super) kitty: Option<KittyPic>,
    pub(super) delay_ms: u32,
}

/// a fully built emote: its frames, its cell footprint, and its loop length.
struct Anim {
    frames: Vec<FrameProto>,
    w_cells: u16,
    total_ms: u64,
    /// last index actually drawn — what we freeze on when the budget runs out.
    shown: Cell<usize>,
    /// LRU stamp, bumped whenever the draw path touches this emote.
    used: Cell<u64>,
    /// what its frames hold, encoded (see `frame_bytes`).
    bytes: usize,
}

/// what one encoded frame holds in memory: the escape the terminal is sent.
fn frame_bytes(f: &FrameProto) -> usize {
    match (&f.kitty, &f.proto) {
        (Some(k), _) => k.bytes(),
        (None, Protocol::Sixel(s)) => s.data.len(),
        (None, Protocol::ITerm2(i)) => i.data.len(),
        // half blocks: a few bytes a cell
        (None, p) => {
            let a = p.area();
            usize::from(a.width) * usize::from(a.height) * 32
        }
    }
}

enum Entry {
    /// `fails`: how many loads of it failed before this one.
    Loading {
        fails: u8,
    },
    Ready(Anim),
    Failed(super::retry::Failed),
}

pub(super) struct Job {
    pub(super) key: String, // one url, or base+overlay urls joined by '\n' (a stack)
}
/// a job's layers with their bytes (`None`: a download failed), on the way to a builder.
pub(super) struct Fetched {
    pub(super) key: String,
    pub(super) layers: Option<Vec<(Layer, Vec<u8>)>>,
    /// how many times its 1x the file is, when the job is one plain picture from a cdn whose rungs are known.
    pub(super) rung: Option<u32>,
}
pub(super) struct Done {
    pub(super) key: String,
    pub(super) built: Option<Built>,
}
pub(super) struct Built {
    pub(super) frames: Vec<FrameProto>,
    pub(super) w_cells: u16,
    pub(super) total_ms: u64,
}

pub struct EmoteStore {
    proto: ProtocolType, // the detected inline-graphics protocol (for the tier readout)
    /// inside tmux the attached client can change at any time — detach from
    /// foot, reattach over mosh from a phone — and our frames are encoded for
    /// the protocol probed at startup. a watcher THREAD re-asks tmux every 2s
    /// and stores the answer here; the render thread only ever reads the flag,
    /// so the subprocess spawn can never hitch a frame.
    tmux: bool,
    /// tmux draws sixel itself (raw sixel in, tmux's own grid owns the pixels).
    native: bool,
    /// what this terminal does for a picture that ends on the screen's last row (see lastrow.rs).
    last_row: LastRow,
    /// tmux draws sixel itself and its pane would scroll for a picture on the last row, but passthrough is on:
    /// the box's picture (the one picture that reaches the last row) goes around tmux to the terminal, which
    /// does not scroll for it, and tmux's grid never holds it (see `blit`)
    box_around: bool,
    /// the frame being drawn is wrapped in synchronized output (see `frame_synced`)
    synced: Cell<bool>,
    /// pictures one frame may hold while it does (see picbudget.rs), asked of this tmux once at start
    cap: usize,
    outer_ok: Arc<AtomicBool>,
    /// where this pane's top-left cell sits on the OUTER terminal, packed
    /// (col << 16 | row); `NO_OFFSET` when unknown or the pane isn't visible.
    /// kept fresh by the watcher thread, which a resize wakes at once.
    pane_off: Arc<AtomicU32>,
    watcher: Option<thread::Thread>,
    /// the frame size the last blit saw — a change means the offset is stale.
    last_area: Cell<Rect>,
    /// footprint of a 1:1 emote in cells. the layout reserves this BEFORE an
    /// emote finishes loading, so nothing reflows when the image lands.
    square_w: u16,
    /// the same footprint for a big emote (4 rows tall).
    big_square_w: u16,
    /// a badge picture's width: square on one row.
    badge_w: u16,
    /// one cell in pixels (width, height), as the picker measured it.
    cell: (u16, u16),
    cache: HashMap<String, Entry>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    start: Instant,
    /// tests read this instead of `start`: a clock that only moves when a test moves it, so a stalled
    /// test thread cannot slide a picture onto another frame
    #[cfg(test)]
    pinned_ms: Cell<Option<u64>>,
    /// animation clock snapshotted once per draw, so every emote in a frame is
    /// sampled at the SAME instant (deterministic frame, exact flip scheduling).
    now_ms: Cell<u64>,
    /// the clock is held: a draw keeps every emote on the frame it shows, so a redraw the person asked for
    /// (a key's echo) or one in a window nobody looks at writes no animation frame (see `sched::moving_ok`).
    clock_held: Cell<bool>,
    /// soonest ms-to-flip among the animated emotes ACTUALLY DRAWN this frame,
    /// recorded by frame() as a free by-product of picking the frame index. this
    /// is what the event loop sleeps on — off-screen animations never wake it.
    next_flip_ms: Cell<u64>,
    // interior-mutable so frame() can run inside ratatui's immutable draw pass.
    budget_left: Cell<usize>,
    lru: Cell<u64>,
    /// LRU watermark at the start of the previous frame — anything touched
    /// since then was ON SCREEN, and eviction must never take it (reloading a
    /// visible emote is exactly the name↔image flicker we removed).
    frame_mark: Cell<u64>,
    live_frames: usize,
    live_bytes: usize,
    /// loads asked of the pools and not answered yet: the loop looks closer while a picture is on its way
    inflight: usize,
    /// pictures kept ready for a first tab (`warm`): the lru passes them by, the one who holds them bounds them
    held: HashSet<String>,
    /// sixel placements queued by this draw (see blit.rs).
    blit: RefCell<Blitter>,
    /// kitty uploads this draw needs the terminal to have before the frame's cells arrive.
    uploads: RefCell<Vec<String>>,
    /// pictures a layout found missing while it drew (it holds the store by `&`): asked for on the next
    /// `pump`, so a picture no one asked for ahead of time is never left a letter for good.
    wanted: RefCell<Vec<String>>,
}

/// the loader threads, started: jobs go in the one end, built pictures come out of the other.
fn start_pools(
    picker: &Picker,
    ch: u16,
    wrap: SixelWrap,
    loaders: usize,
) -> (Sender<Job>, Receiver<Done>) {
    let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
    let (done_tx, done_rx) = mpsc::channel::<Done>();
    // loads run off the render thread in two pools. joining a channel drops ~30 jobs at
    // once, each mostly a wait on a cdn (7tv's is ~180ms a round trip from the us west
    // coast, a long animation seconds): LOADERS fetchers download side by side. what they
    // bring is decoded, scaled and encoded by a few builders, so a passive-cooled box never
    // spins every core on decode, and the big frame buffers live on those few threads only.
    // a fetcher waits while LOADERS downloads already wait for a builder, so bytes never pile up.
    let jobs_rx = Arc::new(Mutex::new(jobs_rx));
    let (fetched_tx, fetched_rx) = mpsc::sync_channel::<Fetched>(loaders);
    let fetched_rx = Arc::new(Mutex::new(fetched_rx));
    let builders = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(2, 4);
    for _ in 0..loaders {
        let (rx, tx) = (Arc::clone(&jobs_rx), fetched_tx.clone());
        thread::spawn(move || fetcher(ch, &rx, &tx));
    }
    for _ in 0..builders {
        let (rx, tx) = (Arc::clone(&fetched_rx), done_tx.clone());
        let p = picker.clone();
        thread::spawn(move || builder(&p, &rx, &tx, wrap));
    }
    (jobs_tx, done_rx)
}

impl EmoteStore {
    /// probe the terminal for graphics support. `None` → no protocol (text only).
    /// must be called BEFORE raw mode / alt screen.
    ///
    /// we ONLY run the stdin capability query on terminals we know will answer
    /// it. Picker's query spawns a reader thread that, on a terminal that never
    /// responds (linux tty, dumb ssh, plain xterm), lingers blocked on stdin and
    /// steals our keypresses → a hang. so the environment names a terminal first; one that is
    /// called xterm and nothing more is asked the bounded device-attributes question instead
    /// (`da1`: one poll loop, no thread) and only a "sixel" answer lets the query run. any other
    /// terminal we can't positively identify as graphics-capable gets text mode.
    pub fn new() -> Option<EmoteStore> {
        if super::switch::names_only() {
            return None;
        }
        // build a Picker for the terminal's inline-graphics protocol. inside tmux
        // we must NOT run the stdio capability query: its reader thread lingers on
        // stdin and steals keypresses (dead keyboard). instead we learn the OUTER
        // terminal from tmux and the cell pixel size from an ioctl — both stdin-
        // free — and force the matching protocol. from_fontsize still reads the
        // env-detected is_tmux, so output is wrapped in tmux passthrough and
        // reaches the outer terminal intact.
        // the library switches tmux's passthrough on for this pane; note what it was, to put it back
        super::tmuxpass::remember();
        let picker = if std::env::var_os("TMUX").is_some() {
            let (proto, _) = tmux_outer_protocol()?;
            // deprecated upstream, but the only constructor that never queries stdin (see above)
            #[allow(deprecated)]
            let mut p = Picker::from_fontsize(cell_pixels()?);
            p.set_protocol_type(proto);
            p
        } else {
            // a terminal the environment names is trusted for whatever it then answers; one that only
            // said "sixel" when asked is trusted for sixel and nothing else (wezterm and contour also
            // answer the kitty query, and draw no unicode placeholders)
            let asked = !graphics_capable_env();
            if asked && !terminal_says_sixel() {
                return None;
            }
            let mut p = Picker::from_query_stdio().ok()?;
            if !answer_is_trusted(asked, p.protocol_type()) {
                return None;
            }
            // contour answers the kitty query but draws no unicode placeholders (a row of empty
            // boxes); its sixel is the picture it can draw
            if p.protocol_type() == ProtocolType::Kitty && !kitty_placeholders_ok() {
                p.set_protocol_type(ProtocolType::Sixel);
            }
            p
        };
        let proto = picker.protocol_type();
        // a terminal that only offers halfblocks renders emotes as blocky mush;
        // clean text names read better, so fall back to text in that case.
        if proto == ProtocolType::Halfblocks {
            return None;
        }
        let (cw, ch) = picker.font_size();
        let square_w = width_cells(1.0, cw, ch);
        let big_square_w = width_cells_in(1.0, cw, ch, BIG_H);
        let badge_w = width_cells_in(1.0, cw, ch, BADGE_H);
        let tmux = std::env::var_os("TMUX").is_some();
        // sixel through tmux needs its passthrough wrapper re-escaped before it
        // is a legal escape sequence at all — see fix_tmux_passthrough.
        // unless tmux owns sixel itself (see tmux_outer_protocol_now): then the
        // crate's wrapper is peeled off and tmux gets the plain sixel.
        let native = tmux
            && proto == ProtocolType::Sixel
            && tmux_outer_protocol_now().is_some_and(|o| o.is_some_and(|(_, n)| n));
        let wrap = match (tmux && proto == ProtocolType::Sixel, native) {
            (true, true) => SixelWrap::Native,
            (true, false) => SixelWrap::Passthrough,
            _ => SixelWrap::Bare,
        };
        let last_row = if tmux {
            let f = crate::tmuxenv::live().or_else(|| crate::tmuxenv::started().cloned());
            f.map_or(LastRow::Scrolls, |f| {
                lastrow::in_tmux(&f.termname, &f.termtype, native)
            })
        } else {
            let e = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
            let has = |k: &str| e(k).is_some();
            lastrow::bare(
                &e("TERM").unwrap_or_default(),
                &e("TERM_PROGRAM").unwrap_or_default(),
                has,
            )
        };
        // asked once, here, after the library switched the pane's passthrough on: never per key
        let box_around = native
            && last_row == LastRow::Scrolls
            && crate::tmuxenv::ask().is_some_and(|f| f.passes_pictures());
        let (jobs_tx, done_rx) = start_pools(&picker, ch, wrap, LOADERS);
        let outer_ok = Arc::new(AtomicBool::new(true));
        let pane_off = Arc::new(AtomicU32::new(NO_OFFSET));
        let mut watcher = None;
        if tmux {
            // the attached-client watcher. asking tmux means fork+exec — done on
            // the render thread that was a guaranteed frame hitch every TTL.
            let flag = Arc::clone(&outer_ok);
            let off = Arc::clone(&pane_off);
            let h = thread::spawn(move || loop {
                // no client attached → keep the last answer (nobody is looking).
                if let Some(o) = tmux_outer_protocol_live() {
                    let same = o.is_some_and(|(p, n)| {
                        p == proto && (n == native || proto != ProtocolType::Sixel)
                    });
                    flag.store(same, Ordering::Relaxed);
                }
                off.store(
                    pane_offset().map_or(NO_OFFSET, |(x, y)| u32::from(x) << 16 | u32::from(y)),
                    Ordering::Relaxed,
                );
                thread::park_timeout(Duration::from_secs(2));
            });
            watcher = Some(h.thread().clone());
        }
        Some(EmoteStore {
            proto,
            tmux,
            native,
            last_row,
            box_around,
            synced: Cell::new(true),
            cap: if native {
                crate::picbudget::ask_cap()
            } else {
                crate::picbudget::TMUX
            },
            outer_ok,
            pane_off,
            watcher,
            last_area: Cell::new(Rect::default()),
            square_w,
            big_square_w,
            badge_w,
            cell: (cw.max(1), ch.max(1)),
            cache: HashMap::new(),
            jobs: jobs_tx,
            done: done_rx,
            start: Instant::now(),
            #[cfg(test)]
            pinned_ms: Cell::new(None),
            now_ms: Cell::new(0),
            clock_held: Cell::new(false),
            next_flip_ms: Cell::new(u64::MAX),
            budget_left: Cell::new(DRAW_BUDGET),
            lru: Cell::new(0),
            frame_mark: Cell::new(0),
            live_frames: 0,
            live_bytes: 0,
            inflight: 0,
            held: HashSet::new(),
            blit: RefCell::new(Blitter::default()),
            uploads: RefCell::new(Vec::new()),
            wanted: RefCell::new(Vec::new()),
        })
    }

    /// the footprint a not-yet-loaded emote is laid out at: square, since most
    /// emotes are. reserving space up front is what stops the chat from jumping
    /// (and every sixel below from being re-emitted) as images arrive.
    pub fn square_cells(&self) -> u16 {
        self.square_w
    }

    /// [`Self::square_cells`] for a big emote, the width a decoded square one takes.
    pub fn big_square_cells(&self) -> u16 {
        self.big_square_w
    }

    /// the width every badge slot is, picture or letter.
    pub fn badge_cells(&self) -> u16 {
        self.badge_w
    }

    /// one cell in pixels, the size a video's still is laid out by.
    pub fn cell_px(&self) -> (u16, u16) {
        self.cell
    }

    /// can the terminal that is on screen RIGHT NOW display our frames?
    /// outside tmux the terminal can't change under us — always true. inside
    /// tmux the session outlives any one client: started from foot, later
    /// reattached over mosh from termux, the sixel/kitty escapes we emit reach
    /// a terminal that silently drops them and every emote is a blank hole.
    /// the watcher thread re-asks tmux every 2s and reports false while the
    /// outer terminal can't render the protocol our frames are encoded in —
    /// the caller then draws the text tier (emote names) instead. this read is
    /// a single atomic load: nothing here can stall a frame.
    pub fn usable(&self) -> bool {
        !self.tmux || self.outer_ok.load(Ordering::Relaxed)
    }

    /// is it safe to wrap frames in synchronized output? bare terminals: yes.
    /// tmux repaints the rows a sync frame wrote when it ends, which wipes passthrough
    /// images tmux can't see. images tmux owns are written again (see `cells_written`).
    pub fn sync_ok(&self) -> bool {
        !self.tmux || self.native
    }

    /// how many pictures a frame may hold at once: capped only where tmux keeps the sixel itself, at what
    /// this tmux's own limit allows (see picbudget.rs). passthrough pictures are the outer terminal's, which
    /// has no such cap.
    pub fn picture_cap(&self) -> Option<usize> {
        (self.tmux && self.native).then_some(self.cap)
    }

    /// a short label for the detected graphics protocol (startup tier readout).
    pub fn tier_label(&self) -> &'static str {
        match self.proto {
            ProtocolType::Sixel => "sixel",
            ProtocolType::Kitty => "kitty",
            ProtocolType::Iterm2 => "iterm2",
            ProtocolType::Halfblocks => "halfblocks",
        }
    }

    /// ensure an emote (or overlay stack) is being loaded (idempotent). `key` is a
    /// single url or base+overlay urls joined by '\n'. called during the tick. one
    /// that failed is loaded again once its wait is over (see `retry`).
    pub fn request(&mut self, key: &str) {
        self.request_at(key, Instant::now());
    }

    /// keep this picture built and ready, and ask for it if it is not: true when a load was started. a held
    /// picture is passed by the lru; whoever holds them bounds them (`held_bytes`) and lets them go (`unhold`).
    pub fn warm(&mut self, key: &str) -> bool {
        match self.cache.get(key) {
            // built already: held, nothing to load
            Some(Entry::Ready(_)) => {
                self.held.insert(key.to_string());
                false
            }
            // a picture a row is loading, or that failed for a row, is that row's: it is left as it is
            Some(_) => false,
            None => {
                self.held.insert(key.to_string());
                let started = self.request_at(key, Instant::now());
                // nothing could be sent (the loaders are gone): a warm leaves no failure behind either
                if !started {
                    self.cache.remove(key);
                    self.held.remove(key);
                }
                started
            }
        }
    }

    /// a held picture goes back to the ordinary rules.
    pub fn unhold(&mut self, key: &str) {
        self.held.remove(key);
    }

    /// is this picture held?
    #[cfg(test)]
    pub fn is_held(&self, key: &str) -> bool {
        self.held.contains(key)
    }

    /// what the held pictures that are built weigh, encoded.
    pub fn held_bytes(&self) -> usize {
        self.held
            .iter()
            .filter_map(|k| match self.cache.get(k) {
                Some(Entry::Ready(a)) => Some(a.bytes),
                _ => None,
            })
            .sum()
    }

    /// is this picture built (a draw would find it), without touching it for the lru?
    #[cfg(test)]
    pub fn is_ready(&self, key: &str) -> bool {
        matches!(self.cache.get(key), Some(Entry::Ready(_)))
    }

    /// true when a load was started.
    fn request_at(&mut self, key: &str, now: Instant) -> bool {
        let fails = match self.cache.get(key) {
            None => 0,
            Some(Entry::Failed(f)) => match f.due(now) {
                Some(n) => n,
                None => return false,
            },
            Some(_) => return false,
        };
        self.cache.insert(key.to_string(), Entry::Loading { fails });
        // if the loader thread died the send fails — mark failed, fall to text.
        if self
            .jobs
            .send(Job {
                key: key.to_string(),
            })
            .is_err()
        {
            self.cache.insert(
                key.to_string(),
                Entry::Failed(super::retry::Failed::for_good(now)),
            );
            false
        } else {
            self.inflight += 1;
            true
        }
    }

    /// a layout wants this picture and it is not asked for: noted, and asked for on the next `pump`.
    /// bounded, and nothing for a key the store already holds an entry for.
    pub fn want(&self, key: &str) {
        let mut w = self.wanted.borrow_mut();
        if w.len() < MAX_WANTED && !self.cache.contains_key(key) && !w.iter().any(|k| k == key) {
            w.push(key.to_string());
        }
    }

    /// did this picture's load fail (and is it not being tried again right now)?
    pub fn failed(&self, key: &str) -> bool {
        matches!(self.cache.get(key), Some(Entry::Failed(_)))
    }

    /// is a picture on its way (asked of the loaders, not answered)?
    pub fn loading(&self) -> bool {
        self.inflight > 0
    }

    /// drain finished loads into the cache. called on every pass of the loop. returns true
    /// if ≥1 emote finished loading (the caller forces a full re-emit — see below).
    pub fn pump(&mut self) -> bool {
        let wanted = std::mem::take(&mut *self.wanted.borrow_mut());
        for key in wanted {
            self.request(&key);
        }
        let mut loaded = false;
        let mut came = false;
        let stamp = self.lru.get();
        let now = Instant::now();
        while let Ok(d) = self.done.try_recv() {
            self.inflight = self.inflight.saturating_sub(1);
            // a warm's load that failed is nobody's failure: no count, no wait, no entry. a row that needs the
            // picture asks as if the warm had never been (and fails or loads on its own, on its own schedule)
            if d.built.as_ref().is_none_or(|b| b.frames.is_empty()) && self.held.remove(&d.key) {
                self.cache.remove(&d.key);
                loaded = true;
                continue;
            }
            let fails = match self.cache.get(&d.key) {
                Some(Entry::Loading { fails }) => *fails,
                _ => 0,
            };
            let entry = match d.built {
                Some(b) if !b.frames.is_empty() => {
                    let bytes = b.frames.iter().map(frame_bytes).sum();
                    self.live_frames += b.frames.len();
                    self.live_bytes += bytes;
                    came = true;
                    Entry::Ready(Anim {
                        frames: b.frames,
                        w_cells: b.w_cells,
                        total_ms: b.total_ms,
                        shown: Cell::new(0),
                        used: Cell::new(stamp),
                        bytes,
                    })
                }
                _ => Entry::Failed(super::retry::Failed::again_for(&d.key, fails, now)),
            };
            if let Some(Entry::Ready(old)) = self.cache.insert(d.key, entry) {
                // a re-request replacing itself
                self.live_frames -= old.frames.len();
                self.live_bytes -= old.bytes;
            }
            loaded = true;
        }
        // a picture came, so the network is up: the ones that failed are asked for now
        if came {
            for e in self.cache.values_mut() {
                if let Entry::Failed(f) = e {
                    f.wake();
                }
            }
        }
        if loaded {
            self.evict();
        }
        loaded
    }

    /// the held pictures are past either cap: their frames or their bytes.
    fn over(&self) -> bool {
        self.live_frames > MAX_LIVE_FRAMES || self.live_bytes > MAX_LIVE_BYTES
    }

    /// trim least-recently-drawn emotes until the held frames and bytes are back under
    /// budget. bounds our memory AND the number of images the terminal holds.
    /// emotes drawn since the last frame are exempt — evicting one would force
    /// a reload of something the user is looking at, which flashes its name
    /// while the image rebuilds. the soft cap can therefore be exceeded by at
    /// most one screenful.
    fn evict(&mut self) {
        if !self.over() {
            return;
        }
        let mark = self.frame_mark.get();
        let mut aged: Vec<(u64, String)> = self
            .cache
            .iter()
            .filter_map(|(k, e)| match e {
                Entry::Ready(a) if a.used.get() < mark && !self.held.contains(k) => {
                    Some((a.used.get(), k.clone()))
                }
                _ => None,
            })
            .collect();
        aged.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in aged {
            if !self.over() {
                break;
            }
            if let Some(Entry::Ready(a)) = self.cache.remove(&key) {
                self.live_frames -= a.frames.len();
                self.live_bytes -= a.bytes;
            }
        }
    }

    /// start a draw: snapshot the animation clock and reset the blit budget. every
    /// emote in this frame is then sampled at the same instant. the LRU watermark
    /// taken here is what marks "touched since last frame" = on screen.
    pub fn begin_frame(&self) {
        if !self.clock_held.get() {
            self.now_ms.set(self.clock_ms());
        }
        self.budget_left.set(DRAW_BUDGET);
        self.next_flip_ms.set(u64::MAX);
        self.frame_mark.set(self.lru.get());
    }

    /// hold the animation clock (or let it run again): while held, a draw samples every picture where the
    /// last one did, so no emote advances and nothing animated is written.
    pub fn hold_clock(&self, on: bool) {
        self.clock_held.set(on);
    }

    #[cfg(not(test))]
    fn clock_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    #[cfg(test)]
    fn clock_ms(&self) -> u64 {
        self.pinned_ms
            .get()
            .unwrap_or_else(|| self.start.elapsed().as_millis() as u64)
    }

    /// how long until the soonest-flipping emote DRAWN LAST FRAME changes frame.
    /// the event loop sleeps exactly this long, so on-screen animations run at
    /// their authored fps — while animated emotes in unfocused channels (still
    /// cached, never drawn) schedule nothing and cost nothing.
    pub fn next_flip_in(&self) -> Option<Duration> {
        let soonest = self.next_flip_ms.get();
        (soonest != u64::MAX).then(|| Duration::from_millis(soonest.max(1)))
    }

    /// this emote/stack's width in cells, or None if it isn't loaded yet. doubles
    /// as the readiness check — a caller that gets a width can lay it out.
    pub fn cells(&self, key: &str) -> Option<u16> {
        match self.cache.get(key) {
            Some(Entry::Ready(a)) => {
                self.touch(a);
                Some(a.w_cells)
            }
            _ => None,
        }
    }

    /// the protocol for this emote/stack's current animation frame. a ready emote
    /// ALWAYS yields a frame — when the blit budget is spent it yields the one
    /// already on screen (a frozen emote, never a blank hole).
    pub fn frame(&self, key: &str) -> Option<&Protocol> {
        let Some(Entry::Ready(a)) = self.cache.get(key) else {
            return None;
        };
        self.touch(a);
        let idx = if a.frames.len() == 1 {
            0
        } else {
            let left = self.budget_left.get();
            if left == 0 {
                // frozen, not skipped: retry at the fps floor so a burst that
                // exhausts the budget can't park animations on the data tick.
                self.next_flip_ms
                    .set(self.next_flip_ms.get().min(MIN_DELAY_MS as u64));
                a.shown.get().min(a.frames.len() - 1)
            } else {
                self.budget_left.set(left - 1);
                let (idx, flip_in) = frame_at(&a.frames, self.now_ms.get(), a.total_ms);
                self.next_flip_ms.set(self.next_flip_ms.get().min(flip_in));
                idx
            }
        };
        a.shown.set(idx);
        Some(&a.frames[idx].proto)
    }

    /// how the current frame of this emote reaches the screen.
    pub fn pic_kind(&self, key: &str) -> PicKind {
        let Some(Entry::Ready(a)) = self.cache.get(key) else {
            return PicKind::Widget;
        };
        let f = &a.frames[a.shown.get().min(a.frames.len() - 1)];
        match (&f.kitty, &f.proto) {
            (Some(_), _) => PicKind::Cells,
            (None, Protocol::Sixel(_) | Protocol::ITerm2(_)) => PicKind::Blit,
            _ => PicKind::Widget,
        }
    }

    /// kitty tier: fill `rect` with the current frame's placeholder cells, and queue its upload if the
    /// terminal has not had it yet. false when this emote has no kitty frame.
    pub fn paint_cells(&self, key: &str, buf: &mut ratatui::buffer::Buffer, rect: Rect) -> bool {
        let Some(Entry::Ready(a)) = self.cache.get(key) else {
            return false;
        };
        let Some(pic) = &a.frames[a.shown.get().min(a.frames.len() - 1)].kitty else {
            return false;
        };
        if let Some(up) = pic.take_transmit() {
            self.uploads.borrow_mut().push(up.to_owned());
        }
        pic.paint(buf, rect);
        true
    }

    /// the kitty uploads the draw just made needs, to be written BEFORE the frame's cells: a
    /// placeholder for a picture the terminal does not hold yet draws nothing until the next redraw.
    pub fn take_uploads(&self) -> Vec<String> {
        std::mem::take(&mut *self.uploads.borrow_mut())
    }

    /// are pictures written at the cursor, which the terminal then leaves on the row BELOW the picture?
    /// (sixel and iterm2. a picture that ends on the screen's last row has no row below it, so the terminal
    /// scrolls the whole screen to make one: nothing may end there. kitty draws cells, halfblocks a widget.)
    pub fn leaves_cursor_below(&self) -> bool {
        matches!(self.proto, ProtocolType::Sixel | ProtocolType::Iterm2)
    }

    /// does a picture that ends on the screen's last row scroll the whole screen on this terminal (see
    /// lastrow.rs)? then nothing is drawn there, and the box stands one row taller with its picture
    /// above the text row (`draw::lifts`). kitty draws cells and halfblocks a widget: never.
    pub fn scrolls_on_last_row(&self) -> bool {
        self.leaves_cursor_below() && self.last_row == LastRow::Scrolls
    }

    /// does the box stand one row taller, its picture above the text row (`draw::lifts`)? where a picture on
    /// the last row scrolls, unless it can go around tmux instead (`box_around`).
    pub fn lifts_box(&self) -> bool {
        self.scrolls_on_last_row() && !self.box_around
    }

    /// tmux draws sixel itself and would scroll for the box's picture, and nothing lets it go around tmux (its
    /// passthrough is off): the box stays lifted, and the app says how to put the picture inside the bar.
    pub fn wants_passthrough(&self) -> bool {
        self.tmux
            && self.native
            && self.proto == ProtocolType::Sixel
            && self.last_row == LastRow::Scrolls
            && !self.box_around
    }

    /// the next frame is wrapped in synchronized output, or not. tmux repaints every row a synchronized frame
    /// wrote when it ends, which wipes a picture that went around it: one on the last row is then written
    /// again after any write on its row, and only on its own cells when the frame was not synchronized.
    pub fn frame_synced(&self, on: bool) {
        self.synced.set(on);
    }

    /// the box's picture stands on the last row, around tmux: a frame that only echoes a key is not wrapped in
    /// synchronized output then (see main.rs), or the repaint of the bar's row would wipe it on every key.
    pub fn box_standing(&self) -> bool {
        self.box_around && self.blit.borrow().has_last_row()
    }

    /// tmux drew the screen again under us (the window or pane came back): the box's picture, which tmux does
    /// not hold, is written by the next frame.
    pub fn box_lost(&self) {
        if self.box_around {
            self.blit.borrow_mut().forget_last_row();
        }
    }

    /// this terminal needs DECSET 8452 for a picture on the last row (`lastrow::on`).
    pub fn wants_8452(&self) -> bool {
        self.proto == ProtocolType::Sixel && self.last_row == LastRow::NeedsMode
    }

    /// can rows of this pane be scrolled for real? sixel only, and only where
    /// the terminal (or tmux, which keeps sixel in its own grid) owns the
    /// pixels — passthrough images are invisible to tmux's scroll.
    pub fn scroll_ok(&self) -> bool {
        self.proto == ProtocolType::Sixel && self.sync_ok()
    }

    /// the screen was cleared under us: every picture is written again by the next frame.
    pub fn forget_shown(&self) {
        self.blit.borrow_mut().forget_shown();
    }

    /// the terminal scrolled rows `top..top+h` up by `k` (see blit.rs).
    pub fn shift_blits(&self, top: u16, h: u16, k: u16) -> Option<Vec<Rect>> {
        self.blit.borrow_mut().shift_up(top, h, k)
    }

    /// the cells this frame writes, as (column, row). only tmux keeping the sixel itself redraws a
    /// written row whole at the end of the frame, wiping every picture on it (see
    /// Blitter::written); a bare terminal erases just the cells written, and passthrough runs
    /// without the frame.
    pub fn cells_written(&self, cells: &[(u16, u16)]) {
        if self.tmux && self.native {
            self.blit.borrow_mut().written(cells);
        }
    }

    /// queue the emote's current frame (the one `frame` just picked) at `rect`.
    pub fn queue_blit(&self, rect: Rect, key: &str, plated: bool, bg: ratatui::style::Color) {
        if let Some(Entry::Ready(a)) = self.cache.get(key) {
            self.blit
                .borrow_mut()
                .push_on(rect, key, a.shown.get(), plated, bg);
        }
    }

    /// after the text of a draw has flushed: write the queued sixels that
    /// changed, and only those. `area` is the frame size (a resize repaints
    /// everything, so everything is re-emitted).
    pub fn blit(&self, area: Rect, out: &mut impl std::io::Write) -> std::io::Result<()> {
        if self.last_area.replace(area) != area {
            // resized or moved: the offset is stale until the watcher re-asks (no watcher, no one to ask)
            if let Some(w) = &self.watcher {
                self.pane_off.store(NO_OFFSET, Ordering::Relaxed);
                w.unpark();
            }
        }
        let off = self.pane_off.load(Ordering::Relaxed);
        let at = (off != NO_OFFSET).then_some(((off >> 16) as u16, off as u16));
        let emits = {
            let mut blit = self.blit.borrow_mut();
            if self.tmux && self.native {
                blit.tmux_keeps(at.is_some());
                blit.own_last_row(self.box_around && !self.synced.get());
            }
            blit.take_emits(area)
        };
        let mut off = Offset::new(at);
        if emits.is_empty() {
            return Ok(());
        }
        // the frames written again once tmux has drawn its own copies (see Blitter::take_emits) go
        // last, behind `AFTER_TMUX`
        let on_last = |q: &super::blit::Queued| self.box_around && q.rect.bottom() >= area.bottom();
        let (after, emits): (Vec<_>, Vec<_>) =
            emits.into_iter().partition(|q| q.after || on_last(q));
        let first_after = emits.len();
        // every picture that goes around tmux in this frame leaves in one passthrough (see `Around`):
        // it is sent when something else is written (order stays as queued), and before the pad
        let mut around = Around::default();
        let send = |around: &mut Around, out: &mut dyn std::io::Write| -> std::io::Result<()> {
            around
                .take()
                .map_or(Ok(()), |w| out.write_all(w.as_bytes()))
        };
        for (i, q) in emits.into_iter().chain(after).enumerate() {
            if i == first_after {
                send(&mut around, out)?;
                out.write_all(&AFTER_TMUX)?;
            }
            let Some(Entry::Ready(a)) = self.cache.get(&q.key) else {
                continue;
            };
            let Some(f) = a.frames.get(q.idx) else {
                continue;
            };
            // where the terminal scrolls for a picture that ends on the last row (tmux drawing sixel
            // itself, a terminal nobody checked) it is never written: the terminal makes the row for
            // its cursor by scrolling the whole screen up (the tabs go off the top and the diff never
            // writes them back). the layout keeps such a picture off that row (`draw::ui`); this is the
            // net under it, for a screen too short to lift it
            if self.scrolls_on_last_row() && !self.box_around && q.rect.bottom() >= area.bottom() {
                continue;
            }
            if let Protocol::ITerm2(i) = &f.proto {
                if self.tmux {
                    // tmux cannot see it: it goes around tmux to the outer terminal, which
                    // puts it at ITS cursor, so the frame carries its own absolute position.
                    // no offset means the pane is not the one on screen: nothing to draw into
                    let o = off.get(|| {
                        let o = pane_offset();
                        if let Some((x, y)) = o {
                            self.pane_off
                                .store(u32::from(x) << 16 | u32::from(y), Ordering::Relaxed);
                        }
                        o
                    });
                    if let Some(o) = o {
                        around.push(payload_at(&i.data, o, (q.rect.x, q.rect.y)));
                        if around.full() {
                            send(&mut around, out)?;
                        }
                    }
                } else {
                    // an iterm2 picture is placed at the cursor like a sixel
                    crossterm::queue!(
                        out,
                        crossterm::cursor::MoveTo(q.rect.x, q.rect.y),
                        crossterm::style::Print(&i.data)
                    )?;
                }
            } else if let Protocol::Sixel(s) = &f.proto {
                // under tmux-native sixel a fresh image over tmux's stored one
                // makes tmux delete and repaint it — a flash per animation
                // frame. frames that only replace the previous one in place go
                // around tmux as passthrough instead: foot paints over the
                // old pixels, tmux never sees an overlap.
                // passthrough lands at the OUTER cursor, so it carries its own
                // absolute position; with the pane offset unknown (stale after
                // a resize, pane hidden) the frame goes native instead.
                // the picture's transparent pixels show the cells' colour, and the erase in front
                // of it paints with the colour that is set: so the cells' own colour is set for it
                let on = bg_sgr(q.bg);
                if on_last(&q) {
                    // tmux would scroll its pane for a picture on the last row, so this one never goes
                    // to tmux: it goes around, behind the pad (tmux has drawn the bar's row by then), and
                    // lands where the offset says. no offset (the pane is not the one on screen): nothing
                    // to draw into, and nothing remembered as drawn
                    let o = off.get(|| {
                        let o = pane_offset();
                        if let Some((x, y)) = o {
                            self.pane_off
                                .store(u32::from(x) << 16 | u32::from(y), Ordering::Relaxed);
                        }
                        o
                    });
                    if let Some(o) = o {
                        let size = (q.rect.width, q.rect.height);
                        around.push(in_place_payload(
                            &s.data,
                            o,
                            (q.rect.x, q.rect.y),
                            size,
                            &on,
                        ));
                        if around.full() {
                            send(&mut around, out)?;
                        }
                    } else {
                        self.blit.borrow_mut().forget(q.rect);
                    }
                    continue;
                }
                let wrapped = off
                    .known()
                    .filter(|_| q.in_place && self.tmux && self.native)
                    .map(|o| {
                        let size = (q.rect.width, q.rect.height);
                        in_place_payload(&s.data, o, (q.rect.x, q.rect.y), size, &on)
                    });
                if let Some(w) = wrapped {
                    around.push(w);
                    if around.full() {
                        send(&mut around, out)?;
                    }
                } else {
                    // written where tmux draws too: what went round before it goes first
                    send(&mut around, out)?;
                    crossterm::queue!(
                        out,
                        crossterm::cursor::MoveTo(q.rect.x, q.rect.y),
                        crossterm::style::Print(under_colour(&s.data, &on))
                    )?;
                }
            }
        }
        send(&mut around, out)?;
        out.flush()
    }

    /// tmux keeps the pictures itself: a row any frame writes is drawn again from tmux's grid at the end of the
    /// frame, and every picture on it loses its pixels (see `cells_written`).
    pub fn keeps_pictures(&self) -> bool {
        self.tmux && self.native
    }

    /// can an animation frame be written alone, without drawing the screen again? where every
    /// picture is a sixel or iterm2 image put after the text (see blit.rs), once a frame is drawn.
    /// kitty's pictures are cells and halfblocks a widget: only a full draw advances those.
    pub fn animates_alone(&self) -> bool {
        matches!(self.proto, ProtocolType::Sixel | ProtocolType::Iterm2)
            && self.last_area.get() != Rect::default()
    }

    /// an animation frame came due and nothing else changed: every picture on screen is sampled
    /// at this instant again and the ones whose frame advanced are written in place. the text, and
    /// the layout behind it, stay as they are: an idle chat with a moving emote costs its frames.
    pub fn animate(&self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        self.begin_frame();
        let shown = self.blit.borrow().shown();
        for (rect, key, plated, bg) in shown {
            if self.frame(&key).is_some() {
                self.queue_blit(rect, &key, plated, bg);
            }
        }
        self.blit(self.last_area.get(), out)
    }

    fn touch(&self, a: &Anim) {
        let t = self.lru.get() + 1;
        self.lru.set(t);
        a.used.set(t);
    }
}

/// an 8x16 pixel cell terminal that speaks sixel, no terminal needed.
#[cfg(test)]
pub(super) fn test_picker() -> Picker {
    #[allow(deprecated)] // the one constructor that never asks stdin
    let mut p = Picker::from_fontsize((8, 16));
    p.set_protocol_type(ProtocolType::Sixel);
    p
}

/// one flat 32x32 frame per delay, each a different colour.
#[cfg(test)]
fn test_frames(delays: &[u32]) -> Vec<(RgbaImage, u32)> {
    delays
        .iter()
        .enumerate()
        .map(|(i, &d)| {
            let px = image::Rgba([(i * 70) as u8, 200, 40, 255]);
            (RgbaImage::from_pixel(32, 32, px), d)
        })
        .collect()
}

/// a store with no terminal behind it, for the layout's tests: nothing loads and
/// nothing draws, `test_ready` says which keys count as decoded.
#[cfg(test)]
impl EmoteStore {
    /// has this key been asked of the loader (loading, built or failed)?
    pub(crate) fn test_asked(&self, key: &str) -> bool {
        self.cache.contains_key(key)
    }

    /// has a layout noted this key as wanted (asked for at the next pump)?
    pub(crate) fn test_wanted(&self, key: &str) -> bool {
        self.wanted.borrow().iter().any(|k| k == key)
    }

    /// how many pictures the store holds an entry for (loading, built or failed).
    pub(crate) fn test_len(&self) -> usize {
        self.cache.len()
    }

    /// the animation clock stands at `ms` until the next call: the next draw samples every picture there.
    pub(crate) fn test_clock(&self, ms: u64) {
        self.pinned_ms.set(Some(ms));
    }

    pub(crate) fn test_store(cw: u16, ch: u16) -> EmoteStore {
        EmoteStore {
            proto: ProtocolType::Halfblocks,
            tmux: false,
            native: false,
            last_row: LastRow::Fine,
            box_around: false,
            synced: Cell::new(true),
            cap: crate::picbudget::TMUX,
            outer_ok: Arc::new(AtomicBool::new(true)),
            pane_off: Arc::new(AtomicU32::new(NO_OFFSET)),
            watcher: None,
            last_area: Cell::new(Rect::default()),
            square_w: width_cells(1.0, cw, ch),
            big_square_w: width_cells_in(1.0, cw, ch, BIG_H),
            badge_w: width_cells_in(1.0, cw, ch, BADGE_H),
            cell: (cw.max(1), ch.max(1)),
            cache: HashMap::new(),
            jobs: mpsc::channel().0,
            done: mpsc::channel().1,
            start: Instant::now(),
            pinned_ms: Cell::new(Some(0)),
            now_ms: Cell::new(0),
            clock_held: Cell::new(false),
            next_flip_ms: Cell::new(u64::MAX),
            budget_left: Cell::new(DRAW_BUDGET),
            lru: Cell::new(0),
            frame_mark: Cell::new(0),
            live_frames: 0,
            live_bytes: 0,
            inflight: 0,
            held: HashSet::new(),
            blit: RefCell::new(Blitter::default()),
            uploads: RefCell::new(Vec::new()),
            wanted: RefCell::new(Vec::new()),
        }
    }

    /// a store whose loader threads are real: what it is asked for is fetched (`mockimg::served_late`)
    /// and built, and comes back through `pump`, as in the app.
    pub(crate) fn test_live(cw: u16, ch: u16) -> EmoteStore {
        EmoteStore::test_live_n(cw, ch, LOADERS)
    }

    /// the same with `loaders` fetchers, to put the pool's size on the clock.
    pub(crate) fn test_live_n(cw: u16, ch: u16, loaders: usize) -> EmoteStore {
        let mut s = EmoteStore::test_store(cw, ch);
        #[allow(deprecated)] // the one constructor that never asks stdin
        let p = Picker::from_fontsize((cw, ch));
        (s.jobs, s.done) = start_pools(&p, ch, SixelWrap::Bare, loaders);
        s
    }

    /// the same store, on the sixel tier.
    pub(crate) fn test_flattening(mut self) -> Self {
        self.proto = ProtocolType::Sixel;
        self
    }

    /// the same store, inside tmux that keeps the sixel itself.
    pub(crate) fn test_in_tmux(mut self) -> Self {
        self.proto = ProtocolType::Sixel;
        self.tmux = true;
        self.native = true;
        self.last_row = LastRow::Scrolls;
        self
    }

    /// the same store, inside tmux that hands the sixel to foot (nothing of it in tmux's own grid).
    /// tmux that keeps the sixel itself, with passthrough on: the box's picture goes around it.
    pub(crate) fn test_in_tmux_passing(mut self) -> Self {
        self = self.test_in_tmux();
        self.box_around = true;
        self.pane_off.store(0, Ordering::Relaxed); // the pane is the terminal's top-left
        self
    }

    pub(crate) fn forget_pane_offset(&mut self) {
        self.pane_off.store(NO_OFFSET, Ordering::Relaxed);
    }

    pub(crate) fn test_around_tmux(mut self) -> Self {
        self.proto = ProtocolType::Sixel;
        self.tmux = true;
        self.native = false;
        self
    }

    /// the same store on the iterm2 tier (wezterm, iterm2): its pictures are inline images (foot-like
    /// on the last row).
    pub(crate) fn test_iterm2(mut self) -> Self {
        self.proto = ProtocolType::Iterm2;
        self
    }

    /// a sixel terminal nobody looked at in its source: the lifted box stays.
    pub(crate) fn test_unchecked(mut self) -> Self {
        self.proto = ProtocolType::Sixel;
        self.last_row = LastRow::Scrolls;
        self
    }

    /// a terminal that wants DECSET 8452 (mlterm).
    pub(crate) fn test_needing_8452(mut self) -> Self {
        self.proto = ProtocolType::Sixel;
        self.last_row = LastRow::NeedsMode;
        self
    }

    /// the same tmux store with a picture cap of `cap` (a tmux whose own image limit is small).
    pub(crate) fn test_capped_at(mut self, cap: usize) -> Self {
        self.cap = cap;
        self
    }

    /// `key` is decoded for real: square frames, sixel-encoded at the rows the key
    /// asks for, on an 8x16 pixel cell grid, one frame per delay.
    pub(crate) fn test_ready_sixel(&mut self, key: &str, delays: &[u32]) {
        let (_, rows) = split_big(key);
        // as the store would in its place: the encoder wraps a sixel for tmux whenever the tests
        // themselves run inside one, and a store whose tmux keeps the pictures takes that off
        let wrap = match self.tmux && self.native {
            true => SixelWrap::Native,
            false => SixelWrap::Bare,
        };
        // a badge run is as many badge slots wide as it has badges; a video's still is the block its key names
        let built = match (super::stillkey::split_still(key), run_len(key)) {
            (Some((_, cols, _)), _) => {
                encode_cells(&test_picker(), test_frames(delays), rows, cols, true, wrap)
            }
            (None, 1) => encode(&test_picker(), test_frames(delays), rows, true, wrap),
            (None, n) => encode_cells(
                &test_picker(),
                test_frames(delays),
                rows,
                self.badge_w * n,
                true,
                wrap,
            ),
        }
        .expect("a flat square encodes");
        let mut built = built;
        if self.proto == ProtocolType::Iterm2 {
            // the frames are iterm2 pictures of the same size: `doNotMoveCursor` is what the crate writes
            for f in &mut built.frames {
                if let Protocol::Sixel(s) = &f.proto {
                    f.proto = Protocol::ITerm2(ratatui_image::protocol::iterm2::Iterm2 {
                        data: format!(
                            "\x1b]1337;File=inline=1;size=4;width={}px;height={}px;doNotMoveCursor=1:AAAA\x07",
                            u32::from(s.area.width) * 8,
                            u32::from(s.area.height) * 16
                        ),
                        area: s.area,
                        is_tmux: false,
                    });
                }
            }
        }
        let bytes = built.frames.iter().map(frame_bytes).sum();
        self.live_frames += built.frames.len();
        self.live_bytes += bytes;
        self.cache.insert(
            key.to_string(),
            Entry::Ready(Anim {
                frames: built.frames,
                w_cells: built.w_cells,
                total_ms: built.total_ms,
                shown: Cell::new(0),
                used: Cell::new(0),
                bytes,
            }),
        );
    }

    /// `key` is on its way.
    pub(crate) fn test_loading(&mut self, key: &str) {
        self.cache
            .insert(key.to_string(), Entry::Loading { fails: 0 });
    }

    /// `key` failed to load.
    pub(crate) fn test_fail(&mut self, key: &str) {
        self.cache.insert(
            key.to_string(),
            Entry::Failed(super::retry::Failed::for_good(Instant::now())),
        );
    }

    /// `key` is decoded: `w_cells` wide, one frame per delay.
    pub(crate) fn test_ready(&mut self, key: &str, w_cells: u16, delays: &[u32]) {
        let frames = delays
            .iter()
            .map(|&delay_ms| FrameProto {
                proto: Protocol::Halfblocks(Default::default()),
                kitty: None,
                delay_ms,
            })
            .collect::<Vec<_>>();
        let total_ms = delays.iter().map(|d| (*d).max(MIN_DELAY_MS) as u64).sum();
        let bytes = frames.iter().map(frame_bytes).sum();
        self.live_frames += frames.len();
        self.live_bytes += bytes;
        self.cache.insert(
            key.to_string(),
            Entry::Ready(Anim {
                frames,
                w_cells,
                total_ms,
                shown: Cell::new(0),
                used: Cell::new(0),
                bytes,
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_badge_run_key_names_its_pictures_in_order_and_is_one_badge_row_tall() {
        let k = run_key(&["u/a", "u/b", "u/c"]).expect("a run");
        assert!(is_run_key(&k) && is_badge_key(&k) && !is_run_key(&badge_key("u/a")));
        assert_eq!(split_big(&k), ("u/a\nu/b\nu/c", BADGE_H));
        assert_eq!(run_len(&k), 3);
        assert_eq!(run_len(&badge_key("u/a")), 1);
        // on a stripe the tag follows, the run is still one
        let under = under_key(&k, [1, 2, 3]);
        assert!(is_run_key(&under) && run_len(&under) == 3);
        assert_eq!(split_big(&under).1, BADGE_H);
        assert_ne!(run_key(&["u/a", "u/b"]), run_key(&["u/b", "u/a"]));
        // one badge is its own picture; an address that could be read as something else makes no run
        assert!(run_key(&["u/a"]).is_none() && run_key(&[]).is_none());
        assert!(run_key(&["u/a", "u/b\nu/evil"]).is_none());
        assert!(run_key(&["u/a", "#fx"]).is_none() && run_key(&["u/a", ""]).is_none());
    }

    #[test]
    fn the_pane_offset_is_asked_of_tmux_once_for_a_whole_batch() {
        let mut asked = 0;
        let mut off = Offset::new(None);
        for _ in 0..5 {
            assert_eq!(
                off.get(|| {
                    asked += 1;
                    None
                }),
                None
            );
        }
        assert_eq!(asked, 1, "a pane that is not on screen is still one fork");
        let mut off = Offset::new(None);
        assert_eq!(off.get(|| Some((3, 4))), Some((3, 4)));
        assert_eq!(off.get(|| panic!("asked again")), Some((3, 4)));
        // what the watcher stored is used without asking at all
        let mut off = Offset::new(Some((1, 2)));
        assert_eq!(off.get(|| panic!("asked")), Some((1, 2)));
    }

    /// an iterm2 frame as ratatui-image builds it (cell clear, then the image) or without the clear.
    fn iterm2_frame(data: &str, is_tmux: bool) -> Protocol {
        Protocol::ITerm2(ratatui_image::protocol::iterm2::Iterm2 {
            data: data.to_owned(),
            area: Rect::new(0, 0, 3, 2),
            is_tmux,
        })
    }

    #[test]
    fn an_iterm2_picture_loses_the_cell_clear_and_nothing_else() {
        let image =
            "\x1b]1337;File=inline=1;size=4;width=24px;height=32px;doNotMoveCursor=1:AAAA\x07";
        let mut p = iterm2_frame(&format!("\x1b[3X\x1b[B\x1b[3X\x1b[2A{image}"), false);
        peel_iterm2_clear(&mut p);
        let Protocol::ITerm2(i) = &p else { panic!() };
        assert_eq!(i.data, image);
        // already bare: unchanged. wrapped for tmux: left alone.
        peel_iterm2_clear(&mut p);
        let Protocol::ITerm2(i) = &p else { panic!() };
        assert_eq!(i.data, image);
        // inside tmux: the passthrough wrapper and the clear come off, the bare picture stays
        let wrapped = format!("\x1bPtmux;\x1b\x1b[3X\x1b{image}\x1b\\");
        let mut t = iterm2_frame(&wrapped, true);
        peel_iterm2_clear(&mut t);
        let Protocol::ITerm2(i) = &t else { panic!() };
        assert_eq!(i.data, image);
        // a shape that is not the expected one is left alone
        let odd = "\x1bPtmux;something else\x1b\\";
        let mut o = iterm2_frame(odd, true);
        peel_iterm2_clear(&mut o);
        let Protocol::ITerm2(i) = &o else { panic!() };
        assert_eq!(i.data, odd);
        // the last BEL ahead of the marker: left alone, not a panic
        let back = "\x1bPtmux;\x07\x1b\x1b]1337;File=x\x1b\\";
        let mut b = iterm2_frame(back, true);
        peel_iterm2_clear(&mut b);
        let Protocol::ITerm2(i) = &b else { panic!() };
        assert_eq!(i.data, back);
    }

    #[test]
    fn an_iterm2_picture_is_queued_and_written_at_its_cell_after_the_text() {
        let mut s = EmoteStore::test_store(8, 16);
        s.test_ready("u/Pic", 3, &[100]);
        let Some(Entry::Ready(a)) = s.cache.get_mut("u/Pic") else {
            panic!()
        };
        a.frames[0].proto = iterm2_frame("\x1b]1337;File=inline=1:AAAA\x07", false);
        assert_eq!(s.pic_kind("u/Pic"), PicKind::Blit);
        let area = Rect::new(0, 0, 40, 10);
        s.queue_blit(
            Rect::new(5, 3, 3, 2),
            "u/Pic",
            false,
            ratatui::style::Color::Reset,
        );
        let mut out = Vec::new();
        s.blit(area, &mut out).unwrap();
        // 1-based cursor move to column 6, row 4, then the picture
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1b[4;6H\x1b]1337;File=inline=1:AAAA\x07"
        );
        // the same picture at the same cell the next frame: not written again
        s.queue_blit(
            Rect::new(5, 3, 3, 2),
            "u/Pic",
            false,
            ratatui::style::Color::Reset,
        );
        let mut again = Vec::new();
        s.blit(area, &mut again).unwrap();
        assert!(again.is_empty());
    }

    #[test]
    fn an_iterm2_picture_in_tmux_goes_round_tmux_to_its_absolute_cell() {
        let mut s = EmoteStore::test_store(8, 16);
        s.tmux = true;
        // pane at outer column 29, row 1
        s.pane_off.store(29 << 16 | 1, Ordering::Relaxed);
        s.last_area.set(Rect::new(0, 0, 40, 10)); // a size change would forget the offset
        s.test_ready("u/Pic", 3, &[100]);
        let Some(Entry::Ready(a)) = s.cache.get_mut("u/Pic") else {
            panic!()
        };
        a.frames[0].proto = iterm2_frame("\x1b]1337;File=inline=1:AAAA\x07", true);
        s.queue_blit(
            Rect::new(5, 3, 3, 2),
            "u/Pic",
            false,
            ratatui::style::Color::Reset,
        );
        let mut out = Vec::new();
        s.blit(Rect::new(0, 0, 40, 10), &mut out).unwrap();
        // outer row 1+3+1 = 5, column 29+5+1 = 35; every ESC doubled
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1bPtmux;\x1b\x1b7\x1b\x1b[5;35H\x1b\x1b]1337;File=inline=1:AAAA\x07\x1b\x1b8\x1b\\"
        );
    }

    #[test]
    fn the_terminal_around_tmux_is_named_by_what_it_answered_not_only_by_its_term() {
        // wezterm's TERM is xterm-256color: only its own answer names it
        assert_eq!(
            outer_protocol(
                "xterm-256color",
                "wezterm 20260716-195552-76b606ec",
                "256,sixel"
            ),
            Some((ProtocolType::Iterm2, false))
        );
        assert_eq!(
            outer_protocol("xterm-kitty", "kitty(0.51.1)", "RGB"),
            Some((ProtocolType::Kitty, false))
        );
        assert_eq!(
            outer_protocol("xterm-ghostty", "ghostty 1.4.0-arch2", ""),
            Some((ProtocolType::Kitty, false))
        );
        // an old tmux that never asked: the TERM still names kitty and ghostty
        assert_eq!(
            outer_protocol("xterm-kitty", "", ""),
            Some((ProtocolType::Kitty, false))
        );
        assert_eq!(
            outer_protocol("wezterm", "", ""),
            Some((ProtocolType::Iterm2, false))
        );
        // sixel terminals: tmux's own sixel is passed on
        assert_eq!(
            outer_protocol("foot", "foot(1.20.0)", "sixel"),
            Some((ProtocolType::Sixel, true))
        );
        // contour draws sixel bare, but through tmux its pictures land in the status row: names
        assert_eq!(outer_protocol("contour", "contour 0.7.0", "RGB"), None);
        assert_eq!(
            outer_protocol("xterm-256color", "contour 0.7.0", "RGB"),
            None
        );
        // anything else: names
        assert_eq!(outer_protocol("xterm-256color", "xterm(414)", "256"), None);
        assert_eq!(outer_protocol("alacritty", "", ""), None);
    }

    /// the store built when a client attaches is built for that client, not for whoever was attached when
    /// the app started: an app started on a tty is given sixels when foot attaches.
    #[test]
    fn the_protocol_is_the_one_of_the_client_attached_now() {
        let _tty = crate::tmuxenv::pretend_client("linux", "/dev/tty2");
        assert_eq!(tmux_outer_protocol(), None, "the console has no sixel");
        let _foot = crate::tmuxenv::pretend_client("foot", "/dev/pts/4");
        assert_eq!(tmux_outer_protocol(), Some((ProtocolType::Sixel, false)));
        let _kitty = crate::tmuxenv::pretend_client("xterm-kitty", "/dev/pts/5");
        assert_eq!(tmux_outer_protocol(), Some((ProtocolType::Kitty, false)));
    }

    #[test]
    fn a_terminal_that_was_only_asked_is_trusted_for_sixel_alone() {
        assert!(answer_is_trusted(true, ProtocolType::Sixel));
        assert!(!answer_is_trusted(true, ProtocolType::Kitty));
        assert!(!answer_is_trusted(true, ProtocolType::Iterm2));
        assert!(!answer_is_trusted(true, ProtocolType::Halfblocks));
        for p in [
            ProtocolType::Kitty,
            ProtocolType::Iterm2,
            ProtocolType::Sixel,
        ] {
            assert!(
                answer_is_trusted(false, p),
                "a named terminal keeps what it answers"
            );
        }
    }

    #[test]
    fn an_in_place_frame_blanks_its_block_by_absolute_position_inside_the_passthrough() {
        let native = format!("{}\x1bPq#0;2;0;0;0~\x1b\\", super::erase_block(2, 2));
        // pane at outer col 29, row 1 (top status); emote at pane cell (3, 4), 2 cells wide, 2 tall
        let got = super::passthrough_in_place(&native, (29, 1), (3, 4), (2, 2), "\x1b[44m");
        let want = "\x1b7\x1b[6;33H\x1b[44m\x1b[6;33H\x1b[2X\x1b[7;33H\x1b[2X\x1b[6;33H\x1bPq#0;2;0;0;0~\x1b\\\x1b[0m\x1b8";
        assert_eq!(
            got,
            format!("\x1bPtmux;{}\x1b\\", want.replace('\x1b', "\x1b\x1b"))
        );
        // one save, one restore: the outer cursor ends where it began
        assert_eq!(want.matches("\x1b7").count(), 1);
        assert_eq!(want.matches("\x1b8").count(), 1);
    }

    #[test]
    fn pane_offset_needs_a_visible_pane() {
        assert_eq!(super::parse_pane_offset("1 29 0 1\n"), Some((29, 1)));
        assert_eq!(super::parse_pane_offset("0 29 0 1"), None);
        assert_eq!(super::parse_pane_offset("garbage"), None);
    }

    use super::*;
    use crate::emote::pixels::max_cells;
    use image::{Rgba, RgbaImage};

    /// a crate-encoded sixel without the cell clear it prefixes.
    fn bare_sixel(data: &str) -> &str {
        &data[data.find("\x1bP").expect("sixel start")..]
    }

    /// what tmux forwards to the outer terminal: strip the wrapper, halve every
    /// doubled ESC, and stop at the first ESC that ISN'T doubled (that one ends
    /// the passthrough). this is tmux's own rule — the test asserts against it
    /// rather than against our formatting.
    fn tmux_forwards(data: &str) -> String {
        let at = data.find("\x1bPtmux;").expect("passthrough prefix");
        let body = data[at + "\x1bPtmux;".len()..]
            .strip_suffix("\x1b\\")
            .expect("passthrough terminator");
        let mut out = String::new();
        let mut it = body.chars();
        while let Some(c) = it.next() {
            if c != '\x1b' {
                out.push(c);
                continue;
            }
            // a lone ESC (not doubled) terminates the passthrough early.
            match it.next() {
                Some('\x1b') => out.push('\x1b'),
                _ => break,
            }
        }
        out
    }

    /// native tmux sixel: the wrapper is gone, the sixel is intact and
    /// ST-terminated, and the block is cleared first.
    #[test]
    fn native_unwrap_yields_plain_sixel() {
        use ratatui_image::protocol::sixel::Sixel;
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([255, 135, 0, 255])));
        let area = Rect::new(0, 0, 2, 2);
        let plain = Sixel::new(img.clone(), area, false).expect("encode");
        let mut p = Protocol::Sixel(Sixel::new(img, area, true).expect("encode"));
        unwrap_tmux_passthrough(&mut p);
        let Protocol::Sixel(s) = &p else {
            unreachable!()
        };
        assert!(!s.is_tmux);
        assert!(!s.data.contains("tmux;"));
        assert_eq!(
            s.data,
            format!("{}{}", blank_block(2, 2), bare_sixel(&plain.data))
        );
    }

    #[test]
    fn an_animation_frame_alone_writes_only_the_picture_that_moved() {
        use ratatui::style::Color;
        assert!(
            !EmoteStore::test_store(8, 16).animates_alone(),
            "halfblocks are a widget: only a full draw moves them"
        );
        let mut s = EmoteStore::test_store(8, 16).test_flattening();
        s.test_ready_sixel("u/Anim", &[1000, 1000]);
        s.test_ready_sixel("u/Still", &[1000]);
        assert!(!s.animates_alone(), "nothing drawn yet");
        let full = |s: &EmoteStore| {
            s.begin_frame();
            for (x, key) in [(0, "u/Anim"), (4, "u/Still")] {
                s.frame(key);
                s.queue_blit(Rect::new(x, 0, 2, 2), key, false, Color::Reset);
            }
            let mut out = Vec::new();
            s.blit(Rect::new(0, 0, 40, 10), &mut out).unwrap();
            out
        };
        // a sixel's raster attributes, one per picture
        let sixels = |out: &[u8]| String::from_utf8_lossy(out).matches("q\"").count();
        assert_eq!(sixels(&full(&s)), 2);
        assert!(s.animates_alone());
        // the clock is half way into the animation's second frame
        s.test_clock(1500);
        let mut out = Vec::new();
        s.animate(&mut out).unwrap();
        assert_eq!(sixels(&out), 1, "the one that moved");
        assert!(s.next_flip_in().is_some(), "and the next flip is booked");
        let mut out = Vec::new();
        s.animate(&mut out).unwrap();
        assert!(out.is_empty(), "nothing moved since");
        assert_eq!(sixels(&full(&s)), 0, "both are still known to be on screen");
    }

    /// inside tmux that keeps the pictures: a line of chat makes tmux draw every copy it keeps, and its
    /// copy of a moving picture is the frame it was first given. that old frame sat over the animation
    /// until the next one came due (measured in foot + tmux 3.8a: a median of 67ms, on every line).
    #[test]
    fn inside_tmux_a_moving_picture_is_written_again_behind_the_frame_that_made_tmux_draw_its_old_copy(
    ) {
        use ratatui::style::Color;
        let area = Rect::new(0, 0, 40, 10);
        let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
        s.pane_off.store(0, Ordering::Relaxed); // the pane is the terminal's top-left
        s.last_area.set(area); // a size change would forget where the pane is
        s.test_ready_sixel("u/Anim", &[1000, 1000]);
        s.test_ready_sixel("u/Still", &[1000]);
        let draw = |s: &EmoteStore, y: u16| {
            s.begin_frame();
            for (x, key) in [(0, "u/Anim"), (4, "u/Still")] {
                s.frame(key);
                s.queue_blit(Rect::new(x, y, 2, 2), key, false, Color::Reset);
            }
            let mut out = Vec::new();
            s.blit(area, &mut out).unwrap();
            out
        };
        let around = |out: &[u8]| String::from_utf8_lossy(out).matches("\x1bPtmux;").count();
        let sixels = |out: &[u8]| String::from_utf8_lossy(out).matches("q\"").count();
        // first seen: both go to tmux, which keeps them
        let first = draw(&s, 4);
        assert_eq!((sixels(&first), around(&first)), (2, 0));
        assert!(!first.contains(&0));
        // the moving one's second frame comes due: around tmux, in place, nothing in front of it
        s.test_clock(1500);
        let mut out = Vec::new();
        s.animate(&mut out).unwrap();
        assert_eq!((sixels(&out), around(&out)), (1, 1));
        assert!(
            out.starts_with(b"\x1bPtmux;"),
            "no padding: tmux draws nothing"
        );
        // a line of chat scrolls both up a row and the frame has not moved on: tmux draws frame one
        // over frame two. frame two is written again, around tmux, behind the padding that keeps it
        // out of the piece tmux reads the scroll in. the still picture is tmux's to draw
        s.shift_blits(0, 10, 1)
            .expect("neither straddles the region");
        let out = draw(&s, 3);
        let pad = out.iter().take_while(|&&b| b == 0).count();
        assert_eq!(pad, AFTER_TMUX.len());
        assert!(pad > 4096, "more than one read of tmux's");
        assert!(out[pad..].starts_with(b"\x1bPtmux;"));
        assert_eq!((sixels(&out), around(&out)), (1, 1));
        // nothing scrolled and nothing was written since: tmux draws nothing, so nothing is
        assert!(draw(&s, 3).is_empty());
    }

    /// tmux ends every passthrough it forwards with tty_invalidate: the cursor is shown and sent to the top
    /// left, the region reset, on every client (measured, tmux 3.8a). one passthrough per picture was that
    /// once per picture; the pictures of a frame leave in one.
    #[test]
    fn the_pictures_of_a_frame_that_go_around_tmux_leave_in_one_passthrough() {
        use ratatui::style::Color;
        let area = Rect::new(0, 0, 40, 10);
        let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
        s.pane_off.store(0, Ordering::Relaxed);
        s.last_area.set(area);
        for k in ["u/A", "u/B", "u/C"] {
            s.test_ready_sixel(k, &[1000, 1000]);
        }
        s.begin_frame();
        for (x, k) in [(0, "u/A"), (4, "u/B"), (8, "u/C")] {
            s.frame(k);
            s.queue_blit(Rect::new(x, 2, 2, 2), k, false, Color::Reset);
        }
        let mut first = Vec::new();
        s.blit(area, &mut first).unwrap();
        s.test_clock(1500);
        let mut out = Vec::new();
        s.animate(&mut out).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert_eq!(text.matches("q\"").count(), 3, "all three moved");
        assert_eq!(text.matches("\x1bPtmux;").count(), 1, "one passthrough");
        assert!(text.starts_with("\x1bPtmux;") && text.ends_with("\x1b\\"));
        // each keeps its own save, move and restore: ESCs are doubled inside
        assert_eq!(text.matches("\x1b\x1b7").count(), 3);
        assert_eq!(text.matches("\x1b\x1b8").count(), 3);
        for col in [1, 5, 9] {
            assert!(
                text.contains(&format!("\x1b\x1b7\x1b\x1b[3;{col}H")),
                "{col}"
            );
        }
        // no bare ESC \ before the end: that would end tmux's passthrough early and spill the rest
        let body = &text["\x1bPtmux;".len()..text.len() - 2];
        assert!(!body.replace("\x1b\x1b", "").contains('\x1b'));
    }

    #[test]
    fn a_passthrough_batch_is_cut_long_before_tmux_would_throw_it_away() {
        let mut a = Around::default();
        assert_eq!(a.take(), None, "nothing queued, nothing written");
        a.push("\x1b7".into());
        assert!(!a.full());
        assert_eq!(a.take().as_deref(), Some("\x1bPtmux;\x1b\x1b7\x1b\\"));
        assert_eq!(a.take(), None, "taken is gone");
        // tmux drops a passthrough past its input buffer (1MB), all of it: cut at a quarter of that
        a.push("x".repeat(300_000));
        assert!(a.full());
        assert!(a.take().is_some_and(|w| w.len() > 300_000));
        assert!(!a.full());
    }

    /// tmux frees every picture on a row that an erase or line edit touches: the blank in front of a
    /// picture tmux keeps must be plain spaces, or the badge before it on the row is gone.
    #[test]
    fn a_picture_tmux_keeps_is_blanked_with_spaces_not_an_erase() {
        assert_eq!(blank_block(2, 1), "\x1b7  \x1b8");
        assert_eq!(
            blank_block(3, 3),
            "\x1b7   \x1b8\x1b[1B   \x1b8\x1b[2B   \x1b8"
        );
        assert_eq!(blank_block(0, 2), "");
        assert_eq!(blank_block(2, 0), "");
        // no ECH, ED, EL, ICH, DCH, IL or DL: each one frees the row's pictures in tmux
        let b = blank_block(4, 2);
        for edit in ["X", "J", "K", "@", "P", "L", "M"] {
            assert!(!has_csi(&b, edit), "{edit} in {b:?}");
        }
    }

    fn has_csi(s: &str, fin: &str) -> bool {
        s.split("\x1b[").skip(1).any(|t| {
            t.trim_start_matches(|c: char| c.is_ascii_digit() || c == ';')
                .starts_with(fin)
        })
    }

    /// the whole bug in one assertion: what tmux hands the outer terminal must
    /// be the COMPLETE sixel, terminator included. before the fix the crate's
    /// wrapper leaked the sixel's own `ESC \` as the passthrough terminator, so
    /// foot got an unterminated sixel and swallowed the chat text after it.
    #[test]
    fn passthrough_forwards_a_complete_terminated_sixel() {
        use ratatui_image::protocol::sixel::Sixel;
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([255, 135, 0, 255])));
        let area = Rect::new(0, 0, 2, 2);
        let plain = Sixel::new(img.clone(), area, false).expect("encode");
        assert!(plain.data.ends_with("\x1b\\"), "sixel is ST-terminated");

        // the crate's own tmux output loses the terminator.
        let raw_wrap = Sixel::new(img.clone(), area, true).expect("encode");
        assert!(!tmux_forwards(&raw_wrap.data).ends_with("\x1b\\"));

        let mut fixed = Protocol::Sixel(Sixel::new(img, area, true).expect("encode"));
        fix_tmux_passthrough(&mut fixed);
        let Protocol::Sixel(s) = &fixed else {
            unreachable!()
        };
        assert_eq!(tmux_forwards(&s.data), bare_sixel(&plain.data));
        assert!(s.is_tmux, "still passthrough — tmux stays blind by design");

        // and the pixels must land on cells we cleared first, or tmux keeps
        // repainting the loading placeholder over the emote.
        let head = &s.data[..s.data.find("\x1bPtmux;").unwrap()];
        assert_eq!(head, "\x1b7\x1b[2X\x1b[B\x1b[2X\x1b8");
    }

    /// two frames of a real emote block: a smooth gradient, which is exactly
    /// what a starved palette turns into bands.
    fn gradient_frames() -> Vec<RgbaImage> {
        (0..2)
            .map(|f| {
                RgbaImage::from_fn(40, 36, |x, y| {
                    let s = (f * 7) as u32;
                    Rgba([
                        ((x * 6 + s) % 256) as u8,
                        ((y * 7 + s) % 256) as u8,
                        ((x * 3 + y * 4 + s) % 256) as u8,
                        255,
                    ])
                })
            })
            .collect()
    }

    /// mean per-channel error of quantising `frames` through one NeuQuant
    /// palette trained at sampling factor `fac`.
    fn quantise_err(frames: &[RgbaImage], fac: i32) -> f64 {
        let mut sample: Vec<u8> = Vec::new();
        for f in frames {
            sample.extend_from_slice(f.as_raw());
        }
        let nq = color_quant::NeuQuant::new(fac, PALETTE_COLORS as usize, &sample);
        let map = nq.color_map_rgba();
        let (mut sum, mut n) = (0.0f64, 0.0f64);
        for f in frames {
            for px in f.pixels() {
                let i = nq.index_of(&px.0) * 4;
                for c in 0..3 {
                    sum += (px.0[c] as f64 - map[i + c] as f64).abs();
                    n += 1.0;
                }
            }
        }
        sum / n
    }

    #[test]
    fn train_factor_never_starves_a_small_emote() {
        assert_eq!(train_factor(1_440 * 2), 1); // two frames of a 4x2 cell block
        assert_eq!(train_factor(43_000), 2);
        assert_eq!(train_factor(5_000_000), 10); // capped — long animations stay fast
    }

    /// the regression this guards: a FIXED 1-in-10 sample trains the palette on
    /// a few hundred pixels at emote size and the result is visibly worse. our
    /// factor must stay close to full quality on frames this small.
    #[test]
    fn small_emotes_quantise_near_full_quality() {
        let frames = gradient_frames();
        let px = frames.iter().map(|f| f.as_raw().len() / 4).sum::<usize>();
        let ours = quantise_err(&frames, train_factor(px));
        let starved = quantise_err(&frames, 10);
        let best = quantise_err(&frames, 1);
        assert_eq!(ours, best, "an emote-sized stack must train on every pixel");
        assert!(
            ours < starved,
            "ours {ours:.2} should beat the fixed 1-in-10 sample {starved:.2}"
        );
    }

    #[test]
    fn a_sixel_keeps_its_see_through_pixels_off_and_the_edge_in_its_own_colour() {
        let mut img = RgbaImage::new(3, 1);
        img.put_pixel(0, 0, image::Rgba([200, 10, 10, 0])); // clear: off
        img.put_pixel(1, 0, image::Rgba([200, 100, 50, 127])); // under half: off
        img.put_pixel(2, 0, image::Rgba([200, 100, 50, 128])); // half or more: on, same colour
        cut_out(&mut img);
        assert_eq!(img.get_pixel(0, 0).0[3], 0);
        assert_eq!(img.get_pixel(1, 0).0[3], 0);
        assert_eq!(img.get_pixel(2, 0).0, [200, 100, 50, 255]);
    }

    /// a yellow disc whose rim is half see-through, over see-through black: the usual shape of a
    /// downloaded emote
    fn soft_disc(n: u32) -> RgbaImage {
        let mut img = RgbaImage::new(n, n);
        let c = n as f32 / 2.0;
        for (x, y, px) in img.enumerate_pixels_mut() {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            let a = ((c - d) / 3.0).clamp(0.0, 1.0);
            *px = if a > 0.0 {
                image::Rgba([240, 190, 40, (a * 255.0) as u8])
            } else {
                image::Rgba([0, 0, 0, 0])
            };
        }
        img
    }

    #[test]
    fn a_scaled_edge_keeps_the_emotes_colour_so_no_dark_ring_on_a_light_theme() {
        let mut out = fit_center_in(&soft_disc(96), 24, 24, true);
        // a plain resize darkens the rim: its colour is mixed with the see-through black
        let plain = fit_center_in(&soft_disc(96), 24, 24, false);
        let rim = |img: &RgbaImage| {
            img.pixels()
                .filter(|p| p[3] >= 128 && p[3] < 250)
                .map(|p| p[0] as u32)
                .min()
        };
        let straight_rim = rim(&out).expect("a rim");
        assert!(straight_rim >= 235, "rim red {straight_rim}");
        assert!(
            rim(&plain).is_some_and(|r| r < straight_rim),
            "the old rim was darker"
        );
        cut_out(&mut out);
        let darkest = out.pixels().filter(|p| p[3] == 255).map(|p| p[0]).min();
        assert!(darkest.is_some_and(|d| d >= 235), "{darkest:?}");
    }

    #[test]
    fn a_transparent_pixel_stays_undrawn_through_the_encoder() {
        // a frame with a clear corner: the encoder leaves it undrawn (P2=1, no colour set for it)
        let (cw, ch) = test_picker().font_size();
        let (w, h) = (cw as u32 * 3, ch as u32 * 2);
        let mut clear = RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
        for y in 0..h / 2 {
            for x in 0..w / 2 {
                clear.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
            }
        }
        let opaque = RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
        let data = |img: RgbaImage| {
            let b = encode(&test_picker(), vec![(img, 100)], 2, true, SixelWrap::Bare).unwrap();
            let Protocol::Sixel(s) = &b.frames[0].proto else {
                panic!("sixel")
            };
            s.data.clone()
        };
        let (c, o) = (data(clear), data(opaque));
        // `?` is a sixel column with nothing set: the clear corner is a run of those, the opaque one has none
        assert!(c.contains("!12?"), "{c:?}");
        assert!(!o.contains('?'), "{o:?}");
    }

    #[test]
    fn an_encoded_sixel_is_the_transparent_kind() {
        // P2=1: what is not drawn keeps the cell's colour. a P2=0 sixel paints its whole box
        let built = encode(
            &test_picker(),
            test_frames(&[100]),
            EMOTE_H,
            true,
            SixelWrap::Bare,
        )
        .unwrap();
        let Protocol::Sixel(s) = &built.frames[0].proto else {
            panic!("sixel")
        };
        let at = s.data.find("\x1bP").expect("a sixel");
        let head = s.data[at + 2..].split('q').next().unwrap();
        assert!(s.data.contains(";1;0q"), "P2=1 in {head:?}");
    }

    #[test]
    fn the_cells_colour_is_set_around_an_erase_and_a_sixel() {
        use ratatui::style::Color;
        assert_eq!(bg_sgr(Color::Reset), "\x1b[49m");
        assert_eq!(bg_sgr(Color::Rgb(95, 0, 0)), "\x1b[48;2;95;0;0m");
        assert_eq!(bg_sgr(Color::Indexed(52)), "\x1b[48;5;52m");
        assert_eq!(bg_sgr(Color::Blue), "\x1b[44m");
        assert_eq!(bg_sgr(Color::DarkGray), "\x1b[100m");
        let bare = under_colour("\x1b7\x1b[2X\x1b8\x1bPq~\x1b\\", "\x1b[44m");
        assert_eq!(bare, "\x1b[44m\x1b7\x1b[2X\x1b8\x1bPq~\x1b\\\x1b[0m");
        // inside tmux's wrapper the colour rides doubled, or it would set tmux's own
        let wrapped = under_colour("\x1bPtmux;\x1b\x1b7\x1b\x1b8\x1b\\", "\x1b[44m");
        assert_eq!(
            wrapped,
            "\x1bPtmux;\x1b\x1b[44m\x1b\x1b7\x1b\x1b8\x1b\x1b[0m\x1b\\"
        );
    }

    /// the erase must cover every row of the block and put the cursor back
    /// where it was, or the sixel paints at the wrong place.
    #[test]
    fn erase_block_clears_each_row_and_restores_the_cursor() {
        assert_eq!(erase_block(4, 1), "\x1b7\x1b[4X\x1b8");
        assert_eq!(
            erase_block(3, 3),
            "\x1b7\x1b[3X\x1b[B\x1b[3X\x1b[B\x1b[3X\x1b8"
        );
        assert_eq!(erase_block(0, 2), "");
        assert_eq!(erase_block(2, 0), "");
    }

    /// a sixel that was never wrapped (outside tmux, or a wrapper shape we
    /// don't recognise) must pass through untouched, never half-rewritten.
    #[test]
    fn fix_leaves_unwrapped_sixel_alone() {
        use ratatui_image::protocol::sixel::Sixel;
        let mut p = Protocol::Sixel(Sixel {
            data: "\x1bP0;1;0q#0;2;100;50;0#0~~\x1b\\".into(),
            area: Rect::new(0, 0, 2, 2),
            is_tmux: false,
        });
        let Protocol::Sixel(orig) = &p else {
            unreachable!()
        };
        let orig = orig.data.clone();
        fix_tmux_passthrough(&mut p);
        let Protocol::Sixel(after) = &p else {
            unreachable!()
        };
        assert_eq!(after.data, orig);
    }

    #[test]
    fn alpha_over_opaque_replaces() {
        let mut base = RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])); // red
        let over = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 255, 255])); // opaque blue
        alpha_over(&mut base, &over);
        assert_eq!(base.get_pixel(0, 0), &Rgba([0, 0, 255, 255])); // fully covered → blue
    }

    #[test]
    fn alpha_over_transparent_keeps_base() {
        let mut base = RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])); // red
        let over = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 255, 0])); // transparent blue
        alpha_over(&mut base, &over);
        assert_eq!(base.get_pixel(0, 0), &Rgba([255, 0, 0, 255])); // untouched → red
    }

    #[test]
    fn alpha_over_half_blends() {
        let mut base = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255])); // black
        let over = RgbaImage::from_pixel(1, 1, Rgba([255, 255, 255, 128])); // ~50% white
        alpha_over(&mut base, &over);
        let p = base.get_pixel(0, 0);
        assert!((120..=136).contains(&p[0]), "blended ~half: {}", p[0]);
        assert_eq!(p[3], 255); // base was opaque → stays opaque
    }

    #[test]
    fn sample_frame_walks_timeline() {
        let f = |ms: u32| decode::Frame {
            img: RgbaImage::new(1, 1),
            delay_ms: ms,
        };
        let frames = vec![f(100), f(100), f(100)];
        assert_eq!(sample_frame(&frames, 0), 0);
        assert_eq!(sample_frame(&frames, 150), 1);
        assert_eq!(sample_frame(&frames, 250), 2);
        assert_eq!(sample_frame(&frames, 300), 0); // loops
    }

    // ---- dimensions ------------------------------------------------------

    #[test]
    fn square_emote_gets_square_cell_block() {
        // 8x16 cells: 2 rows = 32px tall, so a 1:1 emote needs 4 columns to be
        // square. the old fixed width of 3 made every emote 25% too narrow.
        assert_eq!(width_cells(1.0, 8, 16), 4);
        // 10x20 cells: 2 rows = 40px → 4 columns.
        assert_eq!(width_cells(1.0, 10, 20), 4);
        // a square cell (rare, but valid) → 2 columns for 2 rows.
        assert_eq!(width_cells(1.0, 10, 10), 2);
    }

    #[test]
    fn wide_emote_gets_more_columns() {
        assert_eq!(width_cells(2.0, 8, 16), 8); // 2:1 → 64px → 8 cols
        assert_eq!(width_cells(3.0, 12, 24), 12); // hiii, 96x32: 3:1 in a 48px block → 144px → 12 cols, whole
        assert_eq!(width_cells(0.5, 8, 16), 2); // 1:2 (tall) → 16px → 2 cols
    }

    #[test]
    fn absurd_aspect_is_clamped_not_unbounded() {
        assert_eq!(width_cells(50.0, 8, 16), max_cells(8, 16, EMOTE_H));
        assert_eq!(width_cells(0.0001, 8, 16), 1);
        // a terminal reporting a degenerate cell size must still yield a sane,
        // in-range footprint rather than panicking or dividing by zero.
        assert!((1..=max_cells(0, 0, EMOTE_H)).contains(&width_cells(1.0, 0, 0)));
        assert!((1..=max_cells(8, 16, EMOTE_H)).contains(&width_cells(f32::NAN, 8, 16)));
        assert!((1..=max_cells(8, 16, EMOTE_H)).contains(&width_cells(f32::INFINITY, 8, 16)));
    }

    #[test]
    fn fit_center_fills_exact_block_and_centres() {
        // 32x32 source into a 64x32 block → scaled to 32x32, centred with 16px
        // of transparent padding each side. never stretched.
        let src = RgbaImage::from_pixel(32, 32, Rgba([255, 135, 0, 255]));
        let out = fit_center(&src, 64, 32);
        assert_eq!(out.dimensions(), (64, 32)); // exactly the block
        assert_eq!(out.get_pixel(0, 16)[3], 0); // left pad transparent
        assert_eq!(out.get_pixel(63, 16)[3], 0); // right pad transparent
        assert_eq!(out.get_pixel(32, 16), &Rgba([255, 135, 0, 255])); // centred
    }

    #[test]
    fn fit_center_preserves_aspect_when_downscaling() {
        // a 4:1 source into a square block must letterbox, never squash.
        let src = RgbaImage::from_pixel(128, 32, Rgba([255, 255, 255, 255]));
        let out = fit_center(&src, 32, 32);
        assert_eq!(out.dimensions(), (32, 32));
        assert_eq!(out.get_pixel(16, 0)[3], 0); // top pad
        assert_eq!(out.get_pixel(16, 31)[3], 0); // bottom pad
        assert_eq!(out.get_pixel(16, 16)[3], 255); // image band through the middle
    }

    #[test]
    fn fit_center_upscales_small_sources_to_the_block() {
        let src = RgbaImage::from_pixel(16, 16, Rgba([1, 2, 3, 255]));
        let out = fit_center(&src, 48, 48);
        assert_eq!(out.dimensions(), (48, 48));
        assert_eq!(out.get_pixel(24, 24)[3], 255); // fills, not a 16px speck
    }

    // ---- animation clock -------------------------------------------------

    fn protos(delays: &[u32]) -> Vec<FrameProto> {
        // Protocol has no cheap constructor; Halfblocks::default() is the one
        // variant we can build without a terminal.
        delays
            .iter()
            .map(|&delay_ms| FrameProto {
                proto: Protocol::Halfblocks(Default::default()),
                kitty: None,
                delay_ms,
            })
            .collect()
    }

    #[test]
    fn frame_at_reports_index_and_time_to_flip() {
        let f = protos(&[100, 100, 100]);
        assert_eq!(frame_at(&f, 0, 300), (0, 100));
        assert_eq!(frame_at(&f, 40, 300), (0, 60));
        assert_eq!(frame_at(&f, 150, 300), (1, 50));
        assert_eq!(frame_at(&f, 300, 300), (0, 100)); // loops
    }

    #[test]
    fn the_window_over_bare_delays_floors_a_zero_delay_like_every_tier() {
        // 0 ms counts as MIN_DELAY_MS: 20 + 100 = 120 in all
        let d = [0u32, 100];
        assert_eq!(frame_in(d.iter().copied(), 10, 120), (0, 10));
        assert_eq!(frame_in(d.iter().copied(), 20, 120), (1, 100));
        assert_eq!(frame_in(d.iter().copied(), 130, 120), (0, 10));
        assert_eq!(frame_in([5u32].into_iter(), 99, 20), (0, u64::MAX));
    }

    #[test]
    fn static_image_never_schedules_a_redraw() {
        assert_eq!(frame_at(&protos(&[0]), 12_345, 0).1, u64::MAX);
    }

    // ---- big emotes -------------------------------------------------------

    /// a big emote is its own image, 4 rows tall and twice as wide; its timeline
    /// is the normal one's, frame for frame, since it comes from the same frames.
    #[test]
    fn a_big_build_is_four_rows_and_keeps_the_timeline() {
        let delays = [60, 80, 100, 40];
        let at = |rows| {
            encode(
                &test_picker(),
                test_frames(&delays),
                rows,
                true,
                SixelWrap::Bare,
            )
            .unwrap()
        };
        let (normal, big) = (at(EMOTE_H), at(BIG_H));
        let area = |b: &Built| match &b.frames[0].proto {
            Protocol::Sixel(s) => s.area,
            _ => panic!("sixel"),
        };
        assert_eq!(area(&normal), Rect::new(0, 0, 4, 2));
        assert_eq!(area(&big), Rect::new(0, 0, 8, 4));
        assert_eq!((normal.w_cells, big.w_cells), (4, 8));
        let times = |b: &Built| b.frames.iter().map(|f| f.delay_ms).collect::<Vec<_>>();
        assert_eq!(times(&normal), times(&big));
        assert_eq!(normal.total_ms, big.total_ms);
    }

    /// the one clock plays both sizes: at any instant the big emote shows the
    /// frame the normal one does, and nothing but `begin_frame`'s snapshot moves it.
    #[test]
    fn a_big_emote_shows_the_same_frame_as_the_normal_one_at_the_same_instant() {
        let mut s = EmoteStore::test_store(8, 16);
        let delays = [60, 80, 100, 40];
        s.test_ready_sixel("u/Dance", &delays);
        s.test_ready_sixel(&big_key("u/Dance"), &delays);
        let shown = |s: &EmoteStore, k: &str| {
            s.budget_left.set(DRAW_BUDGET); // a fresh draw: the budget never freezes the test
            s.frame(k).expect("ready");
            let Some(Entry::Ready(a)) = s.cache.get(k) else {
                unreachable!()
            };
            a.shown.get()
        };
        let mut seen = std::collections::BTreeSet::new();
        for now in (0..640).step_by(7) {
            s.now_ms.set(now);
            let (a, b) = (shown(&s, "u/Dance"), shown(&s, &big_key("u/Dance")));
            assert_eq!(a, b, "at {now}ms");
            seen.insert(a);
        }
        assert_eq!(seen.len(), delays.len(), "every frame was shown: {seen:?}");
        // and it is the clock's frame, not a counter of its own
        s.now_ms.set(70);
        assert_eq!(shown(&s, &big_key("u/Dance")), 1);
    }

    /// a held clock keeps every emote on the frame it shows: a redraw a key asked for, or one in a window
    /// nobody looks at, advances nothing and so has no animation frame to write.
    #[test]
    fn a_held_clock_keeps_every_emote_on_the_frame_it_shows_until_it_is_let_go() {
        let mut s = EmoteStore::test_store(8, 16);
        s.test_ready_sixel("u/Dance", &[60, 80, 100, 40]);
        let shown = |s: &EmoteStore| {
            s.begin_frame();
            s.frame("u/Dance").expect("ready");
            let Some(Entry::Ready(a)) = s.cache.get("u/Dance") else {
                unreachable!()
            };
            a.shown.get()
        };
        s.test_clock(0);
        let first = shown(&s);
        s.hold_clock(true);
        for ms in [70, 150, 250, 10_000] {
            s.test_clock(ms);
            assert_eq!(shown(&s), first, "held at {ms}ms");
        }
        s.hold_clock(false);
        s.test_clock(70);
        assert_eq!(shown(&s), 1, "let go: the clock's own frame");
    }

    #[test]
    fn a_big_emote_is_as_wide_as_it_is_tall() {
        assert_eq!(width_cells_in(1.0, 8, 16, BIG_H), 8); // 4 rows of a 1:1 emote
        assert_eq!(width_cells_in(2.0, 8, 16, BIG_H), 16); // wide ones double the cap too
        assert_eq!(width_cells_in(50.0, 8, 16, BIG_H), max_cells(8, 16, BIG_H));
        assert_eq!(max_cells(8, 16, BIG_H), 2 * max_cells(8, 16, EMOTE_H));
        assert_eq!(width_cells_in(1.0, 8, 16, EMOTE_H), width_cells(1.0, 8, 16));
        let key = "https://cdn.7tv.app/emote/ABC/1x.webp\n#w";
        assert_eq!(split_big(&big_key(key)), (key, BIG_H));
        assert_eq!(split_big(key), (key, EMOTE_H));
    }

    // ---- resampling ------------------------------------------------------

    #[test]
    fn subsample_caps_frames_and_keeps_duration() {
        let frames: Vec<(RgbaImage, u32)> = (0..300).map(|_| (RgbaImage::new(1, 1), 20)).collect();
        let out = subsample(frames, MAX_FRAMES);
        assert_eq!(out.len(), MAX_FRAMES);
        let total: u64 = out.iter().map(|f| f.1 as u64).sum();
        assert!(
            (5500..=6500).contains(&total),
            "loop length preserved: {total}"
        );
    }

    #[test]
    fn subsample_leaves_short_animations_alone() {
        let frames: Vec<(RgbaImage, u32)> = (0..10).map(|_| (RgbaImage::new(1, 1), 40)).collect();
        assert_eq!(subsample(frames, MAX_FRAMES).len(), 10);
    }

    // ---- palette stability (the anti-flash property) ----------------------

    #[test]
    fn stabilize_palette_makes_unchanged_regions_byte_identical() {
        // two frames sharing a large static region, differing only in one corner.
        let mut a = RgbaImage::new(32, 32);
        for (x, y, px) in a.enumerate_pixels_mut() {
            *px = Rgba([(x * 7 % 256) as u8, (y * 5 % 256) as u8, 90, 255]);
        }
        let mut b = a.clone();
        for x in 0..8 {
            for y in 0..8 {
                b.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let mut frames = vec![a, b];
        stabilize_palette(&mut frames);
        // the shared region must quantise identically in both frames — that is
        // exactly what stops the sixel dither from boiling between frames.
        let (qa, qb) = (&frames[0], &frames[1]);
        for y in 8..32 {
            for x in 8..32 {
                assert_eq!(qa.get_pixel(x, y), qb.get_pixel(x, y), "drift at {x},{y}");
            }
        }
    }

    #[test]
    fn stabilize_palette_collapses_to_at_most_the_palette_size() {
        let mut f = RgbaImage::new(64, 64);
        for (x, y, px) in f.enumerate_pixels_mut() {
            *px = Rgba([x as u8 * 4, y as u8 * 4, (x + y) as u8, 255]);
        }
        let mut frames = vec![f.clone(), f];
        stabilize_palette(&mut frames);
        let mut seen = std::collections::HashSet::new();
        for px in frames[0].pixels() {
            seen.insert([px[0], px[1], px[2]]);
        }
        assert!(
            seen.len() <= PALETTE_COLORS as usize,
            "{} colors",
            seen.len()
        );
    }

    #[test]
    fn stabilize_palette_noop_on_single_frame() {
        let f = RgbaImage::from_pixel(4, 4, Rgba([1, 2, 3, 255]));
        let mut frames = vec![f.clone()];
        stabilize_palette(&mut frames);
        assert_eq!(frames[0], f);
    }

    // ---- cdn size tiers --------------------------------------------------

    #[test]
    fn held_pictures_are_bounded_by_their_bytes_and_the_ones_on_screen_stay() {
        let mut s = EmoteStore::test_store(8, 16);
        let third = MAX_LIVE_BYTES / 3 + 1;
        for (k, used) in [("a", 1), ("b", 2), ("c", 3), ("d", 10)] {
            s.test_ready(k, 2, &[100]);
            if let Some(Entry::Ready(a)) = s.cache.get_mut(k) {
                a.bytes = third;
                a.used.set(used);
            }
        }
        s.live_bytes = 4 * third;
        // "d" was drawn in the last frame
        s.frame_mark.set(5);
        s.evict();
        assert!(s.live_bytes <= MAX_LIVE_BYTES);
        let held = |s: &EmoteStore, k: &str| s.cache.contains_key(k);
        assert!(!held(&s, "a") && !held(&s, "b"), "the oldest go first");
        assert!(held(&s, "c") && held(&s, "d"));
        // over the budget with everything on screen: nothing is taken from under the viewer
        s.live_bytes = 4 * third;
        s.frame_mark.set(0);
        s.evict();
        assert!(held(&s, "c") && held(&s, "d"));
    }

    #[test]
    fn a_kitty_frame_holds_its_upload_once() {
        #[allow(deprecated)]
        let mut p = Picker::from_fontsize((8, 16));
        p.set_protocol_type(ProtocolType::Kitty);
        let built = encode(
            &p,
            test_frames(&[100, 100]),
            EMOTE_H,
            false,
            SixelWrap::Bare,
        )
        .expect("a kitty frame");
        for f in &built.frames {
            let k = f.kitty.as_ref().expect("its cells");
            assert!(k.bytes() > 0);
            assert!(matches!(f.proto, Protocol::Halfblocks(_)), "no second copy");
            assert_eq!(frame_bytes(f), k.bytes());
        }
    }

    /// where a built picture's time goes, off the network: decoding an animated emote (40 frames, 64px), then
    /// scaling it to the block and encoding every frame as the terminal's own escape (sixel, 10x20 cells),
    /// and how many bytes that escape is. run: `cargo test --release -p heatsync-tui stage_costs -- --ignored
    /// --nocapture`
    #[test]
    #[ignore]
    fn stage_costs() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame, Rgba};
        let mut gif = std::io::Cursor::new(Vec::new());
        {
            let mut enc = GifEncoder::new(&mut gif);
            for i in 0..40u32 {
                let img = RgbaImage::from_fn(64, 64, |x, y| {
                    Rgba([
                        ((x * 4 + i * 6) % 256) as u8,
                        ((y * 4 + i * 3) % 256) as u8,
                        ((x * y + i * 11) % 256) as u8,
                        255,
                    ])
                });
                enc.encode_frame(Frame::from_parts(
                    img,
                    0,
                    0,
                    Delay::from_numer_denom_ms(40, 1),
                ))
                .unwrap();
            }
        }
        let gif = gif.into_inner();
        #[allow(deprecated)]
        let mut p = Picker::from_fontsize((10, 20));
        p.set_protocol_type(ProtocolType::Sixel);
        let (mut dec, mut enc_ms, mut bytes, mut n) = (Vec::new(), Vec::new(), 0, 0);
        for _ in 0..9 {
            let t = Instant::now();
            let d = crate::emote::decode::decode(&gif).expect("a gif decodes");
            dec.push(t.elapsed().as_secs_f64() * 1e3);
            let frames: Vec<(RgbaImage, u32)> =
                d.frames.into_iter().map(|f| (f.img, f.delay_ms)).collect();
            let t = Instant::now();
            let built = encode(&p, frames, EMOTE_H, true, SixelWrap::Bare).expect("it encodes");
            enc_ms.push(t.elapsed().as_secs_f64() * 1e3);
            bytes = built.frames.iter().map(frame_bytes).sum::<usize>();
            n = built.frames.len();
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v[v.len() / 2]
        };
        println!(
            "an animated emote ({n} frames, {} gif bytes): decode {:.1}ms, scale + sixel-encode {:.1}ms, {bytes} bytes of escape to send to the terminal",
            gif.len(),
            med(&mut dec),
            med(&mut enc_ms)
        );
    }

    #[test]
    fn a_picture_is_loading_from_its_ask_to_its_answer() {
        let mut s = EmoteStore::test_store(8, 16);
        let (jobs, _asked) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        s.jobs = jobs;
        s.done = done;
        assert!(!s.loading());
        s.request("u/Blip");
        s.request("u/Blip");
        assert!(s.loading());
        finish
            .send(Done {
                key: "u/Blip".into(),
                built: None,
            })
            .unwrap();
        s.pump();
        assert!(!s.loading(), "one ask, one answer");
    }

    #[test]
    fn a_picture_that_failed_to_load_is_asked_for_again_after_a_wait() {
        let mut s = EmoteStore::test_store(8, 16);
        let (jobs, asked) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        s.jobs = jobs;
        s.done = done;
        let t0 = Instant::now();
        s.request_at("u/Blip", t0);
        assert_eq!(asked.try_iter().count(), 1);
        finish
            .send(Done {
                key: "u/Blip".into(),
                built: None,
            })
            .unwrap();
        s.pump();
        // failed: not asked again at once, nor while it is still loading
        s.request_at("u/Blip", Instant::now());
        assert_eq!(asked.try_iter().count(), 0);
        s.request_at("u/Blip", Instant::now() + Duration::from_secs(20));
        assert_eq!(asked.try_iter().count(), 1, "tried again after its wait");
        s.request_at("u/Blip", Instant::now() + Duration::from_secs(20));
        assert_eq!(asked.try_iter().count(), 0, "one load at a time");
        assert!(matches!(
            s.cache.get("u/Blip"),
            Some(Entry::Loading { fails: 1 })
        ));
    }

    // a warm's load that fails (a 5xx, a timeout, the network down) is nobody's failure: no entry, no count, no
    // wait, no hold. a row that needs the picture asks at once, and draws it when the host answers
    #[test]
    fn a_warmed_picture_that_fails_leaves_no_failure_for_a_row() {
        let mut s = EmoteStore::test_store(8, 16);
        let (jobs, asked) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        s.jobs = jobs;
        s.done = done;
        assert!(s.warm("u/Blip"));
        assert_eq!(asked.try_iter().count(), 1);
        finish
            .send(Done {
                key: "u/Blip".into(),
                built: None,
            })
            .unwrap();
        s.pump();
        assert!(!s.test_asked("u/Blip"), "no entry is left, failed or other");
        assert!(!s.is_held("u/Blip"), "and nothing is held");
        // a row that needs it, now: asked at once, not left to a wait
        s.request("u/Blip");
        assert_eq!(asked.try_iter().count(), 1, "asked at once");
        // the host answers
        let built = encode(
            &test_picker(),
            test_frames(&[100]),
            EMOTE_H,
            true,
            SixelWrap::Bare,
        )
        .expect("a flat square encodes");
        finish
            .send(Done {
                key: "u/Blip".into(),
                built: Some(built),
            })
            .unwrap();
        s.pump();
        assert!(s.cells("u/Blip").is_some(), "drawn once the host answers");
    }

    // a new upload is advertised before the cdn mirror has its file: the first load answers 404, and the row
    // draws it a few seconds on, with no tab switch and no key
    #[test]
    fn a_new_upload_that_404s_first_is_drawn_when_the_mirror_catches_up() {
        #[allow(deprecated)]
        let p = Picker::from_fontsize((8, 16));
        let built = encode(&p, test_frames(&[100]), EMOTE_H, false, SixelWrap::Bare);
        let key = "https://cdn.heatsync.org/uploads/abc.webp";
        let mut s = EmoteStore::test_store(8, 16);
        let (jobs, asked) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        s.jobs = jobs;
        s.done = done;
        let t0 = Instant::now();
        s.request_at(key, t0);
        assert_eq!(asked.try_iter().count(), 1);
        finish
            .send(Done {
                key: key.into(),
                built: None,
            })
            .unwrap();
        s.pump();
        assert!(s.failed(key) && s.cells(key).is_none(), "the name stands");
        // the sweep asks every second: not before its 2s
        assert!(!s.request_at(key, t0 + Duration::from_millis(1_500)));
        assert!(
            s.request_at(key, Instant::now() + Duration::from_secs(2)),
            "asked at 2s"
        );
        assert_eq!(asked.try_iter().count(), 1);
        finish
            .send(Done {
                key: key.into(),
                built,
            })
            .unwrap();
        s.pump();
        assert!(s.cells(key).is_some(), "drawn once the mirror answers");
    }

    // a picture that failed for a row, or that a row is loading, is the row's: a warm leaves it as it is
    #[test]
    fn a_warm_leaves_a_pictures_own_failure_and_load_alone() {
        let mut s = EmoteStore::test_store(8, 16);
        let (jobs, asked) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        s.jobs = jobs;
        s.done = done;
        s.request("u/Row");
        assert!(!s.warm("u/Row"), "a row is loading it");
        assert!(!s.is_held("u/Row"));
        finish
            .send(Done {
                key: "u/Row".into(),
                built: None,
            })
            .unwrap();
        s.pump();
        assert!(
            matches!(s.cache.get("u/Row"), Some(Entry::Failed(_))),
            "its own failure stays"
        );
        assert!(
            !s.warm("u/Row") && !s.is_held("u/Row"),
            "a warm never retries it"
        );
        assert_eq!(asked.try_iter().count(), 1, "only the row's own ask");
    }

    // the network was down for the first tries: the moment any other picture loads, the failed ones are
    // asked for, not left for the end of their wait
    #[test]
    fn a_picture_that_loads_wakes_the_failed_ones_to_be_asked_at_once() {
        #[allow(deprecated)]
        let p = Picker::from_fontsize((8, 16));
        let built = encode(&p, test_frames(&[100]), EMOTE_H, false, SixelWrap::Bare);
        let mut s = EmoteStore::test_store(8, 16);
        let (jobs, asked) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        s.jobs = jobs;
        s.done = done;
        s.request("u/Blip");
        s.request("u/Other");
        assert_eq!(asked.try_iter().count(), 2);
        finish
            .send(Done {
                key: "u/Blip".into(),
                built: None,
            })
            .unwrap();
        s.pump();
        s.request("u/Blip");
        assert_eq!(asked.try_iter().count(), 0, "failed, and its wait is on");
        // the other picture arrives: the network is up
        finish
            .send(Done {
                key: "u/Other".into(),
                built,
            })
            .unwrap();
        s.pump();
        s.request("u/Blip");
        assert_eq!(asked.try_iter().count(), 1, "asked at once");
        // it fails again with the network still bad: the wait is back, no loop of asks
        finish
            .send(Done {
                key: "u/Blip".into(),
                built: None,
            })
            .unwrap();
        s.pump();
        s.request("u/Blip");
        assert_eq!(asked.try_iter().count(), 0);
    }

    #[test]
    fn source_url_upgrades_only_when_the_block_needs_it() {
        let u = "https://cdn.7tv.app/emote/ABC/1x.webp";
        assert_eq!(source_url(u, 32), None); // 1x already covers a 32px block
        assert_eq!(
            source_url(u, 40).as_deref(),
            Some("https://cdn.7tv.app/emote/ABC/2x.webp")
        );
        assert_eq!(
            source_url(u, 100).as_deref(),
            Some("https://cdn.7tv.app/emote/ABC/4x.webp")
        );
    }

    #[test]
    fn source_url_handles_each_cdn_shape() {
        assert_eq!(
            source_url("https://cdn.betterttv.net/emote/ID/1x", 40).as_deref(),
            Some("https://cdn.betterttv.net/emote/ID/2x")
        );
        assert_eq!(
            source_url("https://cdn.frankerfacez.com/emote/1234/1", 40).as_deref(),
            Some("https://cdn.frankerfacez.com/emote/1234/2")
        );
        assert_eq!(
            source_url(
                "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0",
                40
            )
            .as_deref(),
            Some("https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0")
        );
    }

    #[test]
    fn source_url_leaves_unknown_hosts_alone() {
        assert_eq!(source_url("https://example.com/emote.png", 64), None);
    }
}
