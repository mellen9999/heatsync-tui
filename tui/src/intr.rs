//! ctrl-c / SIGINT handling. in the chat ui raw mode turns ctrl-c into a key
//! event (handled like `q`); everywhere else — emote loading, `login`, the
//! one-shot commands — the terminal is cooked and ctrl-c would kill us with
//! status 130. the handler turns that into a quiet exit 0 instead. a SIGINT
//! that arrives from outside while the ui is up (`kill -INT`) only sets a flag
//! the draw loop polls, so the terminal is always restored by the normal path.

use std::sync::atomic::{AtomicU8, Ordering};

const PLAIN: u8 = 0;
const LOGIN: u8 = 1;
const TUI: u8 = 2;
const SEEN: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(PLAIN);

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
    // async-signal-safe only: atomics, write, _exit.
    let st = STATE.load(Ordering::SeqCst);
    if st == TUI || st == SEEN {
        STATE.store(SEEN, Ordering::SeqCst);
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
    let st = STATE.load(Ordering::SeqCst);
    if st == TUI || st == SEEN {
        STATE.store(SEEN, Ordering::SeqCst);
        return;
    }
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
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

pub fn login_phase() {
    STATE.store(LOGIN, Ordering::SeqCst);
}

pub fn plain_phase() {
    STATE.store(PLAIN, Ordering::SeqCst);
}

pub fn tui_phase() {
    STATE.store(TUI, Ordering::SeqCst);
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
        tui_phase();
        assert!(!requested());
        on_sigint(2);
        assert!(requested());
        plain_phase();
    }
}
