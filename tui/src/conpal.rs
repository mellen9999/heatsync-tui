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
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;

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
/// the console tty the palette was set on through tmux: the one place to give it back from once the
/// client has moved to another terminal (see `follow`).
static HELD: Mutex<Option<String>> = Mutex::new(None);
/// the client epoch (`tmuxenv::epoch`) the palette was last made to fit.
static FITTED: AtomicU32 = AtomicU32::new(0);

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
        via_tmux: crate::tmuxenv::console_now() == Some(true),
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
    start_for(
        crate::zebra::console_now(),
        std::env::var_os("TMUX").is_some(),
        crate::tmuxenv::live().as_ref(),
    )
}

/// [`start`] for a console (or not), in tmux (or not), with what tmux said of its client.
fn start_for(console: bool, in_tmux: bool, facts: Option<&Facts>) -> Start {
    let r = route(console, in_tmux, facts);
    store_route(r);
    FITTED.store(crate::tmuxenv::epoch(), Ordering::SeqCst);
    match r {
        None => Start::Skipped,
        Some(Route::Blocked) if wanted() => Start::Blocked,
        Some(_) if !wanted() => Start::Skipped,
        // the app has only just taken the alternate screen: tmux is redrawing the client and drops what
        // passes through meanwhile (measured: sent at once, a client got none of it). the palette is set a
        // moment later, and until it is the first frames are the kernel's own colours, pictures and cells alike
        Some(Route::Tmux) => {
            later();
            Start::Set
        }
        Some(_) => {
            engage();
            Start::Set
        }
    }
}

/// set the palette now (start, the setting turned on, a resume). nothing when it is already set, and
/// nothing through tmux while the client is not a console: the bytes would go to another terminal.
pub(crate) fn engage() {
    engage_into(&mut std::io::stdout());
}

fn engage_into(out: &mut impl Write) {
    let Some(r) = route_now() else { return };
    if wanted() && (r == Route::Bare || crate::zebra::console_now()) && engage_to(out, r, &LIVE) {
        let tty = crate::tmuxenv::live().map_or_else(String::new, |f| f.client_tty);
        hold_tty(r, &tty);
    }
}

/// through tmux, remember which console the colours went to: it is where they come back from.
fn hold_tty(r: Route, tty: &str) {
    if r == Route::Tmux {
        let held = is_console_tty(tty).then(|| tty.to_string());
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = held;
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

/// what the palette does when the client moves: given back (`true`) when it was set and the client is
/// no console any more, or is another console than the one that has it; set (`true`) when the client is
/// a console and the palette is not on it. `held`: the console it was set on.
fn plan(set: bool, held: Option<&str>, console: bool, tty: &str) -> (bool, bool) {
    let leave = set && (!console || held.is_some_and(|h| h != tty));
    let enter = console && (!set || leave);
    (leave, enter)
}

/// only the linux console's own ttys take the palette: `/dev/tty1`, not `/dev/pts/4` or `/dev/tty`.
fn is_console_tty(tty: &str) -> bool {
    tty.strip_prefix("/dev/tty")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// the console tty gets the kernel's colours back by writing to the tty itself: the client that had them
/// is gone (detached, or another terminal now), so tmux has nowhere to pass them. best effort, quiet.
#[cfg(unix)]
fn reset_on(tty: &str) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if !is_console_tty(tty) {
        return;
    }
    let opened = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(tty);
    if let Ok(mut f) = opened {
        let _ = f.write_all(RESET);
    }
}

#[cfg(not(unix))]
fn reset_on(_tty: &str) {}

/// the client moved (`tmuxenv`): the palette goes where the console is. leaving the console gives the
/// kernel's colours back on the tty it had them, and a console again sets them (through tmux's
/// passthrough, to the client that is there now). `give_back` gets that tty. says whether anything moved.
fn fit(
    console: bool,
    in_tmux: bool,
    facts: Option<&Facts>,
    out: &mut impl Write,
    give_back: impl FnOnce(&str),
) -> bool {
    let tty = facts.map_or("", |f| f.client_tty.as_str());
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
    let (leave, enter) = plan(LIVE.load(Ordering::SeqCst), held.as_deref(), console, tty);
    if leave {
        LIVE.store(false, Ordering::SeqCst);
        match held.as_deref() {
            Some(old) => give_back(old),
            // no tty to go to: the bytes ride tmux to whatever client there is (nothing is lost)
            None => {
                let _ = out.write_all(&through(Route::Tmux, RESET));
                let _ = out.flush();
            }
        }
    } else {
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = held;
    }
    store_route(route(console, in_tmux, facts));
    if enter && wanted() {
        match route_now() {
            // through tmux the client has just come, and tmux is still drawing its screen: bytes sent now are
            // dropped for it. they go a moment later (`tick`), and until then the palette is not counted as set
            Some(Route::Tmux) => later(),
            Some(r) if engage_to(out, r, &LIVE) => hold_tty(r, tty),
            _ => {}
        }
    }
    leave || enter
}

/// the main loop calls this every pass: when the client tmux is attached to has moved, the console's
/// colours go with it, and the whole screen is drawn again for the terminal that is there now.
pub(crate) fn follow() -> bool {
    let e = crate::tmuxenv::epoch();
    if FITTED.swap(e, Ordering::SeqCst) == e {
        return false;
    }
    fit(
        crate::zebra::console_now(),
        std::env::var_os("TMUX").is_some(),
        crate::tmuxenv::live().as_ref(),
        &mut std::io::stdout(),
        reset_on,
    );
    crate::intr::ask_redraw();
    true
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

/// set the palette a moment from now (see `tick`): after tmux has finished drawing a client.
fn later() {
    AGAIN.store(now_ms() + RESUME_WAIT_MS + 1, Ordering::SeqCst);
}

/// after a suspend: set the palette again, a moment later (see `tick`).
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn resume() {
    later();
}

/// is a palette waiting to be set again at `now`?
fn again_due(due: u64, now: u64) -> bool {
    due != 0 && now + 1 >= due
}

/// the main loop calls this every pass: a resume's palette is set once its wait is over, and the
/// whole screen is drawn again with it.
pub(crate) fn tick() {
    if tick_to(&mut std::io::stdout(), now_ms()) {
        crate::intr::ask_redraw();
    }
}

/// [`tick`] at `now` (milliseconds since start), writing to `out`: says whether a palette was waiting.
fn tick_to(out: &mut impl Write, now: u64) -> bool {
    let due = AGAIN.load(Ordering::SeqCst);
    if !(again_due(due, now) && AGAIN.swap(0, Ordering::SeqCst) != 0) {
        return false;
    }
    engage_into(out);
    true
}

/// a focus report says the screen was away (a tmux window, a console): tmux may have dropped the colours
/// while it drew the client again, or another heatsync gave them back on its way out. they are sent again,
/// the same sixteen, only through tmux and only while they are meant to be set (nothing changes if they are).
pub(crate) fn refresh() {
    refresh_to(&mut std::io::stdout());
}

fn refresh_to(out: &mut impl Write) -> bool {
    if !LIVE.load(Ordering::SeqCst)
        || route_now() != Some(Route::Tmux)
        || !crate::zebra::console_now()
    {
        return false;
    }
    out.write_all(&through(Route::Tmux, &set_bytes()))
        .and_then(|()| out.flush())
        .is_ok()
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

/// tests that touch this process's one palette take this first: they share its three statics. the tests that
/// set or assert the other process-wide switches (`emote::set_fold`, `set_inventory`, which `wire::from_config`
/// and the settings rows write) take it too: one lock, so none can deadlock another.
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
