//! ctrl-c / SIGINT handling. in the chat ui raw mode turns ctrl-c into a key
//! event (handled like `q`); everywhere else — emote loading, `login`, the
//! one-shot commands — the terminal is cooked and ctrl-c would kill us with
//! status 130. the handler turns that into a quiet exit 0 instead. a SIGINT
//! that arrives from outside while the ui is up (`kill -INT`) only sets a flag
//! the draw loop polls, so the terminal is always restored by the normal path.
//!
//! the flag alone is not enough. when the terminal goes away (a closed window, a dropped ssh) the key
//! reader spins on the dead tty and never hands control back to the loop that reads the flag, so the
//! process would stay alive at a full core with nobody watching. every signal that sets the flag also
//! arms an alarm: a normal exit is long gone before it fires, a stuck one is ended by it.

use std::sync::atomic::{AtomicU8, Ordering};

const PLAIN: u8 = 0;
const LOGIN: u8 = 1;
const TUI: u8 = 2;
const SEEN: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(PLAIN);

/// seconds the loop gets to leave by itself once a signal asked it to.
#[cfg(unix)]
const GRACE: libc::c_uint = 2;

/// async-signal-safe: note the request and start the clock on it.
#[cfg(unix)]
fn ask() {
    STATE.store(SEEN, Ordering::SeqCst);
    unsafe { libc::alarm(GRACE) };
}

/// what to say when ctrl-c lands (None = nothing).
#[cfg(any(unix, test))]
fn message(state: u8) -> Option<&'static [u8]> {
    match state {
        LOGIN => Some(b"\nlogin cancelled\n"),
        _ => None,
    }
}

#[cfg(unix)]
extern "C" fn on_sigint(_: libc::c_int) {
    crate::emote::da1::restore_if_asking();
    // async-signal-safe only: atomics, write, _exit.
    let st = STATE.load(Ordering::SeqCst);
    if st == TUI || st == SEEN {
        ask();
        return;
    }
    if let Some(m) = message(st) {
        unsafe { libc::write(2, m.as_ptr().cast(), m.len()) };
    }
    unsafe { libc::_exit(0) };
}

/// SIGTERM and SIGHUP (a `kill`, a closed pane): while the ui is up they only set the same flag, so the
/// loop ends through the normal exit and gives the terminal back. any other time they do what they always did.
#[cfg(unix)]
extern "C" fn on_term(sig: libc::c_int) {
    crate::emote::da1::restore_if_asking();
    let st = STATE.load(Ordering::SeqCst);
    if st == TUI || st == SEEN {
        ask();
        return;
    }
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// SIGTSTP (`kill -TSTP`, a job-control stop sent from another window): while the ui is up it only asks
/// the loop to suspend (`suspend.rs`), so the terminal is given back before the process stops. any other
/// time the handler is not installed and the stop is the usual one.
#[cfg(unix)]
extern "C" fn on_tstp(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// set when a suspend was asked for (the signal above, or ctrl-z at the keyboard).
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// a suspend is wanted: ctrl-z on the keyboard. raw mode turns it into a key, so the terminal never sends
/// the signal itself. nowhere but unix has a job to stop.
pub fn ask_stop() {
    #[cfg(unix)]
    STOP.store(true, Ordering::SeqCst);
}

/// set when the whole screen is to be drawn again from nothing (ctrl-l).
static REDRAW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// a full repaint is wanted: ctrl-l, the key every terminal program answers when the screen was
/// written over (a `write` from another user, a stray `cat`), which a diffing draw never repairs.
pub fn ask_redraw() {
    REDRAW.store(true, Ordering::SeqCst);
}

/// true once, after a full repaint was asked for.
pub fn redraw_asked() -> bool {
    REDRAW.swap(false, Ordering::SeqCst)
}

/// true once, after a suspend was asked for.
pub fn stop_asked() -> bool {
    STOP.swap(false, Ordering::SeqCst)
}

/// the stop signal asks (see above) from here until `plain_phase`; also how it is put back after a resume.
pub fn stop_handler_on() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGTSTP, on_tstp as *const () as usize);
    }
}

