//! ask the terminal what it draws. the primary device attributes query (`ESC [ c`) is answered by every
//! terminal that is a terminal, and a reply that lists attribute 4 says it draws sixel. that is how a
//! terminal under a plain `TERM=xterm` (xterm itself, mlterm) is told apart from st, vte and alacritty,
//! which answer without the 4 and keep the names.
//!
//! the wait is bounded, nothing is left in the input queue, and a stream that is not a terminal is never
//! asked. no thread, no lingering reader: one poll loop that ends before the picture tier is chosen.

/// what the terminal said.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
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

/// write the query to `out`, read the answer from `input` for at most `wait`. the input is held raw for
/// the wait and restored after, with whatever is still unread dropped, so a late or stray byte is never
/// read as a key. a fd that is not a terminal is left alone.
#[cfg(unix)]
pub fn ask(input: i32, out: i32, wait: std::time::Duration) -> Ask {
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
        let mut raw = saved;
        libc::cfmakeraw(&mut raw);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        if libc::tcsetattr(input, libc::TCSANOW, &raw) != 0 {
            return Ask::NotATerminal;
        }
        let q = b"\x1b[c";
        let sent = libc::write(out, q.as_ptr().cast(), q.len()) == q.len() as isize;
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
            if libc::poll(&mut p, 1, ms) <= 0 {
                break;
            }
            let mut buf = [0u8; 64];
            let n = libc::read(input, buf.as_mut_ptr().cast(), buf.len());
            if n <= 0 {
                break;
            }
            reply.extend_from_slice(&buf[..n as usize]);
            if let Some(sixel) = parse(&reply) {
                verdict = if sixel { Ask::Sixel } else { Ask::NoSixel };
            }
        }
        // TCSAFLUSH: back to how it was, and anything not yet read is dropped
        libc::tcsetattr(input, libc::TCSAFLUSH, &saved);
        verdict
    }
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

        /// a terminal's two ends: what the app holds (slave) and what the "terminal" holds (master)
        fn pair() -> (i32, i32) {
            let (mut m, mut s) = (0, 0);
            // SAFETY: openpty fills two fds this test closes itself
            let rc = unsafe {
                libc::openpty(
                    &mut m,
                    &mut s,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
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
            let (m, s) = pair();
            let t = terminal(m, b"\x1b[?6c");
            assert_eq!(ask(s, s, Duration::from_secs(2)), Ask::NoSixel);
            t.join().unwrap();
            close(m, s);
        }

        #[test]
        fn a_silent_terminal_is_given_up_on_in_time() {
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

        #[test]
        fn what_is_not_a_terminal_is_never_asked() {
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
