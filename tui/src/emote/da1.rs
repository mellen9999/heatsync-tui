//! ask the terminal what it draws. the primary device attributes query (`ESC [ c`) is answered by every
//! terminal that is a terminal, and a reply that lists attribute 4 says it draws sixel. that is how a
//! terminal under a plain `TERM=xterm` (xterm itself, mlterm) is told apart from st, vte and alacritty,
//! which answer without the 4 and keep the names.
//!
//! the wait is bounded, nothing is left in the input queue, and a stream that is not a terminal is never
//! asked. no thread, no lingering reader: one poll loop that ends before the picture tier is chosen.

/// what the terminal said. off unix nothing is ever asked, so only [`Ask::NotATerminal`] is made there.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[cfg_attr(not(unix), allow(dead_code))]
pub enum Ask {
    /// the reply lists sixel
    Sixel,
    /// it answered, and sixel is not in the list
    NoSixel,
    /// no answer in time
    Silent,
    /// stdin or stdout is not a terminal (a pipe, a file): nothing was asked
    NotATerminal,
}

/// the reply's verdict once it is complete (`ESC [ ? 62 ; 4 ; 22 c`): `None` while more is still to come.
#[cfg(any(unix, test))]
pub fn parse(reply: &[u8]) -> Option<bool> {
    let start = reply.windows(3).position(|w| w == b"\x1b[?")? + 3;
    let end = start + reply[start..].iter().position(|&b| b == b'c')?;
    let body = std::str::from_utf8(&reply[start..end]).ok()?;
    Some(body.split(';').any(|p| p == "4"))
}

/// a terminal named like xterm (or a vt340 by its own name) says nothing in the environment about
/// pictures, so the only way to know is to ask. everything else is decided without asking.
pub fn worth_asking(term: &str) -> bool {
    term.starts_with("xterm") || term.starts_with("vt3") || term.starts_with("vt4")
}

/// ask the terminal on stdin/stdout. [`Ask::NotATerminal`] when either is not one.
#[cfg(unix)]
pub fn ask_stdio(wait: std::time::Duration) -> Ask {
    ask(libc::STDIN_FILENO, libc::STDOUT_FILENO, wait)
}

#[cfg(not(unix))]
pub fn ask_stdio(_wait: std::time::Duration) -> Ask {
    Ask::NotATerminal
}

/// the terminal's settings as they were, kept for a signal that lands while the question is out: the
/// handler puts them back before it ends the program, so a ctrl-c in that window never leaves the
/// terminal without echo. null when nothing is being asked.
#[cfg(unix)]
static ARMED: std::sync::atomic::AtomicPtr<libc::termios> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
#[cfg(unix)]
static ARMED_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// the saved settings are process-wide and the signal handlers (also run directly by tests) read them:
/// a test that asks, or that runs a handler, holds this so the two never meet
#[cfg(all(test, unix))]
pub(crate) static QUESTION: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// async-signal-safe (atomics, tcsetattr and tcflush only): give the terminal its settings back if a
/// question is out. called first by the signal handlers.
#[cfg(unix)]
pub fn restore_if_asking() {
    use std::sync::atomic::Ordering;
    let t = ARMED.load(Ordering::SeqCst);
    if !t.is_null() {
        let fd = ARMED_FD.load(Ordering::SeqCst);
        // TCSANOW, never a drain: a terminal that is not reading what we wrote must not hold the exit
        // SAFETY: the pointer is a leaked box that is never freed or written again once armed
        unsafe {
            libc::tcsetattr(fd, libc::TCSANOW, t);
            libc::tcflush(fd, libc::TCIFLUSH);
        }
    }
}

