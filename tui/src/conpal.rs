//! the linux console lets a program set its own sixteen colours (`ESC ] P n rrggbb`) and put the kernel's
//! back (`ESC ] R`). on the console tier the app sets them to heatsync's exact colours at start, so a
//! yellow is `#ffff00`, the link blue `#8888ff`, the gray `#808080` and every row fill is its own
//! colour. every way out gives them back: the normal quit, the panic hook, a SIGTERM or SIGHUP and a
//! suspend (which sets them again on resume).
//!
//! the palette is the whole screen's: other tmux panes and other programs on the same console change
//! colour while the app runs. through tmux the bytes are wrapped in its passthrough (`ESC P tmux; ... ESC \`)
//! and only sent when tmux lets them out (`allow-passthrough`).

use crate::conpaint::{Tier, EXACT};
use crate::tmuxenv::Facts;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

/// how the bytes reach the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// the app is on the console itself
    Bare,
    /// through tmux's passthrough
    Tmux,
    /// through tmux, which holds them back (`allow-passthrough` is off)
    Blocked,
}

/// the way to the console from where the app runs: `None` = not a console, nothing to set.
/// `in_tmux`: the app runs in tmux; `facts`: what tmux said about its client (`tmuxenv`).
pub(crate) fn route(console: bool, in_tmux: bool, facts: Option<&Facts>) -> Option<Route> {
    if !console {
        return None;
    }
    if !in_tmux {
        return Some(Route::Bare);
    }
    Some(match facts {
        // tmux before 3.3 has no switch and passes everything; later ones say `on`, `all` or `off`
        Some(f) if matches!(f.passthrough.as_str(), "on" | "all" | "") => Route::Tmux,
        _ => Route::Blocked,
    })
}

/// the reset: the kernel's own colours.
pub(crate) const RESET: &[u8] = b"\x1b]R";
/// the reset, wrapped for tmux (what a signal handler writes: no allocation there).
const RESET_TMUX: &[u8] = b"\x1bPtmux;\x1b\x1b]R\x1b\\";

/// the 16 `ESC ] P n rrggbb` sequences for heatsync's palette.
pub(crate) fn set_bytes() -> Vec<u8> {
    let mut out = Vec::with_capacity(16 * 10);
    for (n, [r, g, b]) in EXACT.iter().enumerate() {
        out.extend_from_slice(format!("\x1b]P{n:x}{r:02x}{g:02x}{b:02x}").as_bytes());
    }
    out
}

