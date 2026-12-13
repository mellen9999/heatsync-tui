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
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::blit::Blitter;
use super::da1;
use super::kittycells::KittyPic;
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use ratatui::layout::Rect;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::Resize;

use super::decode;
use crate::http;
use heatsync_core::emote::Layer;

/// inline emote height in cells. 2 rows so emotes read big; messages containing
/// a ready emote get EMOTE_H rows in the layout. WIDTH is per-emote — derived
/// from the emote's real aspect and the terminal's cell aspect — so a square
/// emote renders square and a wide one isn't crushed into a square hole.
pub const EMOTE_H: u16 = 2;
/// a big emote-only line's emote height in cells: EMOTE_H times the rule's scale.
pub const BIG_H: u16 = EMOTE_H * heatsync_core::only::BIG_SCALE;
/// widest an emote may get, in cells. a hostile 20:1 image can't eat the row.
/// a big emote is as many times wider as it is taller.
pub(crate) const MAX_W: u16 = 8;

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
    key.strip_suffix(ZEBRA_TAG)
        .unwrap_or(key)
        .ends_with(BADGE_TAG)
}

/// the cache key of a picture drawn on a zebra stripe: its own key plus a tag, so
/// it is its own image, flattened onto the stripe colour instead of black. only
/// the tiers that cannot blend alpha (sixel, the console) ever ask for one.
const ZEBRA_TAG: &str = "\n\u{1}z";

pub(crate) fn zebra_key(key: &str) -> String {
    format!("{key}{ZEBRA_TAG}")
}

/// read by the console tier alone (a sixel keeps its clear pixels and needs no stripe copy)
#[cfg(target_os = "linux")]
pub(crate) fn is_zebra_key(key: &str) -> bool {
    key.ends_with(ZEBRA_TAG)
}