/// write the query to `out`, read the answer from `input` for at most `wait`. only echo and line mode are
/// off for the wait (signals stay on: a ctrl-c ends the program, and the handler puts the settings back
/// first), and they are restored after with whatever has arrived and is still unread dropped, so a late
/// or stray byte that came in time is never read as a key. a fd that is not a terminal is left alone.
#[cfg(unix)]
pub fn ask(input: i32, out: i32, wait: std::time::Duration) -> Ask {
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    // SAFETY: plain libc calls on fds the caller owns; termios is plain data, filled by tcgetattr
    unsafe {
        if libc::isatty(input) == 0 || libc::isatty(out) == 0 {
            return Ask::NotATerminal;
        }
        let mut saved: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(input, &mut saved) != 0 {
            return Ask::NotATerminal;
        }
        let mut quiet = saved;
        quiet.c_lflag &= !(libc::ICANON | libc::ECHO);
        quiet.c_cc[libc::VMIN] = 0;
        quiet.c_cc[libc::VTIME] = 0;
        // armed before the settings change, so there is never a moment the handler cannot undo
        let keep = Box::into_raw(Box::new(saved));
        ARMED_FD.store(input, Ordering::SeqCst);
        ARMED.store(keep, Ordering::SeqCst);
        if libc::tcsetattr(input, libc::TCSANOW, &quiet) != 0 {
            ARMED.store(std::ptr::null_mut(), Ordering::SeqCst);
            return Ask::NotATerminal;
        }
        // ctrl-z and ctrl-\ are ignored for the wait (process-wide: any thread may be the one the
        // kernel picks) and the app's own handling is put back with the terminal: a stop or a core
        // dump mid-question would leave the terminal quiet, with echo off
        let held = hold_job_signals();
        let q = b"\x1b[c";
        let sent =
            retry(|| libc::write(out, q.as_ptr().cast(), q.len()) as isize) == q.len() as isize;
        let mut reply: Vec<u8> = Vec::new();
        let mut verdict = Ask::Silent;
        let deadline = Instant::now() + wait;
        while sent && verdict == Ask::Silent && reply.len() < 256 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let mut p = libc::pollfd {
                fd: input,
                events: libc::POLLIN,
                revents: 0,
            };
            let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
            let ready = libc::poll(&mut p, 1, ms);
            if ready < 0 && interrupted() {
                continue; // a signal that did not end us: the wait goes on until the deadline
            }
            if ready <= 0 {
                break;
            }
            let mut buf = [0u8; 64];
            let n = libc::read(input, buf.as_mut_ptr().cast(), buf.len());
            if n < 0 && interrupted() {
                continue;
            }
            if n <= 0 {
                break;
            }
            reply.extend_from_slice(&buf[..n as usize]);
            if let Some(sixel) = parse(&reply) {
                verdict = if sixel { Ask::Sixel } else { Ask::NoSixel };
            }
        }
        // back to how it was, then anything not yet read is dropped. never TCSAFLUSH: it first waits
        // for our query to be read, and a terminal that is not reading (or a mac pty nobody drains)
        // would hold the program there with no deadline
        retry(|| libc::tcsetattr(input, libc::TCSANOW, &saved) as isize);
        retry(|| libc::tcflush(input, libc::TCIFLUSH) as isize);
        ARMED.store(std::ptr::null_mut(), Ordering::SeqCst);
        release_job_signals(held);
        verdict
    }
}

/// ignore SIGTSTP and SIGQUIT, returning what they were.
#[cfg(unix)]
unsafe fn hold_job_signals() -> [libc::sigaction; 2] {
    // SAFETY: plain sigaction calls with zeroed (valid) structs
    unsafe {
        let mut old: [libc::sigaction; 2] = std::mem::zeroed();
        let mut ign: libc::sigaction = std::mem::zeroed();
        ign.sa_sigaction = libc::SIG_IGN;
        for (i, sig) in JOB_SIGNALS.iter().enumerate() {
            libc::sigaction(*sig, &ign, &mut old[i]);
        }
        old
    }
}

#[cfg(unix)]
unsafe fn release_job_signals(old: [libc::sigaction; 2]) {
    // SAFETY: puts back exactly what hold_job_signals read
    unsafe {
        for (i, sig) in JOB_SIGNALS.iter().enumerate() {
            libc::sigaction(*sig, &old[i], std::ptr::null_mut());
        }
    }
}

#[cfg(unix)]
const JOB_SIGNALS: [libc::c_int; 2] = [libc::SIGTSTP, libc::SIGQUIT];

/// a call that a signal cut short (-1 with EINTR) is made again; any other result is its answer.
#[cfg(unix)]
fn retry(mut call: impl FnMut() -> isize) -> isize {
    loop {
        let r = call();
        if r >= 0 || !interrupted() {
            return r;
        }
    }
}