/// bytes for the console, wrapped so tmux hands them on as they are: `ESC P tmux ;` then the bytes
/// with every escape doubled, then `ESC \`.
pub(crate) fn wrap(seq: &[u8]) -> Vec<u8> {
    let mut out = b"\x1bPtmux;".to_vec();
    for &b in seq {
        out.push(b);
        if b == 0x1b {
            out.push(0x1b);
        }
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

fn through(route: Route, seq: &[u8]) -> Vec<u8> {
    match route {
        Route::Tmux => wrap(seq),
        _ => seq.to_vec(),
    }
}

fn reset_bytes(route: Route) -> &'static [u8] {
    match route {
        Route::Tmux => RESET_TMUX,
        _ => RESET,
    }
}

/// set the palette. `live` is raised first, so any way out that runs from here on gives it back.
/// `false` when nothing was written (blocked, or already set).
pub(crate) fn engage_to(out: &mut impl Write, route: Route, live: &AtomicBool) -> bool {
    if route == Route::Blocked || live.swap(true, Ordering::SeqCst) {
        return false;
    }
    let sent = out
        .write_all(&through(route, &set_bytes()))
        .and_then(|()| out.flush());
    sent.is_ok()
}

/// give the console its own colours back; once, however many ways out run.
pub(crate) fn restore_to(out: &mut impl Write, route: Route, live: &AtomicBool) {
    if live.swap(false, Ordering::SeqCst) {
        let _ = out.write_all(reset_bytes(route));
        let _ = out.flush();
    }
}

/// holds the palette for as long as it lives: dropped, the console gets its own colours back (a normal
/// return and an unwinding panic both end here; the panic hook and the signals have their own way).
pub(crate) struct Guard<W: Write> {
    out: W,
    route: Route,
    live: &'static AtomicBool,
}

impl<W: Write> Guard<W> {
    pub(crate) fn new(out: W, route: Route, live: &'static AtomicBool) -> Self {
        Guard { out, route, live }
    }
}

impl<W: Write> Drop for Guard<W> {
    fn drop(&mut self) {
        restore_to(&mut self.out, self.route, self.live);
    }
}

// ---- this process's one palette -------------------------------------------------------------------

/// the setting (`console_palette`).
static WANTED: AtomicBool = AtomicBool::new(true);
/// the palette is set on the console right now.
static LIVE: AtomicBool = AtomicBool::new(false);
/// the route, once known: 0 = not a console, 1 = bare, 2 = tmux, 3 = blocked.
static ROUTE: AtomicU8 = AtomicU8::new(0);

pub(crate) fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

pub(crate) fn set_wanted(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

/// the palette on the console is heatsync's own: the colour fold targets its exact slots.
pub(crate) fn exact() -> bool {
    LIVE.load(Ordering::Relaxed)
}

/// how the console frame is settled right now.
pub(crate) fn tier() -> Tier {
    Tier {
        via_tmux: crate::zebra::console_via_tmux(),
        exact: exact(),
    }
}

fn route_now() -> Option<Route> {
    match ROUTE.load(Ordering::Relaxed) {
        1 => Some(Route::Bare),
        2 => Some(Route::Tmux),
        3 => Some(Route::Blocked),
        _ => None,
    }
}

fn store_route(r: Option<Route>) {
    ROUTE.store(
        match r {
            None => 0,
            Some(Route::Bare) => 1,
            Some(Route::Tmux) => 2,
            Some(Route::Blocked) => 3,
        },
        Ordering::Relaxed,
    );
}

/// what starting did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// not the console, or the setting is off: nothing was touched
    Skipped,
    /// the console has heatsync's colours
    Set,
    /// tmux holds the bytes back: the words that say how to let them out are `tmux.palette_hint`
    Blocked,
}

/// at start, on the finished route: learn the way to the console and set the palette if the setting is on.
pub(crate) fn start() -> Start {
    let r = route(
        crate::zebra::started_on_the_console(),
        std::env::var_os("TMUX").is_some(),
        crate::tmuxenv::started(),
    );
    store_route(r);
    match r {
        None => Start::Skipped,
        Some(Route::Blocked) if wanted() => Start::Blocked,
        Some(_) if !wanted() => Start::Skipped,
        Some(_) => {
            engage();
            Start::Set
        }
    }
}

/// set the palette now (start, the setting turned on, a resume). nothing when it is already set.
pub(crate) fn engage() {
    if let Some(r) = route_now() {
        if wanted() {
            engage_to(&mut std::io::stdout(), r, &LIVE);
        }
    }
}

/// the setting changed in the running app.
pub(crate) fn set(on: bool) {
    set_wanted(on);
    if on {
        engage();
    } else {
        release(&mut std::io::stdout());
    }
    crate::intr::ask_redraw();
}

/// every way out calls this with where the terminal's bytes go: the console gets its own colours back.
pub(crate) fn release(out: &mut impl Write) {
    if let Some(r) = route_now() {
        restore_to(out, r, &LIVE);
    }
}

/// is the palette set now (a suspend asks, to set it again after). a suspend is unix's.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn live() -> bool {
    LIVE.load(Ordering::SeqCst)
}

/// how long after a resume the palette is set again. tmux holds a client's passthrough back while it redraws
/// the window (it does after the app took the screen back): sent at once, the bytes were dropped.
#[cfg_attr(not(unix), allow(dead_code))]
const RESUME_WAIT_MS: u64 = 250;
/// when the palette is to be set again (milliseconds since start, + 1; 0 = never).
static AGAIN: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// after a suspend: set the palette again, a moment later (see `tick`).
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn resume() {
    AGAIN.store(now_ms() + RESUME_WAIT_MS + 1, Ordering::SeqCst);
}

/// is a palette waiting to be set again at `now`?
fn again_due(due: u64, now: u64) -> bool {
    due != 0 && now + 1 >= due
}

/// the main loop calls this every pass: a resume's palette is set once its wait is over, and the
/// whole screen is drawn again with it.
pub(crate) fn tick() {
    let due = AGAIN.load(Ordering::SeqCst);
    if again_due(due, now_ms()) && AGAIN.swap(0, Ordering::SeqCst) != 0 {
        engage();
        crate::intr::ask_redraw();
    }
}

/// the guard of this process: held for the whole run.
pub(crate) fn guard() -> Guard<std::io::Stdout> {
    Guard::new(std::io::stdout(), route_now().unwrap_or(Route::Bare), &LIVE)
}

/// what a signal handler does: async-signal-safe (an atomic and one `write`), no allocation.
#[cfg(unix)]
pub(crate) fn restore_from_signal() {
    write_reset(1, route_now().unwrap_or(Route::Bare), &LIVE);
}

#[cfg(unix)]
fn write_reset(fd: libc::c_int, route: Route, live: &AtomicBool) {
    if live.swap(false, Ordering::SeqCst) {
        let b = reset_bytes(route);
        unsafe { libc::write(fd, b.as_ptr().cast(), b.len()) };
    }
}

/// tests that touch this process's one palette take this first: they share its three statics.
#[cfg(test)]
pub(crate) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// the process palette as if the app had set it on `route` (a test of a way out reads what it writes).
#[cfg(test)]
pub(crate) fn pretend_set(route: Route) {
    store_route(Some(route));
    LIVE.store(true, Ordering::SeqCst);
}

/// the process palette as it was before any of the above.
#[cfg(test)]
pub(crate) fn pretend_unset() {
    store_route(None);
    LIVE.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests;
