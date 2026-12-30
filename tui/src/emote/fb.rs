//! bare Linux console (TTY) emote tier — paints pixels straight to /dev/fb0,
//! the same mechanism notcurses' NCPIXEL_LINUXFB uses, but pure-Rust. we keep
//! the console in TEXT mode (never KD_GRAPHICS): ratatui draws the chat text via
//! the kernel console, and we overlay emote pixels onto the cells reserved for
//! them. lazy background load + shared clock like the terminal tier.
//!
//! a frame goes: `tick` (is the console showing us?) → layout `push`es → `seal`
//! the finished buffer (mark the cells the text layer must not touch) → `paint`
//! pixels → the text is released. pixels first, and the text layer never writes
//! a cell an emote owns, so there is no blank gap to flash. at rest nothing is
//! written at all.
//!
//! the whole thing is linux-only; on other platforms `open` returns None and the
//! methods are no-ops, so the caller needs no cfg and the windows/mac .exe is
//! unaffected (the framebuffer binding is itself gated to linux).

use std::cell::RefCell;

use ratatui::buffer::Buffer;

/// a queued emote at an (absolute) cell position, `w` x `h` cells reserved.
/// only the linux painter reads the fields — elsewhere the queue just drains.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct Placement {
    pub col: u16,
    pub row: u16,
    pub w: u16,
    pub h: u16,
    pub url: String,
    /// decided when pushed: on screen, loaded, inside the frame's budget.
    pub paint: bool,
}

/// where an emoji's picture is (see [`FbEmotes::emoji`]). off linux every emoji is `Missing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Slot {
    Ready,
    /// asked for: its cells are held blank until it lands.
    Loading,
    /// no picture will come (no colour emoji font, the font has no glyph for it).
    Missing,
}

/// why a video did not start (off linux nothing does, the console tier is not there).
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum VideoErr {
    /// libmpv is not installed.
    NoLib,
    /// the player would not start.
    Failed,
}

/// the placement key of the one video rectangle (an emote's key is a url, so this never collides).
pub const VIDEO_KEY: &str = "video:";

/// what the loop must do before this frame's draw.
#[derive(Default, Debug, PartialEq)]
pub struct Tick {
    /// wipe the screen first (the console just came back, or the pane moved)
    pub clear: bool,
    /// draw even if nothing else changed
    pub redraw: bool,
}

pub struct FbEmotes {
    #[cfg(target_os = "linux")]
    inner: linux::Inner,
    // pending is platform-agnostic so layout can push without cfg.
    pending: RefCell<Vec<Placement>>,
}