#[cfg(unix)]
fn interrupted() -> bool {
    std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_with_attribute_4_is_sixel() {
        assert_eq!(parse(b"\x1b[?62;4;22c"), Some(true));
        assert_eq!(parse(b"\x1b[?4c"), Some(true));
        assert_eq!(parse(b"junk\x1b[?63;1;2;4;7c"), Some(true));
    }

    #[test]
    fn a_reply_without_it_is_not_and_a_half_reply_is_not_done() {
        assert_eq!(parse(b"\x1b[?6c"), Some(false), "st, the linux console");
        assert_eq!(parse(b"\x1b[?65;1;9c"), Some(false), "vte");
        assert_eq!(parse(b"\x1b[?44c"), Some(false), "44 is not 4");
        assert_eq!(parse(b"\x1b[?62;4"), None, "still coming");
        assert_eq!(parse(b""), None);
    }

    #[test]
    fn only_xterm_like_names_are_asked() {
        for t in ["xterm", "xterm-256color", "vt340"] {
            assert!(worth_asking(t), "{t}");
        }
        for t in [
            "linux",
            "dumb",
            "screen",
            "st-256color",
            "alacritty",
            "tmux-256color",
            "",
        ] {
            assert!(!worth_asking(t), "{t}");
        }
    }

    #[cfg(unix)]
    mod pty {
        use super::*;
        use std::time::{Duration, Instant};

        use super::super::QUESTION as ONE;

        /// a terminal's two ends: what the app holds (slave) and what the "terminal" holds (master)
        fn pair() -> (i32, i32) {
            let (mut m, mut s) = (0, 0);
            // SAFETY: openpty fills two fds this test closes itself
            let rc = unsafe {
                libc::openpty(
                    &mut m,
                    &mut s,
                    std::ptr::null_mut(),
                    // null_mut for the last two: mac takes them as *mut, linux as *const (a *mut fits both)
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            assert_eq!(rc, 0);
            (m, s)
        }

        /// a terminal that waits for the query, then says `reply` (nothing when empty)
        fn terminal(master: i32, reply: &'static [u8]) -> std::thread::JoinHandle<()> {
            std::thread::spawn(move || {
                let mut q = [0u8; 8];
                // SAFETY: the master is open until the test ends
                let n = unsafe { libc::read(master, q.as_mut_ptr().cast(), q.len()) };
                assert_eq!(
                    &q[..n as usize],
                    b"\x1b[c",
                    "the query is the one device-attributes ask"
                );
                if !reply.is_empty() {
                    // SAFETY: as above
                    unsafe { libc::write(master, reply.as_ptr().cast(), reply.len()) };
                }
            })
        }

        fn waiting(fd: i32) -> i32 {
            let mut n = 0;
            // SAFETY: FIONREAD only reads the count of unread bytes
            unsafe { libc::ioctl(fd, libc::FIONREAD, &mut n) };
            n
        }

        fn close(m: i32, s: i32) {
            // SAFETY: both were opened by pair()
            unsafe {
                libc::close(m);
                libc::close(s);
            }
        }

        #[test]
        fn a_sixel_terminal_is_heard_and_leaves_nothing_behind() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let (m, s) = pair();
            // a stray byte typed ahead rides along with the answer
            let t = terminal(m, b"\x1b[?62;4;22cxyz");
            assert_eq!(ask(s, s, Duration::from_secs(2)), Ask::Sixel);
            t.join().unwrap();
            assert_eq!(waiting(s), 0, "no late byte is left to be read as a key");
            close(m, s);
        }

        #[test]
        fn a_terminal_without_sixel_says_so() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let (m, s) = pair();
            let t = terminal(m, b"\x1b[?6c");
            assert_eq!(ask(s, s, Duration::from_secs(2)), Ask::NoSixel);
            t.join().unwrap();
            close(m, s);
        }

        #[test]
        fn a_silent_terminal_is_given_up_on_in_time() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let (m, s) = pair();
            let t = terminal(m, b"");
            let at = Instant::now();
            assert_eq!(ask(s, s, Duration::from_millis(200)), Ask::Silent);
            let took = at.elapsed();
            assert!(
                took >= Duration::from_millis(150),
                "waited for it: {took:?}"
            );
            assert!(took < Duration::from_millis(900), "but not long: {took:?}");
            t.join().unwrap();
            close(m, s);
        }

        fn lflag(fd: i32) -> libc::tcflag_t {
            // SAFETY: tcgetattr fills plain data
            unsafe {
                let mut t: libc::termios = std::mem::zeroed();
                libc::tcgetattr(fd, &mut t);
                t.c_lflag
            }
        }

        /// the question is really out: the asking thread has armed the settings and switched the terminal
        /// (a loaded machine can start it late), and a moment more for it to reach its wait
        fn until_asking(fd: i32) {
            let at = Instant::now();
            // armed, and the terminal really is in its question mode (a thread that is armed but not yet
            // switched would lose an answer that lands in line mode)
            while ARMED.load(std::sync::atomic::Ordering::SeqCst).is_null()
                || lflag(fd) & libc::ICANON != 0
            {
                assert!(
                    at.elapsed() < Duration::from_secs(5),
                    "the question never went out"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(150));
        }

        /// ask on a thread that nobody answers, so the terminal is mid-question while the test looks at it
        fn asking(s: i32, wait: Duration) -> std::thread::JoinHandle<Ask> {
            std::thread::spawn(move || ask(s, s, wait))
        }

        #[test]
        fn signals_stay_on_and_echo_is_off_while_the_question_is_out() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let (m, s) = pair();
            let before = lflag(s);
            let t = asking(s, Duration::from_millis(600));
            until_asking(s);
            let during = lflag(s);
            assert_ne!(during & libc::ISIG, 0, "ctrl-c still ends the program");
            assert_eq!(
                during & (libc::ICANON | libc::ECHO),
                0,
                "echo and line mode off"
            );
            assert_eq!(t.join().unwrap(), Ask::Silent);
            assert_eq!(lflag(s), before, "and all back after");
            close(m, s);
        }

        fn disposition(sig: i32) -> usize {
            // SAFETY: reads the current handler only
            unsafe {
                let mut cur: libc::sigaction = std::mem::zeroed();
                libc::sigaction(sig, std::ptr::null(), &mut cur);
                cur.sa_sigaction
            }
        }

        #[test]
        fn ctrl_z_and_ctrl_backslash_are_ignored_for_the_wait_and_put_back_after() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            extern "C" fn mine(_: libc::c_int) {}
            // SAFETY: handlers of this test process, set back below
            let before = unsafe {
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = mine as *const () as usize;
                let mut old: libc::sigaction = std::mem::zeroed();
                libc::sigaction(libc::SIGTSTP, &sa, &mut old);
                libc::sigaction(libc::SIGQUIT, &sa, std::ptr::null_mut());
                old
            };
            let (m, s) = pair();
            let t = asking(s, Duration::from_millis(600));
            until_asking(s);
            assert_eq!(disposition(libc::SIGTSTP), libc::SIG_IGN);
            assert_eq!(disposition(libc::SIGQUIT), libc::SIG_IGN);
            t.join().unwrap();
            assert_eq!(disposition(libc::SIGTSTP), mine as *const () as usize);
            assert_eq!(disposition(libc::SIGQUIT), mine as *const () as usize);
            // SAFETY: put back what the test found
            unsafe {
                libc::sigaction(libc::SIGTSTP, &before, std::ptr::null_mut());
                libc::sigaction(libc::SIGQUIT, &before, std::ptr::null_mut());
            }
            close(m, s);
        }

        #[test]
        fn a_signal_handler_gives_the_settings_back_mid_question() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let (m, s) = pair();
            let before = lflag(s);
            let t = asking(s, Duration::from_millis(900));
            until_asking(s);
            assert_ne!(lflag(s), before, "the question is out");
            restore_if_asking(); // what the SIGINT/SIGTERM handlers run first
            assert_eq!(
                lflag(s),
                before,
                "a ctrl-c here leaves the terminal as it was"
            );
            t.join().unwrap();
            close(m, s);
        }

        #[test]
        fn an_interrupted_wait_goes_on_to_the_answer() {
            use std::os::unix::thread::JoinHandleExt;
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            extern "C" fn nop(_: libc::c_int) {}
            // SAFETY: a no-op handler without SA_RESTART, so poll really returns EINTR
            unsafe {
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = nop as *const () as usize;
                libc::sigaction(libc::SIGUSR1, &sa, std::ptr::null_mut());
            }
            let (m, s) = pair();
            let t = asking(s, Duration::from_secs(5));
            until_asking(s);
            // SAFETY: the thread is alive: it is waiting on its answer
            unsafe { libc::pthread_kill(t.as_pthread_t(), libc::SIGUSR1) };
            std::thread::sleep(Duration::from_millis(100));
            // the terminal answers only now, after the interruption
            let q = b"\x1b[?62;4c";
            // SAFETY: the master is open until close()
            unsafe { libc::write(m, q.as_ptr().cast(), q.len()) };
            assert_eq!(
                t.join().unwrap(),
                Ask::Sixel,
                "the signal did not end the wait"
            );
            close(m, s);
        }

        #[test]
        fn what_is_not_a_terminal_is_never_asked() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let mut fds = [0i32; 2];
            // SAFETY: pipe fills two fds this test closes itself
            unsafe { libc::pipe(fds.as_mut_ptr()) };
            let at = Instant::now();
            assert_eq!(
                ask(fds[0], fds[1], Duration::from_secs(5)),
                Ask::NotATerminal
            );
            assert!(at.elapsed() < Duration::from_millis(100), "no wait at all");
            assert_eq!(waiting(fds[0]), 0, "and nothing was written to it");
            close(fds[0], fds[1]);
        }
    }
}
