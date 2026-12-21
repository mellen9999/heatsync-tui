//! the decoder behind a console video: libmpv's software render api. the library is opened at run time
//! (dlopen), so the binary needs no libmpv and starts as before without one. mpv plays the stream with
//! its own clock and its own audio, so picture and sound stay in step; on a poll of 15 times a second
//! the newest picture is drawn once, at the rectangle's exact pixel size (mpv scales and letterboxes it),
//! straight into one of a few frames that are reused, in the screen's own bytes when it can be.
//! nothing is allocated per frame.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};
use std::time::Duration;

use super::fbpack::{Format, PackedFrame};
use super::fbvideo::{Shot, Source, FPS};

/// pictures kept for reuse: the one being drawn, the one on screen, the painter's remembered one,
/// the one waiting in the slot, and a spare.
const POOL: usize = 5;
/// 360p at most, the lightest picture that still reads as the stream (twitch's own 360p tier).
const FORMAT: &str = "best[height<=360]/worst";

const PARAM_API_TYPE: c_int = 1;
const PARAM_SW_SIZE: c_int = 17;
const PARAM_SW_FORMAT: c_int = 18;
const PARAM_SW_STRIDE: c_int = 19;
const PARAM_SW_POINTER: c_int = 20;
const UPDATE_FRAME: u64 = 1;
const EVENT_NONE: c_int = 0;
const EVENT_END_FILE: c_int = 7;
const END_EOF: c_int = 0;
const END_ERROR: c_int = 4;

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

type Handle = *mut c_void;

/// the handful of libmpv calls this uses, found by name.
#[derive(Clone, Copy)]
struct Api {
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    set_option: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_property: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    destroy: unsafe extern "C" fn(Handle),
    wait_event: unsafe extern "C" fn(Handle, f64) -> *const Event,
    rc_create: unsafe extern "C" fn(*mut Handle, Handle, *mut Param) -> c_int,
    rc_update: unsafe extern "C" fn(Handle) -> u64,
    rc_render: unsafe extern "C" fn(Handle, *mut Param) -> c_int,
    rc_free: unsafe extern "C" fn(Handle),
}

fn load() -> Option<Api> {
    let lib = ["libmpv.so.2\0", "libmpv.so.1\0", "libmpv.so\0"]
        .iter()
        // SAFETY: a nul-terminated name; the handle is kept for the life of the process
        .map(|n| unsafe { libc::dlopen(n.as_ptr().cast(), libc::RTLD_NOW | libc::RTLD_LOCAL) })
        .find(|h| !h.is_null())?;
    macro_rules! sym {
        ($n:literal) => {{
            // SAFETY: the symbol is looked up by its documented name and cast to its documented signature
            let p = unsafe { libc::dlsym(lib, concat!($n, "\0").as_ptr().cast()) };
            if p.is_null() {
                return None;
            }
            unsafe { std::mem::transmute_copy(&p) }
        }};
    }
    Some(Api {
        create: sym!("mpv_create"),
        initialize: sym!("mpv_initialize"),
        set_option: sym!("mpv_set_option_string"),
        set_property: sym!("mpv_set_property_string"),
        command: sym!("mpv_command"),
        destroy: sym!("mpv_terminate_destroy"),
        wait_event: sym!("mpv_wait_event"),
        rc_create: sym!("mpv_render_context_create"),
        rc_update: sym!("mpv_render_context_update"),
        rc_render: sym!("mpv_render_context_render"),
        rc_free: sym!("mpv_render_context_free"),
    })
}

/// is libmpv here to be opened.
pub fn available() -> bool {
    load().is_some()
}

/// what is shared between the screen's thread and the decoder's.
struct Shared {
    stop: AtomicBool,
    ended: AtomicBool,
    paused: AtomicBool,
    w: AtomicUsize,
    h: AtomicUsize,
    slot: Mutex<Option<Shot>>,
}

pub struct Mpv {
    shared: Arc<Shared>,
    worker: Thread,
}

/// play `url` (a page the ytdl hook reads, or a file). `ao` empty is the default audio out; the
/// proof harness passes `null`. None when libmpv is not installed.
pub fn open(url: &str, fmt: &Format, ao: &str) -> Option<Mpv> {
    let api = load()?;
    let url = CString::new(url).ok()?;
    let shared = Arc::new(Shared {
        stop: AtomicBool::new(false),
        ended: AtomicBool::new(false),
        paused: AtomicBool::new(true),
        w: AtomicUsize::new(0),
        h: AtomicUsize::new(0),
        slot: Mutex::new(None),
    });
    let (sh, fmt, ao) = (Arc::clone(&shared), fmt.clone(), ao.to_string());
    let t = thread::Builder::new()
        .name("hs-video".into())
        .spawn(move || {
            if work(api, &url, &fmt, &ao, &sh).is_none() {
                sh.ended.store(true, Ordering::Release);
            }
        })
        .ok()?;
    Some(Mpv {
        shared,
        worker: t.thread().clone(),
    })
}