impl FbEmotes {
    /// open the framebuffer sized to the current cell grid, or None if this
    /// isn't a usable Linux console (wrong platform, no /dev/fb0, no perms).
    pub fn open(_cols: u16, _rows: u16) -> Option<FbEmotes> {
        if super::switch::names_only() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let inner = linux::Inner::open(_cols, _rows)?;
            Some(FbEmotes {
                inner,
                pending: RefCell::new(Vec::new()),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    /// begin loading an emote (idempotent).
    pub fn request(&self, _url: &str) {
        #[cfg(target_os = "linux")]
        self.inner.request(_url);
    }

    /// drain finished loads into the cache.
    pub fn pump(&mut self) {
        #[cfg(target_os = "linux")]
        self.inner.pump();
    }

    /// an emoji's picture (a key from `emojikey`): asked for the first time it is
    /// seen, so the cells can be held while it is built.
    pub fn emoji(&self, _key: &str) -> Slot {
        #[cfg(target_os = "linux")]
        {
            self.inner.emoji(_key)
        }
        #[cfg(not(target_os = "linux"))]
        Slot::Missing
    }

    /// this emote's width in cells once it's decoded + scaled, else None. width
    /// is per-emote (its real aspect), so nothing is stretched to fit.
    pub fn cells(&self, _url: &str) -> Option<u16> {
        #[cfg(target_os = "linux")]
        {
            self.inner.cells(_url)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// footprint of a not-yet-loaded emote, reserved up front so the chat does
    /// not reflow when images land.
    pub fn square_cells(&self) -> u16 {
        #[cfg(target_os = "linux")]
        {
            self.inner.square_cells()
        }
        #[cfg(not(target_os = "linux"))]
        1
    }

    /// [`Self::square_cells`] for a big emote (4 rows tall).
    pub fn big_square_cells(&self) -> u16 {
        #[cfg(target_os = "linux")]
        {
            self.inner.big_square_cells()
        }
        #[cfg(not(target_os = "linux"))]
        2
    }

    /// the width every badge slot is, picture or letter.
    pub fn badge_cells(&self) -> u16 {
        #[cfg(target_os = "linux")]
        {
            self.inner.badge_cells()
        }
        #[cfg(not(target_os = "linux"))]
        2
    }

    /// one console cell in pixels (width, height), the size a video's still is laid out by.
    pub fn cell_px(&self) -> (u16, u16) {
        #[cfg(target_os = "linux")]
        {
            self.inner.cell_px()
        }
        #[cfg(not(target_os = "linux"))]
        (8, 16)
    }

    /// did this picture's load fail (and is it not being tried again right now)?
    pub fn failed(&self, _key: &str) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.inner.failed(_key)
        }
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// how long until the soonest-flipping emote on screen changes frame — the
    /// event loop sleeps exactly this long so animations run at their authored
    /// fps. None while the console is not showing us: nobody can see the flip.
    pub fn next_flip_in(&self) -> Option<std::time::Duration> {
        #[cfg(target_os = "linux")]
        {
            self.inner.next_flip_in()
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// play `url` (a live page) as a picture at the top of the chat. what is missing says so: no
    /// libmpv, or a player that would not start. a video already playing is replaced.
    pub fn video_open(&self, _url: &str) -> Result<(), VideoErr> {
        #[cfg(target_os = "linux")]
        {
            self.inner.video_open(_url)
        }
        #[cfg(not(target_os = "linux"))]
        Err(VideoErr::NoLib)
    }

    /// stop the video: its rows go back to the chat at the next draw.
    pub fn video_stop(&self) {
        #[cfg(target_os = "linux")]
        self.inner.video_stop();
    }

    pub fn video_on(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.inner.video_on()
        }
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// the rectangle in cells the video takes of a chat area `cols` x `rows`, or None while nothing
    /// plays or the pane is too small (then the picture waits).
    pub fn video_rect(&self, _cols: u16, _rows: u16) -> Option<(u16, u16)> {
        #[cfg(target_os = "linux")]
        {
            self.inner.video_rect(_cols, _rows)
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// true once when the stream is over (or never opened): the video is gone, say so.
    pub fn video_ended(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.inner.video_ended()
        }
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// once per loop turn, before the draw: re-ask whether the console is
    /// showing us (on a short ttl), and say what the draw must do about it.
    pub fn tick(&self) -> Tick {
        self.pending.borrow_mut().clear();
        #[cfg(target_os = "linux")]
        {
            self.inner.tick()
        }
        #[cfg(not(target_os = "linux"))]
        Tick::default()
    }

    /// the terminal said focus moved: ask again at the next tick. only a
    /// trigger — the answer always comes from asking.
    pub fn ask(&self) {
        #[cfg(target_os = "linux")]
        self.inner.ask();
    }

    /// queue an emote to be painted at a cell position (called during layout).
    pub fn push(&self, col: u16, row: u16, w: u16, h: u16, url: &str) {
        #[cfg(target_os = "linux")]
        let paint = self.inner.admit(url);
        #[cfg(not(target_os = "linux"))]
        let paint = false;
        self.pending.borrow_mut().push(Placement {
            col,
            row,
            w,
            h,
            url: url.to_string(),
            paint,
        });
    }

    /// inside the draw, once the frame is built: keep the placements whose cells
    /// are still reserved (a popup drawn over them wins) and mark those cells so
    /// the diff never emits them.
    pub fn seal(&self, _buf: &mut Buffer) {
        let queued = std::mem::take(&mut *self.pending.borrow_mut());
        #[cfg(target_os = "linux")]
        self.inner.seal(&queued, _buf);
        #[cfg(not(target_os = "linux"))]
        let _ = queued;
    }

    /// put the sealed emotes on screen.
    pub fn paint(&self) {
        #[cfg(target_os = "linux")]
        self.inner.paint();
    }

    /// after the text is out: after a shown frame, watch the pixels closely for
    /// a moment and repair any a late redraw took; and, once on the edge into
    /// tmux copy mode, have tmux rebuild its snapshot now that the cells are clean.
    pub fn finish(&self) {
        #[cfg(target_os = "linux")]
        self.inner.finish();
    }
}

/// the console tier on a pretend framebuffer (memory), always showing us.
#[cfg(all(test, target_os = "linux"))]
impl FbEmotes {
    pub fn test(
        dev: std::sync::Arc<dyn super::fbdev::Dev>,
        fmt: super::fbpack::Format,
        cell_w: u32,
        cell_h: u32,
    ) -> FbEmotes {
        FbEmotes {
            inner: linux::Inner::test(dev, fmt, cell_w, cell_h),
            pending: RefCell::new(Vec::new()),
        }
    }

    /// an emoji's picture is `img`, built as the loader builds it.
    pub fn test_ready_emoji(&self, fmt: &super::fbpack::Format, key: &str, img: image::RgbaImage) {
        self.inner.test_ready_emoji(fmt, key, img);
    }

    /// `key` is ready as `img`, `w_cells` wide.
    pub fn test_ready(
        &self,
        fmt: &super::fbpack::Format,
        key: &str,
        w_cells: u16,
        img: &image::RgbaImage,
    ) {
        self.inner.test_ready(fmt, key, w_cells, img);
    }

    /// wait for the emoji loader's answer on `key`: it returns the moment the answer lands. the ceiling is
    /// only for a loader that died (a busy machine runs this test beside a thousand others and the
    /// loader thread can wait a long time for a core; a short clock here went red without any fault).
    pub fn test_settle(&mut self, key: &str) -> Slot {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            self.pump();
            let s = self.emoji(key);
            if s != Slot::Loading || std::time::Instant::now() > until {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// entries in the picture cache.
    pub fn test_cached(&self) -> usize {
        self.inner.test_cached()
    }

    /// a video that plays from `src`, with no player.
    pub fn test_video(&self, src: Box<dyn super::fbvideo::Source>) {
        self.inner.test_video(src);
    }

    /// the number of the picture last painted (0: none yet).
    pub fn test_seq(&self) -> u64 {
        self.inner.test_seq()
    }

    /// whether the pretend console shows us (it always did; this lets a test look away).
    pub fn test_shown(&self, shown: bool) {
        self.inner.test_shown(shown);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use ratatui::buffer::Buffer;

    use super::{Placement, Slot, Tick, VideoErr, VIDEO_KEY};
    use crate::emote::fbcells::claim;
    use crate::emote::fbdev::{Dev, Framebuffer};
    use crate::emote::fbemoji::Ledger;
    use crate::emote::fbload::{frame_at, loader, Entry, Job};
    use crate::emote::fbmeter::Meter;
    use crate::emote::fbpack::Format;
    use crate::emote::fbpaint::{Item, Painter};
    use crate::emote::fbstage::{Edge, Stage};
    use crate::emote::fbvideo::{self, Source, Video};
    use crate::emote::fbvis::Host;
    use crate::emote::render::{width_cells, width_cells_in, BADGE_H, BIG_H};
    use crate::emote::retry::Failed;

    /// how often the answer to "is the console showing us?" is re-read — a
    /// `tmux` fork is ~2ms, fine at this rate, far too much per animation frame.
    const ASK_EVERY: Duration = Duration::from_millis(250);
    /// the close watch after a shown frame.
    const BURST_SPAN: Duration = Duration::from_millis(30);
    const BURST_STEP: Duration = Duration::from_micros(500);

    /// a placement that will really be painted this frame.
    struct Sealed {
        col: u16,
        row: u16,
        w: u16,
        h: u16,
        url: String,
    }

    pub struct Inner {
        host: Host,
        /// the pane's top-left in console cells. under tmux a pane can move or
        /// resize at any time, so it's re-read with every visibility answer.
        origin: Cell<(u16, u16)>,
        asked_at: Cell<Instant>,
        ask_now: Cell<bool>,
        /// the console client that showed us last — the one to redraw when we hide.
        tty: RefCell<Option<String>>,
        stage: RefCell<Stage>,
        painter: RefCell<Painter>,
        sealed: RefCell<Vec<Sealed>>,
        cell_w: u32,
        cell_h: u32,
        cache: RefCell<HashMap<String, Entry>>,
        jobs: Sender<Job>,
        /// emoji pictures, built on their own thread (fbemoji.rs) into the same cache.
        emoji_jobs: Sender<Job>,
        emoji_held: RefCell<Ledger>,
        done: Receiver<crate::emote::fbload::Done>,
        start: Instant,
        square_w: u16,
        big_square_w: u16,
        badge_w: u16,
        /// ms until the soonest flip among animations painted last — what the
        /// event loop sleeps on. off-screen animations schedule nothing.
        next_flip: Cell<u64>,
        fmt: Format,
        /// the stream playing at the top of the chat, if any.
        video: RefCell<Option<Video>>,
        /// a test's say on whether the console shows us (None: ask the host).
        #[cfg(test)]
        look: Cell<Option<bool>>,
    }

    impl Inner {
        pub fn open(cols: u16, rows: u16) -> Option<Inner> {
            // the framebuffer tier needs the kernel console to be what's actually
            // on screen. two ways that's true — bare console, or tmux whose client
            // is attached from one. inside tmux we must NOT trust WAYLAND_DISPLAY /
            // DISPLAY: those are inherited from the tmux server's environment at
            // session-create time and say nothing about where the client is now.
            // `client_termname` is the authoritative answer, so it alone gates the
            // tmux path.
            let host = Host::detect()?;
            let fb = Framebuffer::new("/dev/fb0").ok()?;
            let v = &fb.var_screen_info;
            if v.xres == 0 || v.yres == 0 || cols == 0 || rows == 0 || !Format::supported(v) {
                return None;
            }
            let fmt = Format::from_info(v, &fb.fix_screen_info);
            // cell size in pixels ≈ the console font cell. it must be derived
            // from the WHOLE console grid, never the pane: inside a split, pane
            // cols/rows are a fraction of the screen and would inflate the cell.
            let (grid_cols, grid_rows) = host.grid().unwrap_or((cols, rows));
            if grid_cols == 0 || grid_rows == 0 {
                return None;
            }
            let cell_w = (v.xres / grid_cols as u32).max(1);
            let cell_h = (v.yres / grid_rows as u32).max(1);
            let origin0 = host.read().map_or((0, 0), |r| r.origin);
            let dev: Arc<dyn Dev> = Arc::new(fb);
            let meter = Meter::from_env(Arc::clone(&dev), fmt.bpp.min(4));
            Some(Inner::with(host, origin0, dev, fmt, meter, cell_w, cell_h))
        }

        fn with(
            host: Host,
            origin0: (u16, u16),
            dev: Arc<dyn Dev>,
            fmt: Format,
            meter: Option<Meter>,
            cell_w: u32,
            cell_h: u32,
        ) -> Inner {
            let (jt, jr) = mpsc::channel::<Job>();
            let (dt, dr) = mpsc::channel();
            let (cw, ch) = (cell_w as u16, cell_h as u16);
            let lf = fmt.clone();
            let et_done = dt.clone();
            thread::spawn(move || loader(cw, ch, lf, jr, dt));
            let (et, er) = mpsc::channel::<Job>();
            let ef = fmt.clone();
            thread::spawn(move || crate::emote::fbemoji::loader(cw, ch, ef, er, et_done));
            let emoji_held = RefCell::new(Ledger::for_screen(&fmt));
            let now = Instant::now();
            Inner {
                host,
                origin: Cell::new(origin0),
                // the first tick asks at once: nothing is painted before an answer
                asked_at: Cell::new(now),
                ask_now: Cell::new(true),
                tty: RefCell::new(None),
                stage: RefCell::new(Stage::default()),
                painter: RefCell::new(Painter::new(dev, fmt.clone(), meter)),
                sealed: RefCell::new(Vec::new()),
                cell_w,
                cell_h,
                cache: RefCell::new(HashMap::new()),
                jobs: jt,
                emoji_jobs: et,
                emoji_held,
                done: dr,
                start: now,
                square_w: width_cells(1.0, cw, ch),
                big_square_w: width_cells_in(1.0, cw, ch, BIG_H),
                badge_w: width_cells_in(1.0, cw, ch, BADGE_H),
                next_flip: Cell::new(u64::MAX),
                fmt,
                video: RefCell::new(None),
                #[cfg(test)]
                look: Cell::new(None),
            }
        }

        /// on a pretend screen that is always showing us: the tests' framebuffer.
        #[cfg(test)]
        pub fn test(dev: Arc<dyn Dev>, fmt: Format, cell_w: u32, cell_h: u32) -> Inner {
            Inner::with(Host::Shown, (0, 0), dev, fmt, None, cell_w, cell_h)
        }

        /// load `url` unless it is loaded or loading; one that failed loads again once its wait is
        /// over (see `retry`).
        pub fn request(&self, url: &str) {
            let now = Instant::now();
            let mut cache = self.cache.borrow_mut();
            let fails = match cache.get(url) {
                None => 0,
                Some(Entry::Failed(f)) => match f.due(now) {
                    Some(n) => n,
                    None => return,
                },
                Some(_) => return,
            };
            cache.insert(url.to_string(), Entry::Loading { fails });
            if self
                .jobs
                .send(Job {
                    url: url.to_string(),
                })
                .is_err()
            {
                cache.insert(url.to_string(), Entry::Failed(Failed::for_good(now)));
            }
        }

        #[cfg(test)]
        pub fn test_ready_emoji(&self, fmt: &Format, key: &str, img: image::RgbaImage) {
            let (cw, ch) = (self.cell_w as u16, self.cell_h as u16);
            let a = crate::emote::fbemoji::build(cw, ch, fmt, key, |_, _| Some(img)).unwrap();
            self.cache
                .borrow_mut()
                .insert(key.to_string(), Entry::Ready(a));
        }

        /// a stack (or any key but an emoji's) is ready as `img`, `w_cells` wide, as the loader packs it.
        #[cfg(test)]
        pub fn test_ready(&self, fmt: &Format, key: &str, w_cells: u16, img: &image::RgbaImage) {
            let frame = crate::emote::fbload::FbFrame {
                packed: Arc::new(crate::emote::fbpack::pack_image(fmt, img)),
                delay_ms: crate::emote::render::MIN_DELAY_MS,
            };
            let anim = crate::emote::fbload::Anim {
                frames: vec![frame],
                w_cells,
                total_ms: u64::from(crate::emote::render::MIN_DELAY_MS),
            };
            self.cache
                .borrow_mut()
                .insert(key.to_string(), Entry::Ready(anim));
        }

        #[cfg(test)]
        pub fn test_cached(&self) -> usize {
            self.cache.borrow().len()
        }

        pub fn emoji(&self, key: &str) -> Slot {
            let mut cache = self.cache.borrow_mut();
            match cache.get(key) {
                Some(Entry::Ready(_)) => return Slot::Ready,
                Some(Entry::Loading { .. }) => return Slot::Loading,
                Some(Entry::Failed(_)) => return Slot::Missing,
                None => {}
            }
            let job = Job {
                url: key.to_string(),
            };
            if self.emoji_jobs.send(job).is_err() {
                return Slot::Missing;
            }
            cache.insert(key.to_string(), Entry::Loading { fails: 0 });
            Slot::Loading
        }

        pub fn pump(&mut self) {
            let now = Instant::now();
            let mut cache = self.cache.borrow_mut();
            let mut came = false;
            while let Ok(d) = self.done.try_recv() {
                if crate::emote::emojikey::parse(&d.url).is_some() {
                    // an emoji is the font's answer: no picture now is none later
                    let mut held = self.emoji_held.borrow_mut();
                    let gone = match d.anim {
                        Some(a) if !a.frames.is_empty() => {
                            let bytes = a.frames.iter().map(|f| f.packed.bytes.len()).sum();
                            let gone = held.built(&d.url, bytes);
                            cache.insert(d.url, Entry::Ready(a));
                            gone
                        }
                        _ => {
                            let gone = held.missing(&d.url);
                            cache.insert(d.url, Entry::Failed(Failed::for_good(now)));
                            gone.into_iter().collect()
                        }
                    };
                    for k in gone {
                        cache.remove(&k);
                    }
                    continue;
                }
                let fails = match cache.get(&d.url) {
                    Some(Entry::Loading { fails }) => *fails,
                    _ => 0,
                };
                let e = match d.anim {
                    Some(a) if !a.frames.is_empty() => {
                        came = true;
                        Entry::Ready(a)
                    }
                    _ => Entry::Failed(Failed::again_for(&d.url, fails, now)),
                };
                cache.insert(d.url, e);
            }
            // a picture came, so the network is up: the ones that failed are asked for now
            if came {
                for e in cache.values_mut() {
                    if let Entry::Failed(f) = e {
                        f.wake();
                    }
                }
            }
        }

        pub fn square_cells(&self) -> u16 {
            self.square_w
        }

        pub fn big_square_cells(&self) -> u16 {
            self.big_square_w
        }

        pub fn badge_cells(&self) -> u16 {
            self.badge_w
        }

        pub fn cell_px(&self) -> (u16, u16) {
            (self.cell_w as u16, self.cell_h as u16)
        }

        pub fn failed(&self, key: &str) -> bool {
            matches!(self.cache.borrow().get(key), Some(Entry::Failed(_)))
        }

        /// width in cells once built, else None (which is also the "not ready
        /// yet, show the emote's name instead" signal).
        pub fn cells(&self, url: &str) -> Option<u16> {
            match self.cache.borrow().get(url) {
                Some(Entry::Ready(a)) => Some(a.w_cells),
                _ => None,
            }
        }

        pub fn next_flip_in(&self) -> Option<Duration> {
            let flip = self.stage.borrow().flip_in(self.next_flip.get());
            let video = self.video.borrow().as_ref().and_then(Video::wake);
            match (flip, video) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        }

        /// start `url` playing; whatever played before stops.
        pub fn video_open(&self, url: &str) -> Result<(), VideoErr> {
            if !crate::emote::fbmpv::available() {
                return Err(VideoErr::NoLib);
            }
            let src = crate::emote::fbmpv::open(url, &self.fmt, "").ok_or(VideoErr::Failed)?;
            self.video_start(Box::new(src));
            Ok(())
        }

        fn video_start(&self, src: Box<dyn Source>) {
            let shown = self.stage.borrow().visible;
            *self.video.borrow_mut() = Some(Video::new(src, shown));
            self.stage.borrow_mut().force_repaint();
        }

        #[cfg(test)]
        pub fn test_video(&self, src: Box<dyn Source>) {
            self.video_start(src);
        }

        #[cfg(test)]
        pub fn test_seq(&self) -> u64 {
            self.video.borrow().as_ref().map_or(0, Video::seq)
        }

        #[cfg(test)]
        pub fn test_shown(&self, shown: bool) {
            self.look.set(Some(shown));
            self.ask_now.set(true);
        }

        pub fn video_stop(&self) {
            // dropping the source ends the player; the rectangle's cells fall back to the chat
            if self.video.borrow_mut().take().is_some() {
                self.stage.borrow_mut().force_repaint();
            }
        }

        pub fn video_on(&self) -> bool {
            self.video.borrow().is_some()
        }

        pub fn video_rect(&self, cols: u16, rows: u16) -> Option<(u16, u16)> {
            let mut v = self.video.borrow_mut();
            let v = v.as_mut()?;
            let r = fbvideo::rect(cols, rows, self.cell_w, self.cell_h);
            v.set_rect(r, self.cell_w, self.cell_h);
            r
        }

        pub fn video_ended(&self) -> bool {
            let over = self.video.borrow_mut().as_mut().is_some_and(Video::ended);
            if over {
                self.video_stop();
            }
            over
        }

        pub fn ask(&self) {
            self.ask_now.set(true);
        }

        pub fn tick(&self) -> Tick {
            let now = Instant::now();
            let mut st = self.stage.borrow_mut();
            st.frame_start();
            let mut t = Tick::default();
            if self.ask_now.get() || self.asked_at.get().elapsed() >= ASK_EVERY {
                self.ask_now.set(false);
                self.asked_at.set(now);
                // a failed question is "not visible": painting blind is the bug
                let reading = self.host.read();
                let seen = reading.as_ref().is_some_and(|r| r.visible);
                #[cfg(test)]
                let seen = self.look.get().unwrap_or(seen);
                let in_mode = reading.as_ref().is_some_and(|r| r.in_mode);
                if let Some(r) = reading {
                    if seen {
                        *self.tty.borrow_mut() = r.tty;
                    }
                    if r.origin != self.origin.get() {
                        self.origin.set(r.origin);
                        if st.visible && seen {
                            // the pane moved: what we painted is in the wrong place
                            st.force_repaint();
                            t.clear = true;
                            t.redraw = true;
                        }
                    }
                }
                match st.read(seen, in_mode) {
                    Edge::Shown => {
                        // the screen and the text model start clean, in step
                        t.clear = true;
                        t.redraw = true;
                    }
                    Edge::Hidden => {
                        // pixels painted in the moments before we noticed
                        // are wiped by tmux's own redraw of that client
                        self.host.refresh(self.tty.borrow().as_deref());
                        self.painter.borrow_mut().forget();
                        self.next_flip.set(u64::MAX);
                        // cells go back to plain NBSP so the model is clean
                        t.redraw = true;
                    }
                    Edge::Same if seen => {
                        self.painter.borrow_mut().verify();
                    }
                    Edge::Same => {}
                }
            }
            // the picture and its sound run only while the console shows this pane
            if let Some(v) = self.video.borrow_mut().as_mut() {
                v.set_shown(st.visible);
            }
            t
        }

        /// at layout time: will this placement really be painted this frame?
        pub fn admit(&self, url: &str) -> bool {
            let ready = if url == VIDEO_KEY {
                self.video
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|v| v.frame().is_some())
            } else {
                matches!(self.cache.borrow().get(url), Some(Entry::Ready(_)))
            };
            self.stage.borrow_mut().admit(ready)
        }

        pub fn seal(&self, queued: &[Placement], buf: &mut Buffer) {
            let sealed = queued
                .iter()
                .filter(|p| p.paint && claim(buf, p.col, p.row, p.w, p.h, true))
                .map(|p| Sealed {
                    col: p.col,
                    row: p.row,
                    w: p.w,
                    h: p.h,
                    url: p.url.clone(),
                })
                .collect();
            *self.sealed.borrow_mut() = sealed;
        }

        pub fn paint(&self) {
            let sealed = std::mem::take(&mut *self.sealed.borrow_mut());
            let mut st = self.stage.borrow_mut();
            let now = self.start.elapsed().as_millis() as u64;
            let (ox, oy) = self.origin.get();
            let (cw, ch) = (self.cell_w as usize, self.cell_h as usize);
            let cache = self.cache.borrow();
            let shot = sealed
                .iter()
                .any(|s| s.url == VIDEO_KEY)
                .then(|| self.video.borrow_mut().as_mut().and_then(Video::frame))
                .flatten();
            let mut items = Vec::with_capacity(sealed.len());
            let mut soonest = u64::MAX;
            for s in &sealed {
                if s.url == VIDEO_KEY {
                    // the newest picture: a new one has a new idx, so the painter writes it
                    if let Some(shot) = &shot {
                        items.push(Item {
                            x: (s.col as usize + ox as usize) * cw,
                            y: (s.row as usize + oy as usize) * ch,
                            w: s.w as usize * cw,
                            h: s.h as usize * ch,
                            url: &s.url,
                            idx: shot.seq as usize,
                            frame: &shot.pic,
                        });
                    }
                    continue;
                }
                let Some(Entry::Ready(a)) = cache.get(&s.url) else {
                    continue;
                };
                let (idx, flip_in) = frame_at(&a.frames, now, a.total_ms);
                if a.frames.len() > 1 {
                    soonest = soonest.min(flip_in);
                }
                items.push(Item {
                    x: (s.col as usize + ox as usize) * cw,
                    y: (s.row as usize + oy as usize) * ch,
                    w: s.w as usize * cw,
                    h: s.h as usize * ch,
                    url: &s.url,
                    idx,
                    frame: &a.frames[idx].packed,
                });
            }
            self.next_flip.set(soonest);
            let force = st.take_force();
            self.painter.borrow_mut().paint(&items, force);
        }

        pub fn finish(&self) {
            let (burst, resync) = {
                let mut st = self.stage.borrow_mut();
                (st.take_burst(), st.take_resync())
            };
            if burst {
                self.painter.borrow_mut().burst(BURST_SPAN, BURST_STEP);
            }
            if resync {
                self.host.resync_mode();
            }
        }
    }
}