/// call once at startup.
pub fn install() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGINT, on_sigint as *const () as usize);
        libc::signal(libc::SIGTERM, on_term as *const () as usize);
        libc::signal(libc::SIGHUP, on_term as *const () as usize);
    }
}

/// what a panic does while the ui is up: the screen is given back, then the panic is said on stderr. it
/// replaces the hook `ratatui::init` puts in, which says "failed to restore terminal" with `eprintln!`
/// when the terminal is gone, and `eprintln!` panics when stderr is gone too: a panic anywhere after a
/// window was closed was a panic inside the panic hook, which is an abort with a core dump, and nothing
/// said what the first panic was. nothing here can fail loudly: every write ignores its error.
pub fn tui_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let _ = ratatui::try_restore();
        let name = std::thread::current().name().map(str::to_owned);
        let mut said = format!(
            "thread '{}' {info}\n",
            name.as_deref().unwrap_or("<unnamed>")
        );
        let trace = std::backtrace::Backtrace::capture();
        if trace.status() == std::backtrace::BacktraceStatus::Captured {
            said.push_str(&format!("{trace}\n"));
        }
        let _ = std::io::Write::write_all(&mut std::io::stderr(), said.as_bytes());
    }));
}

/// a command that only prints (`log`, `search`, `top`…) ends quietly when what reads it stops, as
/// `| head` does, the way other unix tools do, instead of panicking on the broken pipe. sockets
/// are not touched by it: std sends with MSG_NOSIGNAL (SO_NOSIGPIPE on macos).
pub fn quiet_pipe() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

/// a command that only prints, when what it prints to cannot take it (a full disk, `> /dev/full`): one
/// line on stderr and exit 1, as other tools do, not a panic with a note about backtraces. `println!`
/// ends in a panic on any write error but a broken pipe, so the panic is caught where it is said.
pub fn quiet_write_errors() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // (`payload_as_str` is only stable from rust 1.91)
        let said = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied());
        match said.and_then(|m| m.strip_prefix("failed printing to ")) {
            Some(why) => {
                // stderr may be the closed one too: nothing more to say then
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr(),
                    format_args!(
                        "heatsync-tui: write error: {}\n",
                        why.split_once(": ").map_or(why, |p| p.1)
                    ),
                );
                std::process::exit(1);
            }
            None => prev(info),
        }
    }));
}

pub fn login_phase() {
    STATE.store(LOGIN, Ordering::SeqCst);
}

/// the ui is down (or never came up): signals act as usual again, and a clock a signal started is
/// stopped so it cannot cut the rest of a normal exit short.
pub fn plain_phase() {
    STATE.store(PLAIN, Ordering::SeqCst);
    #[cfg(unix)]
    unsafe {
        libc::alarm(0);
        libc::signal(libc::SIGTSTP, libc::SIG_DFL);
    }
}

pub fn tui_phase() {
    STATE.store(TUI, Ordering::SeqCst);
    stop_handler_on();
}

/// true once a SIGINT arrived while the ui was up.
pub fn requested() -> bool {
    STATE.load(Ordering::SeqCst) == SEEN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_login_speaks() {
        assert!(message(LOGIN).is_some_and(|m| m.starts_with(b"\nlogin")));
        assert!(message(PLAIN).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn tui_sigterm_and_sighup_set_the_same_flag_so_the_exit_is_the_normal_one() {
        let _q = crate::emote::da1::QUESTION
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for sig in [libc::SIGTERM, libc::SIGHUP] {
            tui_phase();
            assert!(!requested());
            on_term(sig);
            assert!(requested(), "signal {sig}");
            plain_phase();
        }
    }

    #[cfg(unix)]
    #[test]
    fn tui_sigint_sets_flag_not_exit() {
        let _q = crate::emote::da1::QUESTION
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        tui_phase();
        assert!(!requested());
        on_sigint(2);
        assert!(requested());
        plain_phase();
    }
}
