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
    // the alarm below may end a stuck loop without it: the console's colours go back first
    crate::conpal::restore_from_signal();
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
        let _ = std::io::Write::write_all(&mut std::io::stderr(), panic_words(&said).as_bytes());
    }));
}

/// the most a panic writes to the person's terminal.
const PANIC_MAX: usize = 8 * 1024;

/// a panic's words made safe for the person's real terminal, which the hook writes to after the
/// screen is given back: a panic message can carry the text of whatever it was working on (a bad
/// slice quotes the string, an `unwrap` the error's own debug), and chat is somebody else's. every
/// line goes through the app's sanitiser (it drops the escape byte and the invisible and
/// direction-bending characters, and `\n` with them, so it is applied line by line) and the whole
/// is cut at 8 KiB.
fn panic_words(said: &str) -> String {
    let mut out = String::new();
    for line in said.lines() {
        if out.len() >= PANIC_MAX {
            break;
        }
        out.push_str(&heatsync_core::sanitize::clean(line));
        out.push('\n');
    }
    if out.len() > PANIC_MAX {
        let mut at = PANIC_MAX;
        while !out.is_char_boundary(at) {
            at -= 1;
        }
        out.truncate(at);
        out.push('\n');
    }
    out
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

    #[test]
    fn a_panic_message_is_cleaned_line_by_line_before_it_reaches_the_terminal() {
        // an osc 52 clipboard write, an osc 0 retitle, a csi colour, a direction override and a
        // zero-width character, the way a chat line could reach a message through a bad slice
        let said = "thread 'main' panicked at x.rs:1:1:\nbyte index 3 of \"\u{1b}]52;c;aGk=\u{7}\u{1b}]0;own\u{7}\u{1b}[31mred\u{202e}x\u{200b}y\"\nstack:\n   0: f\n";
        let out = panic_words(said);
        assert!(
            !out.contains(['\u{1b}', '\u{7}', '\u{202e}', '\u{200b}']),
            "{out:?}"
        );
        assert!(out.contains("thread 'main' panicked at x.rs:1:1:"));
        assert!(out.contains("]52;c;aGk=]0;own[31mredxy"), "{out:?}");
        assert_eq!(out.lines().count(), 4, "the lines stay lines");
        assert!(out.ends_with('\n'));
        // c1 controls (the 8-bit csi / osc) go too
        assert!(!panic_words("a\u{9b}31mb\u{9d}0;t\u{9c}").contains(['\u{9b}', '\u{9d}', '\u{9c}']));
    }

    #[test]
    fn a_panic_is_cut_at_eight_kib_on_a_character_boundary() {
        let long = "é".repeat(20_000);
        let out = panic_words(&format!("{long}\n{long}"));
        assert!(out.len() <= PANIC_MAX + 1, "{}", out.len());
        assert!(out.starts_with('é') && out.is_char_boundary(out.len() - 1));
        let many = (0..5000).map(|i| format!("line {i}\n")).collect::<String>();
        assert!(panic_words(&many).len() <= PANIC_MAX + 1);
        assert_eq!(panic_words("short\n"), "short\n");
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