impl Source for Mpv {
    fn size(&mut self, w: usize, h: usize) {
        self.shared.w.store(w, Ordering::Release);
        self.shared.h.store(h, Ordering::Release);
        self.worker.unpark();
    }

    fn pause(&mut self, on: bool) {
        self.shared.paused.store(on, Ordering::Release);
        self.worker.unpark();
    }

    fn frame(&mut self) -> Option<Shot> {
        self.shared.slot.lock().ok()?.take()
    }

    fn ended(&mut self) -> bool {
        self.shared.ended.load(Ordering::Acquire)
    }
}

impl Drop for Mpv {
    /// stopping must never make the chat wait on a network stream closing: the thread ends the player
    /// on its own time.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.worker.unpark();
    }
}

fn opt(api: &Api, h: Handle, k: &str, v: &str) -> Option<()> {
    let (k, v) = (CString::new(k).ok()?, CString::new(v).ok()?);
    // SAFETY: a live handle and two nul-terminated strings
    (unsafe { (api.set_option)(h, k.as_ptr(), v.as_ptr()) } >= 0).then_some(())
}

/// the player's whole life, on its own thread. None: it could not start.
fn work(api: Api, url: &CStr, fmt: &Format, ao: &str, sh: &Shared) -> Option<()> {
    // SAFETY: mpv_create has no arguments
    let h = unsafe { (api.create)() };
    if h.is_null() {
        return None;
    }
    let opened = start(&api, h, url, ao);
    if let Some(rc) = opened {
        run(&api, h, rc, fmt, sh);
        // SAFETY: the context is ours and the player is still alive
        unsafe { (api.rc_free)(rc) };
    }
    // SAFETY: the last use of the handle
    unsafe { (api.destroy)(h) };
    opened.map(|_| ())
}

/// options, then the render context, then the stream.
fn start(api: &Api, h: Handle, url: &CStr, ao: &str) -> Option<Handle> {
    // no config, no scripts, no window, no terminal; software decode of the lightest kind (the
    // measured one: sw-fast, no loop filter, one thread); 360p; the video goes to us, the sound to mpv
    for (k, v) in [
        ("config", "no"),
        ("load-scripts", "no"),
        ("terminal", "no"),
        ("msg-level", "all=no"),
        ("input-default-bindings", "no"),
        ("osc", "no"),
        ("profile", "sw-fast"),
        ("hwdec", "no"),
        ("vd-lavc-threads", "1"),
        ("vd-lavc-skiploopfilter", "all"),
        ("vo", "libmpv"),
        ("ytdl", "yes"),
        ("ytdl-format", FORMAT),
        ("video-sync", "audio"),
        ("sid", "no"),
        ("cache", "yes"),
        ("demuxer-max-bytes", "16MiB"),
        ("demuxer-max-back-bytes", "1MiB"),
        ("audio-client-name", "heatsync"),
    ] {
        opt(api, h, k, v)?;
    }
    if !ao.is_empty() {
        opt(api, h, "ao", ao)?;
    }
    // SAFETY: a created handle
    if unsafe { (api.initialize)(h) } < 0 {
        return None;
    }
    let mut rc: Handle = std::ptr::null_mut();
    let mut ty = *b"sw\0";
    let mut params = [
        Param {
            kind: PARAM_API_TYPE,
            data: ty.as_mut_ptr().cast(),
        },
        Param {
            kind: 0,
            data: std::ptr::null_mut(),
        },
    ];
    // SAFETY: the params end with the invalid one, as the api asks
    if unsafe { (api.rc_create)(&mut rc, h, params.as_mut_ptr()) } < 0 || rc.is_null() {
        return None;
    }
    let cmd: [*const c_char; 4] = [
        c"loadfile".as_ptr(),
        url.as_ptr(),
        std::ptr::null(),
        std::ptr::null(),
    ];
    // SAFETY: a null-terminated argument list of live strings
    if unsafe { (api.command)(h, cmd.as_ptr()) } < 0 {
        // SAFETY: the context is ours
        unsafe { (api.rc_free)(rc) };
        return None;
    }
    Some(rc)
}

/// the pictures this player reuses, sized to what the rectangle asked for.
struct Pool {
    size: (usize, usize),
    frames: Vec<Arc<PackedFrame>>,
    scratch: Vec<u8>,
}