/// a cache key's own stack key and the rows it is drawn at.
pub(crate) fn split_big(key: &str) -> (&str, u16) {
    let key = key.strip_suffix(ZEBRA_TAG).unwrap_or(key);
    if let Some(k) = key.strip_suffix(BADGE_TAG) {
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
/// picture fetchers: downloads at once, about what a browser opens to one host. the cpu half of a
/// load runs on a few builders apart (see `EmoteStore::new`).
pub(crate) const LOADERS: usize = 8;
/// graphics blits per draw. exceeding it FREEZES animation on the frames already
/// shown — it never blanks an emote (a blank frame is exactly the flash we're
/// removing). a raid still can't firehose the pty.
const DRAW_BUDGET: usize = 96;
/// per-frame delay floor (50fps ceiling) — matches decode's floor so a malformed
/// emote can't spin the animator.
pub(crate) const MIN_DELAY_MS: u32 = 20;
/// colors in the shared per-emote palette. under sixel's 256 with headroom.
const PALETTE_COLORS: u32 = 200;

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

struct FrameProto {
    proto: Protocol,
    /// kitty tier: this frame as placeholder cells + its upload (see kittycells). `proto` is not drawn then.
    kitty: Option<KittyPic>,
    delay_ms: u32,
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

struct Job {
    key: String, // one url, or base+overlay urls joined by '\n' (a stack)
}
/// a job's layers with their bytes (`None`: a download failed), on the way to a builder.
struct Fetched {
    key: String,
    layers: Option<Vec<(Layer, Vec<u8>)>>,
}
struct Done {
    key: String,
    built: Option<Built>,
}
struct Built {
    frames: Vec<FrameProto>,
    w_cells: u16,
    total_ms: u64,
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
    cache: HashMap<String, Entry>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    start: Instant,
    /// animation clock snapshotted once per draw, so every emote in a frame is
    /// sampled at the SAME instant (deterministic frame, exact flip scheduling).
    now_ms: Cell<u64>,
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
    /// sixel placements queued by this draw (see blit.rs).
    blit: RefCell<Blitter>,
    /// kitty uploads this draw needs the terminal to have before the frame's cells arrive.
    uploads: RefCell<Vec<String>>,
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
        let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
        let (done_tx, done_rx) = mpsc::channel::<Done>();
        // loads run off the render thread in two pools. joining a channel drops ~30 jobs at
        // once, each mostly a wait on a cdn (7tv's is ~180ms a round trip from the us west
        // coast, a long animation seconds): LOADERS fetchers download side by side. what they
        // bring is decoded, scaled and encoded by a few builders, so a passive-cooled box never
        // spins every core on decode, and the big frame buffers live on those few threads only.
        // a fetcher waits while LOADERS downloads already wait for a builder, so bytes never pile up.
        let jobs_rx = Arc::new(Mutex::new(jobs_rx));
        let (fetched_tx, fetched_rx) = mpsc::sync_channel::<Fetched>(LOADERS);
        let fetched_rx = Arc::new(Mutex::new(fetched_rx));
        let builders = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(2, 4);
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
        for _ in 0..LOADERS {
            let (rx, tx) = (Arc::clone(&jobs_rx), fetched_tx.clone());
            thread::spawn(move || fetcher(ch, &rx, &tx));
        }
        for _ in 0..builders {
            let (rx, tx) = (Arc::clone(&fetched_rx), done_tx.clone());
            let p = picker.clone();
            thread::spawn(move || builder(&p, &rx, &tx, wrap));
        }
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
                if let Some(o) = tmux_outer_protocol_now() {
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
            outer_ok,
            pane_off,
            watcher,
            last_area: Cell::new(Rect::default()),
            square_w,
            big_square_w,
            badge_w,
            cache: HashMap::new(),
            jobs: jobs_tx,
            done: done_rx,
            start: Instant::now(),
            now_ms: Cell::new(0),
            next_flip_ms: Cell::new(u64::MAX),
            budget_left: Cell::new(DRAW_BUDGET),
            lru: Cell::new(0),
            frame_mark: Cell::new(0),
            live_frames: 0,
            live_bytes: 0,
            blit: RefCell::new(Blitter::default()),
            uploads: RefCell::new(Vec::new()),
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

    /// how many pictures the chat may hold at once: capped only where tmux keeps the sixel itself
    /// (see picbudget.rs). passthrough pictures are the outer terminal's, which has no such cap.
    pub fn picture_cap(&self) -> Option<usize> {
        (self.tmux && self.native).then_some(crate::picbudget::TMUX)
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

    fn request_at(&mut self, key: &str, now: Instant) {
        let fails = match self.cache.get(key) {
            None => 0,
            Some(Entry::Failed(f)) => match f.due(now) {
                Some(n) => n,
                None => return,
            },
            Some(_) => return,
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
        }
    }

    /// drain finished loads into the cache. called on the data tick. returns true
    /// if ≥1 emote finished loading (the caller forces a full re-emit — see below).
    pub fn pump(&mut self) -> bool {
        let mut loaded = false;
        let stamp = self.lru.get();
        let now = Instant::now();
        while let Ok(d) = self.done.try_recv() {
            let fails = match self.cache.get(&d.key) {
                Some(Entry::Loading { fails }) => *fails,
                _ => 0,
            };
            let entry = match d.built {
                Some(b) if !b.frames.is_empty() => {
                    let bytes = b.frames.iter().map(frame_bytes).sum();
                    self.live_frames += b.frames.len();
                    self.live_bytes += bytes;
                    Entry::Ready(Anim {
                        frames: b.frames,
                        w_cells: b.w_cells,
                        total_ms: b.total_ms,
                        shown: Cell::new(0),
                        used: Cell::new(stamp),
                        bytes,
                    })
                }
                _ => Entry::Failed(super::retry::Failed::again(fails, now)),
            };
            if let Some(Entry::Ready(old)) = self.cache.insert(d.key, entry) {
                // a re-request replacing itself
                self.live_frames -= old.frames.len();
                self.live_bytes -= old.bytes;
            }
            loaded = true;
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
                Entry::Ready(a) if a.used.get() < mark => Some((a.used.get(), k.clone())),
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
        self.now_ms.set(self.start.elapsed().as_millis() as u64);
        self.budget_left.set(DRAW_BUDGET);
        self.next_flip_ms.set(u64::MAX);
        self.frame_mark.set(self.lru.get());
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

    /// can rows of this pane be scrolled for real? sixel only, and only where
    /// the terminal (or tmux, which keeps sixel in its own grid) owns the
    /// pixels — passthrough images are invisible to tmux's scroll.
    pub fn scroll_ok(&self) -> bool {
        self.proto == ProtocolType::Sixel && self.sync_ok()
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
            // resized or moved: the offset is stale until the watcher re-asks.
            self.pane_off.store(NO_OFFSET, Ordering::Relaxed);
            if let Some(w) = &self.watcher {
                w.unpark();
            }
        }
        let emits = self.blit.borrow_mut().take_emits(area);
        let off = self.pane_off.load(Ordering::Relaxed);
        let mut off = Offset::new((off != NO_OFFSET).then_some(((off >> 16) as u16, off as u16)));
        if emits.is_empty() {
            return Ok(());
        }
        for q in emits {
            let Some(Entry::Ready(a)) = self.cache.get(&q.key) else {
                continue;
            };
            let Some(f) = a.frames.get(q.idx) else {
                continue;
            };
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
                        let w = passthrough_at(&i.data, o, (q.rect.x, q.rect.y));
                        crossterm::queue!(out, crossterm::style::Print(w))?;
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
                let wrapped = off
                    .known()
                    .filter(|_| q.in_place && self.tmux && self.native)
                    .map(|o| {
                        let size = (q.rect.width, q.rect.height);
                        passthrough_in_place(&s.data, o, (q.rect.x, q.rect.y), size, &on)
                    });
                if let Some(w) = &wrapped {
                    crossterm::queue!(out, crossterm::style::Print(w))?;
                } else {
                    crossterm::queue!(
                        out,
                        crossterm::cursor::MoveTo(q.rect.x, q.rect.y),
                        crossterm::style::Print(under_colour(&s.data, &on))
                    )?;
                }
            }
        }
        out.flush()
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

/// cell size in pixels via TIOCGWINSZ (crossterm reads the tty geometry, never
/// stdin). None when the terminal reports no pixel dimensions to divide by.
fn cell_pixels() -> Option<(u16, u16)> {
    let ws = crossterm::terminal::window_size().ok()?;
    if ws.width == 0 || ws.height == 0 || ws.columns == 0 || ws.rows == 0 {
        return None;
    }
    Some((ws.width / ws.columns, ws.height / ws.rows))
}

/// inside tmux, ask tmux for the attached client's terminal (the OUTER emulator,
/// which tmux masks behind TERM=tmux-256color) and map it to a forced graphics
/// protocol: kitty for kitty/ghostty, iterm2 for wezterm, sixel for foot/mlterm.
/// None → the outer terminal isn't a known graphics-capable one → text tier.
/// this is how we get inline emotes in tmux without a stdin-stealing query.
fn tmux_outer_protocol() -> Option<(ProtocolType, bool)> {
    tmux_outer_protocol_now().flatten()
}

/// like [`tmux_outer_protocol`], but keeps "couldn't ask tmux / no client
/// attached" (outer None) apart from "a client is attached and it has no
/// graphics" (Some(None)) — the runtime re-check must not flip the tier on a
/// momentary detach.
///
/// the bool is "tmux draws sixel itself": tmux >= 3.4 built with sixel lists
/// `sixel` in the client's termfeatures, parses sixel an app prints into the
/// pane, keeps it in its own grid and re-emits it on every redraw. raw sixel
/// then survives pane repaints; passthrough sixel (invisible to tmux) doesn't.
fn tmux_outer_protocol_now() -> Option<Option<(ProtocolType, bool)>> {
    let text = crate::emote::tmuxpass::tmux_bounded(
        &[],
        &[
            "display-message",
            "-p",
            "#{client_termname}|#{client_termtype}|#{client_termfeatures}",
        ],
    )?
    .to_lowercase();
    let mut f = text.splitn(3, '|');
    let (term, kind, feats) = (
        f.next().unwrap_or(""),
        f.next().unwrap_or(""),
        f.next().unwrap_or(""),
    );
    Some(outer_protocol(term, kind, feats))
}

/// the protocol for the terminal around tmux. `termtype` is what the terminal answered when tmux asked
/// it who it is (xterm's version query: "kitty(0.51.1)", "ghostty 1.4.0", "WezTerm 2026…") and is the one
/// signal that survives tmux: `termname` is the outer TERM, and wezterm's is plain xterm-256color unless
/// its terminfo is installed. each is looked at, either one naming a terminal is enough.
/// the bool is "tmux draws sixel itself" (see above).
fn outer_protocol(termname: &str, termtype: &str, features: &str) -> Option<(ProtocolType, bool)> {
    let is = |n: &str| termname.contains(n) || termtype.contains(n);
    let native = features.split(',').any(|f| f == "sixel");
    // contour is left out of the sixel list on purpose: a sixel that came around tmux lands at its own
    // cursor, the status row (measured: pictures drawn over the bar), and a tmux that draws it itself
    // is unproven
    // prefer kitty (flicker-free, in-place image updates) wherever the outer
    // terminal supports it; sixel only where that's the terminal's best option.
    if is("kitty") || is("ghostty") {
        Some((ProtocolType::Kitty, false))
    } else if is("wezterm") {
        // wezterm draws iterm2 images; its kitty support has no unicode placeholders
        Some((ProtocolType::Iterm2, false))
    } else if termname.starts_with("foot") || termtype.starts_with("foot") || is("mlterm") {
        Some((ProtocolType::Sixel, native))
    } else {
        None
    }
}

/// how a frame's sixel reaches the outer terminal.
#[derive(Clone, Copy)]
enum SixelWrap {
    /// no tmux: the crate's output as is.
    Bare,
    /// tmux without sixel support: DCS passthrough, re-escaped (see below).
    Passthrough,
    /// tmux that draws sixel itself: plain sixel, tmux owns the pixels.
    Native,
}

/// the plain sixel (`ESC P ... ESC \\`) inside the crate's tmux wrapper. the crate
/// writes `ESC Ptmux;` + its own escape-doubled cell clear + the sixel + `ESC \\`;
/// the clear is dropped here (its cursor-down/up clamps at the bottom row and drops
/// the image a row high), callers put `erase_block` in its place. None for any
/// other shape, so a future encoder change leaves the sixel untouched.
fn peel_tmux(data: &str) -> Option<String> {
    let body = data.strip_prefix("\x1bPtmux;")?.strip_suffix("\x1b\\")?;
    let at = body.find("\x1b\x1bP")?;
    let sixel = format!("\x1b{}", &body[at + 2..]);
    (sixel.starts_with("\x1bP") && sixel.ends_with("\x1b\\")).then_some(sixel)
}

/// peel the crate's passthrough wrapper off a sixel so tmux sees the plain
/// sixel and keeps it in its own grid (redrawn with the pane, never torn by a
/// repaint). cleared cells first, same as the passthrough path, so a loading
/// placeholder name can't show through. non-matching shapes are left alone.
fn unwrap_tmux_passthrough(proto: &mut Protocol) {
    let Protocol::Sixel(s) = proto else {
        return;
    };
    let Some(sixel) = peel_tmux(&s.data) else {
        return;
    };
    s.data = format!("{}{sixel}", blank_block(s.area.width, s.area.height));
    s.is_tmux = false;
}

/// an iterm2 picture without the cell clear ratatui-image puts in front of it. that clear walks the
/// cursor down and up again (which clamps at the bottom row and lands the picture a row high), and the
/// cells under the picture are already blank: `draw` fills them with NBSP, which the diff writes over
/// whatever was there. inside tmux the wrapper comes off too. any other shape is left alone.
fn peel_iterm2_clear(proto: &mut Protocol) {
    let Protocol::ITerm2(i) = proto else {
        return;
    };
    if i.is_tmux {
        // `ESC P tmux ; <clear> ESC ESC ] 1337 ; File=... BEL ESC \`: the bare escape is what sits
        // between the doubled ESC and the BEL. it is wrapped again, at an absolute cell, on its way out
        let found = i.data.find("\x1b\x1b]1337;File=").zip(i.data.rfind('\x07'));
        // a BEL before the marker is not the end of this picture: that shape is left alone
        if let Some(bare) = found.and_then(|(at, end)| i.data.get(at + 1..=end)) {
            i.data = bare.to_owned();
        }
        return;
    }
    if let Some(at) = i.data.find("\x1b]1337;File=") {
        i.data.drain(..at);
    }
}

/// re-escape ratatui-image's tmux passthrough wrapper. THIS is the flicker.
///
/// passthrough is `ESC Ptmux;` + payload + `ESC \`, and every ESC inside the
/// payload must be DOUBLED — tmux halves them again and forwards the result to
/// the outer terminal, ending the sequence at the first undoubled `ESC \`.
/// ratatui-image 8.1.1 only doubles the sixel's LEADING escape; the `ESC \`
/// that terminates the sixel itself is left single. so tmux ends the
/// passthrough on the sixel's own terminator and forwards a sixel with NO
/// string terminator. foot then sits in sixel-parsing state consuming whatever
/// tmux writes next — our chat text — as image data, until the next emote's
/// stray terminator finally closes it. text disappears into images, images land
/// a frame late: that's the flicker.
///
/// so unwrap what the crate built and re-wrap it correctly. anything that
/// doesn't match the crate's exact shape is left untouched, so a future encoder
/// change degrades to today's behaviour instead of emitting a mangled escape.
///
/// the sixel is also prefixed with an ERASE of its own cell block, because a
/// second thing goes wrong under tmux. while an emote loads, the layout parks
/// the truncated name in the cells it reserved; the frame it turns ready, the
/// layout writes spaces there instead — but ratatui-image marks every cell of
/// an image `skip`, so ratatui never EMITS those spaces and the name is never
/// erased. in a bare terminal the pixels simply cover the stale glyphs. tmux is
/// not a bare terminal: passthrough pixels are invisible to it, its own screen
/// still holds the name, and it repaints that name over the emote. erasing the
/// block from inside the same string fixes the ordering for good — one cursor
/// save, `ECH` per row, restore, then the pixels land on cleared cells.
fn fix_tmux_passthrough(proto: &mut Protocol) {
    let Protocol::Sixel(s) = proto else {
        return;
    };
    if !s.is_tmux {
        return;
    }
    let Some(sixel) = peel_tmux(&s.data) else {
        return;
    };
    s.data = format!(
        "{}\x1bPtmux;{}\x1b\\",
        erase_block(s.area.width, s.area.height),
        sixel.replace('\x1b', "\x1b\x1b")
    );
}

/// the pane offset for one `blit`: what the watcher last stored, else asked of tmux at most ONCE for
/// the whole batch (after a resize every picture is re-emitted at once; a fork per picture was a
/// frame hitch). a pane that is not on screen answers None, and that answer is kept too.
struct Offset {
    at: Option<(u16, u16)>,
    asked: bool,
}

impl Offset {
    fn new(at: Option<(u16, u16)>) -> Offset {
        Offset { at, asked: false }
    }

    /// what is known without asking.
    fn known(&self) -> Option<(u16, u16)> {
        self.at
    }

    fn get(&mut self, ask: impl FnOnce() -> Option<(u16, u16)>) -> Option<(u16, u16)> {
        if self.at.is_none() && !self.asked {
            self.asked = true;
            self.at = ask();
        }
        self.at
    }
}

/// packed pane offset meaning "unknown".
const NO_OFFSET: u32 = u32::MAX;

/// tmux format: visible flag, pane left/top, and rows a top status line takes.
const PANE_FMT: &str = "#{&&:#{window_active},#{pane_active}} #{pane_left} #{pane_top} \
#{?#{==:#{status-position},top},#{?#{==:#{status},off},0,#{?#{==:#{status},on},1,#{status}}},0}";

/// where this pane's top-left cell is on the outer terminal, None when the pane
/// isn't the visible one (tmux with `allow-passthrough on` drops hidden panes'
/// passthrough, `all` forwards it — to the wrong place).
fn pane_offset() -> Option<(u16, u16)> {
    let pane = std::env::var("TMUX_PANE").ok()?;
    let out = crate::emote::tmuxpass::tmux_bounded(
        &[],
        &["display-message", "-p", "-t", &pane, PANE_FMT],
    )?;
    parse_pane_offset(&out)
}

fn parse_pane_offset(s: &str) -> Option<(u16, u16)> {
    let mut f = s.split_whitespace();
    let visible = f.next()? == "1";
    let left: u16 = f.next()?.parse().ok()?;
    let top: u16 = f.next()?.parse().ok()?;
    let status: u16 = f.next()?.parse().ok()?;
    visible.then_some((left, top + status))
}

/// a native-mode sixel as tmux passthrough, for a frame that replaces the one before it in place.
/// tmux forwards the payload to the outer terminal at the OUTER cursor, so it saves that cursor,
/// jumps to the absolute cell (pane offset + rect, 1-based), sets the cells' colour, blanks the block,
/// paints, and restores — all inside the passthrough, every ESC doubled so tmux forwards it intact.
/// the block is blanked each frame: a sixel with see-through pixels leaves what is under them, so
/// without it the last frame's pixels would stay wherever this frame is clear (a trail). the blank is
/// by absolute position, not the native erase: that one saves the cursor too, and the save does not nest.
fn passthrough_in_place(
    native: &str,
    off: (u16, u16),
    at: (u16, u16),
    size: (u16, u16),
    set: &str,
) -> String {
    let sixel = native.find("\x1bP").map_or(native, |i| &native[i..]);
    let cell = |row: u16| format!("\x1b[{};{}H", off.1 + at.1 + row + 1, off.0 + at.0 + 1);
    let mut body = String::from(set);
    for row in 0..size.1 {
        body.push_str(&format!("{}\x1b[{}X", cell(row), size.0));
    }
    body.push_str(&cell(0));
    body.push_str(sixel);
    body.push_str("\x1b[0m");
    passthrough_at(&body, off, at)
}

/// any picture escape (`ESC ... `, not wrapped) as tmux passthrough at the absolute outer cell of
/// pane cell `at`: save the outer cursor, move, paint, restore, every ESC doubled.
fn passthrough_at(sixel: &str, off: (u16, u16), at: (u16, u16)) -> String {
    let payload = format!(
        "\x1b7\x1b[{};{}H{sixel}\x1b8",
        off.1 + at.1 + 1,
        off.0 + at.0 + 1
    );
    format!("\x1bPtmux;{}\x1b\\", payload.replace('\x1b', "\x1b\x1b"))
}

/// the escape that sets a background colour (`Reset` = the terminal's own).
fn bg_sgr(c: ratatui::style::Color) -> String {
    use ratatui::style::Color::*;
    let n = match c {
        Reset => return "\x1b[49m".into(),
        Rgb(r, g, b) => return format!("\x1b[48;2;{r};{g};{b}m"),
        Indexed(i) => return format!("\x1b[48;5;{i}m"),
        Black => 40,
        Red => 41,
        Green => 42,
        Yellow => 43,
        Blue => 44,
        Magenta => 45,
        Cyan => 46,
        Gray => 47,
        DarkGray => 100,
        LightRed => 101,
        LightGreen => 102,
        LightYellow => 103,
        LightBlue => 104,
        LightMagenta => 105,
        LightCyan => 106,
        White => 107,
    };
    format!("\x1b[{n}m")
}

/// `data` (an erase, then a sixel) with the cells' colour set around it. a tmux passthrough wrapper
/// carries its escapes doubled, so the colour goes inside it, or it would set tmux's colour, not the
/// terminal's.
fn under_colour(data: &str, set: &str) -> String {
    const OFF: &str = "\x1b[0m";
    match data
        .strip_prefix("\x1bPtmux;")
        .and_then(|d| d.strip_suffix("\x1b\\"))
    {
        Some(body) => format!(
            "\x1bPtmux;{}{body}{}\x1b\\",
            set.replace('\x1b', "\x1b\x1b"),
            OFF.replace('\x1b', "\x1b\x1b")
        ),
        None => format!("{set}{data}{OFF}"),
    }
}

/// blank a `w`x`h` cell block at the cursor and leave the cursor exactly where
/// it started. DECSC/DECRC rather than cursor-up: at the bottom of the screen a
/// cursor-down is clamped and the matching cursor-up would land a row high,
/// dropping the image one row off its cells.
fn erase_block(w: u16, h: u16) -> String {
    if w == 0 || h == 0 {
        return String::new();
    }
    let mut out = String::from("\x1b7"); // DECSC — save cursor
    for row in 0..h {
        out.push_str(&format!("\x1b[{w}X")); // ECH — erase w cells, cursor stays
        if row + 1 < h {
            out.push_str("\x1b[B"); // CUD — next row of the block
        }
    }
    out.push_str("\x1b8"); // DECRC — restore cursor
    out
}

/// `erase_block` for a picture tmux keeps in its own grid: spaces, not an erase. tmux drops every
/// picture on a row an erase touches (ECH frees the whole line's images), so a badge's erase took
/// the badge beside it and an emote's took the line's badges; a space frees only the picture under
/// it. each row starts from the saved cursor, so a block at the right edge never lands a cell off.
fn blank_block(w: u16, h: u16) -> String {
    if w == 0 || h == 0 {
        return String::new();
    }
    let row = " ".repeat(usize::from(w));
    let mut out = String::from("\x1b7");
    for r in 0..h {
        if r > 0 {
            out.push_str(&format!("\x1b8\x1b[{r}B"));
        }
        out.push_str(&row);
    }
    out.push_str("\x1b8");
    out
}

/// a terminal the environment cannot name, but called xterm: it is asked what it draws (device
/// attributes), and only one that says sixel gets pictures. st, vte and alacritty answer without it and
/// keep the names; a terminal that does not answer within the wait keeps them too.
fn terminal_says_sixel() -> bool {
    let term = std::env::var("TERM").unwrap_or_default();
    da1::worth_asking(&term) && da1::ask_stdio(DA1_WAIT) == da1::Ask::Sixel
}

/// a terminal the environment named is trusted for what it answers. one that was only asked is trusted
/// for sixel alone: wezterm and contour answer the kitty query too, and a kitty picture on them is a row
/// of empty boxes.
fn answer_is_trusted(asked: bool, proto: ProtocolType) -> bool {
    !asked || proto == ProtocolType::Sixel
}

/// how long a terminal gets to answer the device-attributes question (slow ssh links still make it).
const DA1_WAIT: Duration = Duration::from_millis(500);

/// what `diag` prints about terminal pictures: the choice the app would make and the reason, in the same
/// order it decides. asks the terminal (device attributes) only where the app would.
pub fn tier_report() -> Vec<String> {
    let term = std::env::var("TERM").unwrap_or_default();
    if super::switch::names_only() {
        return vec![
            "pictures are OFF: the config file has emotes=names".into(),
            "(to turn them on again, delete that line or set emotes=pictures)".into(),
        ];
    }
    if let Some(bad) = crate::config::unknown_emotes_value_now() {
        // not understood, so pictures stay on: say it before the rest of the verdict
        let mut lines = vec![format!(
            "the config file has emotes={bad}, which is not understood: use emotes=names or emotes=pictures"
        )];
        lines.extend(tier_choice(&term));
        return lines;
    }
    tier_choice(&term)
}

/// the picture decision for this terminal (see [`tier_report`]).
fn tier_choice(term: &str) -> Vec<String> {
    if std::env::var_os("TMUX").is_some() {
        return vec![match tmux_outer_protocol_now() {
            None => "tmux: no client to ask, so no pictures yet".into(),
            Some(None) => {
                "tmux: the terminal around it is not one that draws pictures here: names".into()
            }
            Some(Some((p, _))) => format!("tmux: the terminal around it draws {p:?}: pictures"),
        }];
    }
    if graphics_capable_env() {
        return vec![format!(
            "TERM={term} names a terminal that draws pictures: pictures"
        )];
    }
    if da1::worth_asking(term) {
        return vec![match da1::ask_stdio(DA1_WAIT) {
            da1::Ask::Sixel => format!(
                "TERM={term} says nothing, but the terminal answers that it draws sixel: pictures"
            ),
            da1::Ask::NoSixel => {
                format!("TERM={term}: the terminal answers that it does not draw sixel: names")
            }
            da1::Ask::Silent => format!(
                "TERM={term}: the terminal did not answer in {}ms: names",
                DA1_WAIT.as_millis()
            ),
            da1::Ask::NotATerminal => format!(
                "TERM={term}: this output is not a terminal, so it was not asked (run diag in the terminal itself)"
            ),
        }];
    }
    vec![format!(
        "TERM={term} is not a terminal that draws pictures: names"
    )]
}

/// can the terminal draw kitty pictures through unicode placeholders, the only kind this app uses?
/// contour speaks the kitty protocol without them.
fn kitty_placeholders_ok() -> bool {
    !std::env::var("TERM").is_ok_and(|t| t.contains("contour"))
}

/// heuristic: is this terminal known to support (and answer a query for) an
/// inline-graphics protocol? conservative — false for anything unrecognized,
/// including the linux tty (`TERM=linux`), which has no graphics and only 16
/// colors. detection is env-only; we never touch stdin here.
fn graphics_capable_env() -> bool {
    let e = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let term = e("TERM").unwrap_or_default();
    let prog = e("TERM_PROGRAM").unwrap_or_default();

    // kitty graphics protocol
    if e("KITTY_WINDOW_ID").is_some() || term.contains("kitty") || term.contains("ghostty") {
        return true;
    }
    // foot (sixel)
    if term.starts_with("foot") {
        return true;
    }
    // wezterm (sixel/kitty/iterm2)
    if prog == "WezTerm" || e("WEZTERM_EXECUTABLE").is_some() {
        return true;
    }
    // iterm2 / mintty (iterm2 inline images)
    if prog == "iTerm.app" || e("ITERM_SESSION_ID").is_some() || term.contains("mintty") {
        return true;
    }
    // other sixel-capable emulators
    if term.contains("mlterm") || term.contains("contour") || term.contains("st-") {
        return true;
    }
    // VTE (gnome-terminal etc.) gained sixel in 0.78 → VTE_VERSION >= 7800
    if let Some(v) = e("VTE_VERSION") {
        if v.parse::<u32>().map(|n| n >= 7800).unwrap_or(false) {
            return true;
        }
    }
    false
}

/// the frame showing at `now_ms` (cumulative-delay window, looping) and how many
/// ms remain before it flips. `(0, u64::MAX)` for a static image — nothing to
/// schedule.
fn frame_at(frames: &[FrameProto], now_ms: u64, total_ms: u64) -> (usize, u64) {
    frame_in(frames.iter().map(|f| f.delay_ms), now_ms, total_ms)
}

/// [`frame_at`] over bare delays: the one copy of the cumulative-delay window, for every tier's
/// frame type and for the layer sampler.
pub(crate) fn frame_in(
    delays: impl ExactSizeIterator<Item = u32>,
    now_ms: u64,
    total_ms: u64,
) -> (usize, u64) {
    if delays.len() <= 1 || total_ms == 0 {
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
    let cap = (MAX_W * (rows / EMOTE_H).max(1)) as i64;
    ((want_px / cw.max(1) as f32).round() as i64).clamp(1, cap) as u16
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
fn resize_straight(src: &RgbaImage, nw: u32, nh: u32, filter: FilterType) -> RgbaImage {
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
fn train_factor(px: usize) -> i32 {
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
fn alpha_over(base: &mut RgbaImage, over: &RgbaImage) {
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
fn sample_frame(frames: &[decode::Frame], t_ms: u64) -> usize {
    let total: u64 = frames
        .iter()
        .map(|f| f.delay_ms.max(MIN_DELAY_MS) as u64)
        .sum();
    frame_in(frames.iter().map(|f| f.delay_ms), t_ms, total).0
}

/// emote CDNs serve fixed size tiers and the emote set hands us the smallest
/// (1x = 32px). that's pixel-perfect on an 8×16 cell but has to be UPSCALED —
/// i.e. blurred — on terminals with larger cells. pick the smallest tier that
/// covers `min_px`. None → the url shape is unknown, or 1x already covers it.
fn source_url(url: &str, min_px: u32) -> Option<String> {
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
/// we were given if the higher tier 404s or the host is unknown.
fn fetch_at(url: &str, min_px: u32) -> Option<Vec<u8>> {
    if let Some(alt) = source_url(url, min_px) {
        if let Some(bytes) = http::image_bytes(&alt) {
            return Some(bytes);
        }
    }
    http::image_bytes(url)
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

/// the next item off a queue the pool shares. the lock is held only while receiving: the holder
/// blocks on recv, takes one, releases, and works, so its siblings take the next ones. `None` once
/// the store is gone (the app is closing).
fn take<T>(queue: &Mutex<Receiver<T>>) -> Option<T> {
    queue.lock().ok()?.recv().ok()
}

/// one of the LOADERS fetchers: a job's layers, downloaded at the cdn tier its block needs
/// (`cell_h` pixels a row), handed on to the builders.
fn fetcher(cell_h: u16, jobs: &Mutex<Receiver<Job>>, out: &SyncSender<Fetched>) {
    while let Some(job) = take(jobs) {
        let (stack, rows) = split_big(&job.key);
        let layers = fetch_stack(stack, u32::from(rows) * u32::from(cell_h.max(1)));
        if out
            .send(Fetched {
                key: job.key,
                layers,
            })
            .is_err()
        {
            return;
        }
    }
}

/// one of the few builders: decode, composite, scale and encode what a fetcher brought.
fn builder(
    picker: &Picker,
    fetched: &Mutex<Receiver<Fetched>>,
    done: &Sender<Done>,
    wrap: SixelWrap,
) {
    // a sixel pixel is on or off: the see-through ones are cut out so the cell's own colour shows
    // (see `cut_out`). kitty and iterm2 blend alpha themselves.
    let flatten = picker.protocol_type() == ProtocolType::Sixel;
    while let Some(Fetched { key, layers }) = take(fetched) {
        let (_, rows) = split_big(&key);
        let built = layers
            .and_then(composite_fetched)
            .and_then(|frames| encode(picker, frames, rows, flatten, wrap));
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
    composite_fetched(fetch_stack(key, min_px)?)
}

/// every layer of a stack with its bytes: the network half of [`composite_frames`].
fn fetch_stack(key: &str, min_px: u32) -> Option<Vec<(Layer, Vec<u8>)>> {
    heatsync_core::emote::split_key(key)
        .into_iter()
        .map(|spec| {
            let bytes = fetch_at(&spec.url, min_px)?;
            Some((spec, bytes))
        })
        .collect()
}

/// decode, effects and composite: the cpu half of [`composite_frames`].
fn composite_fetched(fetched: Vec<(Layer, Vec<u8>)>) -> Option<Vec<(RgbaImage, u32)>> {
    let mut layers: Vec<decode::Decoded> = Vec::new();
    for (spec, bytes) in fetched {
        let mut layer = decode::decode(&bytes).ok()?;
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
    // canvas = base (first layer) native size; overlays resize onto it.
    let (tw, th) = layers[0].frames.first()?.img.dimensions();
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
            for layer in &layers {
                let f = &layer.frames[sample_frame(&layer.frames, t)];
                if f.img.dimensions() == (tw, th) {
                    alpha_over(&mut c, &f.img);
                } else {
                    let r = image::imageops::resize(&f.img, tw, th, FilterType::Lanczos3);
                    alpha_over(&mut c, &r);
                }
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

/// scale every frame to exactly its `rows`-tall cell block, share one palette
/// across the animation, and encode to the terminal's inline-graphics protocol.
/// the frames' delays are kept as they are, so a big and a normal build of one
/// emote have the same timeline. any failure → None.
fn encode(
    picker: &Picker,
    frames: Vec<(RgbaImage, u32)>,
    rows: u16,
    cut: bool,
    wrap: SixelWrap,
) -> Option<Built> {
    let (cw, ch) = picker.font_size();
    let block_h = rows as u32 * ch.max(1) as u32;
    let frames = subsample(frames, MAX_FRAMES);
    let (sw, sh) = frames.first()?.0.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let w_cells = width_cells_in(aspect_for(rows, sw, sh), cw, ch, rows);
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

/// an 8x16 pixel cell terminal that speaks sixel, no terminal needed.
#[cfg(test)]
fn test_picker() -> Picker {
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
    pub(crate) fn test_store(cw: u16, ch: u16) -> EmoteStore {
        EmoteStore {
            proto: ProtocolType::Halfblocks,
            tmux: false,
            native: false,
            outer_ok: Arc::new(AtomicBool::new(true)),
            pane_off: Arc::new(AtomicU32::new(NO_OFFSET)),
            watcher: None,
            last_area: Cell::new(Rect::default()),
            square_w: width_cells(1.0, cw, ch),
            big_square_w: width_cells_in(1.0, cw, ch, BIG_H),
            badge_w: width_cells_in(1.0, cw, ch, BADGE_H),
            cache: HashMap::new(),
            jobs: mpsc::channel().0,
            done: mpsc::channel().1,
            start: Instant::now(),
            now_ms: Cell::new(0),
            next_flip_ms: Cell::new(u64::MAX),
            budget_left: Cell::new(DRAW_BUDGET),
            lru: Cell::new(0),
            frame_mark: Cell::new(0),
            live_frames: 0,
            live_bytes: 0,
            blit: RefCell::new(Blitter::default()),
            uploads: RefCell::new(Vec::new()),
        }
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
        self
    }

    /// `key` is decoded for real: square frames, sixel-encoded at the rows the key
    /// asks for, on an 8x16 pixel cell grid, one frame per delay.
    pub(crate) fn test_ready_sixel(&mut self, key: &str, delays: &[u32]) {
        let (_, rows) = split_big(key);
        let built = encode(
            &test_picker(),
            test_frames(delays),
            rows,
            true,
            SixelWrap::Bare,
        )
        .expect("a flat square encodes");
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
        let Some(earlier) = s.start.checked_sub(Duration::from_millis(1500)) else {
            return; // a machine up for under two seconds
        };
        s.start = earlier;
        let mut out = Vec::new();
        s.animate(&mut out).unwrap();
        assert_eq!(sixels(&out), 1, "the one that moved");
        assert!(s.next_flip_in().is_some(), "and the next flip is booked");
        let mut out = Vec::new();
        s.animate(&mut out).unwrap();
        assert!(out.is_empty(), "nothing moved since");
        assert_eq!(sixels(&full(&s)), 0, "both are still known to be on screen");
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
        assert_eq!(width_cells(0.5, 8, 16), 2); // 1:2 (tall) → 16px → 2 cols
    }

    #[test]
    fn absurd_aspect_is_clamped_not_unbounded() {
        assert_eq!(width_cells(50.0, 8, 16), MAX_W);
        assert_eq!(width_cells(0.0001, 8, 16), 1);
        // a terminal reporting a degenerate cell size must still yield a sane,
        // in-range footprint rather than panicking or dividing by zero.
        assert!((1..=MAX_W).contains(&width_cells(1.0, 0, 0)));
        assert!((1..=MAX_W).contains(&width_cells(f32::NAN, 8, 16)));
        assert!((1..=MAX_W).contains(&width_cells(f32::INFINITY, 8, 16)));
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

    #[test]
    fn a_big_emote_is_as_wide_as_it_is_tall() {
        assert_eq!(width_cells_in(1.0, 8, 16, BIG_H), 8); // 4 rows of a 1:1 emote
        assert_eq!(width_cells_in(2.0, 8, 16, BIG_H), 16); // wide ones double the cap too
        assert_eq!(width_cells_in(50.0, 8, 16, BIG_H), MAX_W * 2);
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