impl Pool {
    fn fit(&mut self, fmt: &Format, w: usize, h: usize, direct: bool) {
        if self.size == (w, h) && !self.frames.is_empty() {
            return;
        }
        self.size = (w, h);
        self.frames = (0..POOL)
            .map(|_| Arc::new(PackedFrame::blank(fmt, w, h)))
            .collect();
        self.scratch = if direct {
            Vec::new()
        } else {
            vec![0; w * h * 4]
        };
    }

    fn arc_of(&self, i: usize) -> Arc<PackedFrame> {
        Arc::clone(&self.frames[i])
    }
}

fn run(api: &Api, h: Handle, rc: Handle, fmt: &Format, sh: &Shared) {
    let direct = PackedFrame::is_bgr0(fmt);
    let mut pool = Pool {
        size: (0, 0),
        frames: Vec::new(),
        scratch: Vec::new(),
    };
    let mut held = None;
    let mut seq = 0u64;
    let every = Duration::from_millis(1000 / u64::from(FPS));
    while !sh.stop.load(Ordering::Acquire) {
        if events_say_over(api, h) {
            sh.ended.store(true, Ordering::Release);
            return;
        }
        let want = sh.paused.load(Ordering::Acquire);
        if held != Some(want) {
            held = Some(want);
            let (k, v) = (c"pause", if want { c"yes" } else { c"no" });
            // SAFETY: a live handle and two nul-terminated strings
            unsafe { (api.set_property)(h, k.as_ptr(), v.as_ptr()) };
        }
        let (w, hh) = (sh.w.load(Ordering::Acquire), sh.h.load(Ordering::Acquire));
        if !want && w > 0 && hh > 0 {
            // SAFETY: a live render context
            let flags = unsafe { (api.rc_update)(rc) };
            if flags & UPDATE_FRAME != 0 {
                pool.fit(fmt, w, hh, direct);
                if let Some(shot) = draw(api, rc, fmt, &mut pool, direct, &mut seq) {
                    if let Ok(mut slot) = sh.slot.lock() {
                        *slot = Some(shot);
                    }
                }
            }
        }
        thread::park_timeout(every);
    }
}

/// the stream ended or could not be read.
fn events_say_over(api: &Api, h: Handle) -> bool {
    loop {
        // SAFETY: a live handle; a zero wait only takes what is queued
        let e = unsafe { (api.wait_event)(h, 0.0) };
        if e.is_null() {
            return false;
        }
        // SAFETY: the event lives until the next call
        let e = unsafe { &*e };
        match e.id {
            EVENT_NONE => return false,
            EVENT_END_FILE if !e.data.is_null() => {
                // SAFETY: an end-file event carries this struct
                let r = unsafe { &*(e.data as *const EndFile) }.reason;
                if r == END_EOF || r == END_ERROR {
                    return true;
                }
            }
            _ => {}
        }
    }
}

/// one picture, rendered into a frame nobody holds. None while every frame is in use.
fn draw(
    api: &Api,
    rc: Handle,
    fmt: &Format,
    pool: &mut Pool,
    direct: bool,
    seq: &mut u64,
) -> Option<Shot> {
    let (w, h) = pool.size;
    let i = pool
        .frames
        .iter_mut()
        .position(|f| Arc::get_mut(f).is_some())?;
    let mut size = [w as c_int, h as c_int];
    let mut stride = w * 4;
    let mut kind = *b"bgr0\0";
    {
        let frame = Arc::get_mut(&mut pool.frames[i])?;
        let target = if direct {
            frame.bytes.as_mut_ptr()
        } else {
            pool.scratch.as_mut_ptr()
        };
        let mut params = [
            Param {
                kind: PARAM_SW_SIZE,
                data: size.as_mut_ptr().cast(),
            },
            Param {
                kind: PARAM_SW_FORMAT,
                data: kind.as_mut_ptr().cast(),
            },
            Param {
                kind: PARAM_SW_STRIDE,
                data: (&mut stride as *mut usize).cast(),
            },
            Param {
                kind: PARAM_SW_POINTER,
                data: target.cast(),
            },
            Param {
                kind: 0,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: the target holds w*h pixels of 4 bytes at this stride, and the params end as the api asks
        if unsafe { (api.rc_render)(rc, params.as_mut_ptr()) } < 0 {
            return None;
        }
        if !direct {
            frame.fill_bgr0(fmt, &pool.scratch);
        }
    }
    *seq += 1;
    Some(Shot {
        seq: *seq,
        pic: pool.arc_of(i),
    })
}
