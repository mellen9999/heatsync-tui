//! the program ends when its terminal goes away, and a `kill` on a live terminal still leaves through
//! the normal exit. both run the real binary on a real pty: the first is the bug where a closed window
//! left the process alive at a full core (the key reader spins on a dead tty and never returns to the
//! loop that reads the exit flag). the same pty rig proves the offline demo makes no network use: it runs
//! inside an empty network namespace (linux, where `unshare -rn` is allowed) and has to come up and stay up.
#![cfg(unix)]

use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// how long a program is given to leave once it was told to. every wait returns the moment it is gone,
/// so this is only the ceiling for one that hangs for good: on a busy machine (the tests, a build and
/// a ci job at once) a program was seen taking longer than a short ceiling to be scheduled at all.
const LEAVE: Duration = Duration::from_secs(30);

/// held while a pair is made and while a program is started, so the two never overlap. the tests run
/// side by side in one process, and a pair is born without close-on-exec: a program another test
/// starts in the moment before it is set inherits this master, and the terminal then stays open for as
/// long as that program lives (seen once: "still running 6s after its terminal closed").
static FORK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn fork_lock() -> std::sync::MutexGuard<'static, ()> {
    // a test that failed while holding it must not fail the others
    FORK.lock().unwrap_or_else(|e| e.into_inner())
}

/// a pty pair, 80x24. the master is close-on-exec: a copy inherited by the child would keep the
/// terminal "open" after the test closes its end.
fn pty() -> (OwnedFd, OwnedFd) {
    let _no_fork = fork_lock();
    let (mut master, mut slave) = (0, 0);
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut::<libc::termios>(),
            std::ptr::null_mut::<libc::winsize>(),
        )
    };
    assert_eq!(rc, 0, "openpty: {}", std::io::Error::last_os_error());
    assert_eq!(
        unsafe { libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC) },
        0
    );
    // never block on a read: a wait here is the `span` of drain_until and no longer. (a read that
    // waits for a program that will never write again hung the macos job to its 20 minute cap, with
    // the test's own 15s and 6s limits never reached.)
    assert_eq!(
        unsafe { libc::fcntl(master, libc::F_SETFL, libc::O_NONBLOCK) },
        0
    );
    let size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    assert_eq!(
        unsafe { libc::ioctl(master, libc::TIOCSWINSZ as _, &size) },
        0
    );
    unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}

/// the offline demo, started the way a terminal starts a program: its own session, the pty as its
/// terminal. config and cache go to a scratch folder so the test never reads or writes a real one.
fn start(slave: OwnedFd, tag: &str) -> Child {
    start_in(slave, tag, &[])
}

/// the same, behind `wrap` (a command that runs the rest of its line, like `unshare -rn`).
fn start_in(slave: OwnedFd, tag: &str, wrap: &[&str]) -> Child {
    start_with(slave, tag, wrap, &[], &[], None)
}

/// the same, with more arguments after `--mock` and more of the environment.
fn start_with(
    slave: OwnedFd,
    tag: &str,
    wrap: &[&str],
    args: &[&str],
    env: &[(&str, &str)],
    stderr: Option<File>,
) -> Child {
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(tag);
    std::fs::create_dir_all(&home).unwrap();
    let bin = env!("CARGO_BIN_EXE_heatsync-tui");
    let mut cmd = match wrap.split_first() {
        Some((first, rest)) => {
            let mut c = Command::new(first);
            c.args(rest).arg(bin);
            c
        }
        None => Command::new(bin),
    };
    // the pty here is a plain terminal that answers nothing, so the program is told nothing else: with the
    // environment of the terminal the tests are run from (kitty's window id, wezterm's or iterm2's name) it
    // drew for that terminal instead, and three of these were red there (0.20.7, the arch package's check)
    cmd.arg("--mock").args(args).env_clear();
    for keep in ["PATH", "TMPDIR", "LANG"] {
        if let Some(v) = std::env::var_os(keep) {
            cmd.env(keep, v);
        }
    }
    cmd.env("TERM", "xterm-256color")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_DATA_HOME", home.join("data"))
        .envs(env.iter().copied())
        .stdin(Stdio::from(slave.try_clone().unwrap()))
        .stdout(Stdio::from(slave.try_clone().unwrap()))
        .stderr(match stderr {
            Some(file) => Stdio::from(file),
            None => Stdio::from(slave),
        });
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let _no_pair = fork_lock();
    cmd.spawn().expect("start heatsync-tui --mock")
}

/// read what the program writes for `span`, so it never blocks on a full pty and the test can see
/// that the ui came up.
fn drain(master: &OwnedFd, span: Duration) -> Vec<u8> {
    drain_until(master, span, |_| false)
}

/// the same, ending early once `done` holds for what was read: a loaded machine (a build beside the
/// tests) gets the whole `span` to start the program, an idle one does not wait it out.
fn drain_until(master: &OwnedFd, span: Duration, done: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut file = File::from(master.try_clone().unwrap());
    let end = Instant::now() + span;
    let mut buf = [0u8; 8192];
    while Instant::now() < end && !done(&out) {
        let mut fd = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // what poll says is only a hint to read: macos answers for a pty master in ways linux does not,
        // so the read decides, and it cannot wait (the fd is non-blocking)
        unsafe { libc::poll(&mut fd, 1, 50) };
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // EIO: the other end of the pty is gone
            Err(_) => break,
        }
    }
    out
}

/// true once the child is gone; waits at most `span`.
fn gone_within(child: &mut Child, span: Duration) -> bool {
    let end = Instant::now() + span;
    while Instant::now() < end {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// the same, reading the terminal the whole time, the way a real one does; what is read is added to
/// `seen`. (macos holds a program's last close of its terminal until everything it wrote has been
/// read. a test that stopped reading at the first byte it was looking for left the program stuck in
/// its own exit, where not even a kill ends it, and the `wait` after that never returned: the macos
/// job ran to its 20 minute cap.)
fn gone_while_read(
    master: &OwnedFd,
    child: &mut Child,
    span: Duration,
    seen: &mut Vec<u8>,
) -> bool {
    let end = Instant::now() + span;
    while Instant::now() < end {
        seen.extend(drain(master, Duration::from_millis(50)));
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// the program takes over the screen: its ui is up.
const ALT_ON: &[u8] = b"\x1b[?1049h";
/// how long the program may take to come up, or to leave, on a busy machine.
const UP: Duration = Duration::from_secs(15);

fn has(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// a program that stays up and says nothing is waited on for the span and no longer: the read side
/// of every test here ends on its own clock, never on the program's.
#[test]
fn a_silent_program_is_waited_on_for_the_span_and_no_longer() {
    let (master, slave) = pty();
    let mut child = {
        let _no_pair = fork_lock();
        Command::new("sleep")
            .arg("30")
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave))
            .spawn()
            .expect("start sleep")
    };
    let began = Instant::now();
    let seen = drain(&master, Duration::from_millis(400));
    let took = began.elapsed();
    let _ = child.kill();
    let _ = child.wait();
    assert!(seen.is_empty());
    assert!(
        took >= Duration::from_millis(300) && took < Duration::from_secs(3),
        "waited {took:?} for a 400ms span"
    );
}

/// a tty that cannot place a cursor (`TERM=dumb`: an editor's shell buffer) gets the plain refusal a pipe
/// gets, not the chat drawn as a flood of escape codes
#[test]
fn a_dumb_terminal_is_told_plainly_and_nothing_is_drawn() {
    let (master, slave) = pty();
    let mut child = start_in(slave, "dumb", &["env", "TERM=dumb"]);
    let out = drain_until(&master, Duration::from_secs(10), |b| has(b, b"USAGE"));
    assert!(
        has(&out, b"not a terminal"),
        "{}",
        String::from_utf8_lossy(&out)
    );
    assert!(
        !has(&out, b"\x1b[?1049h"),
        "the alternate screen was entered"
    );
    assert!(
        gone_within(&mut child, Duration::from_secs(5)),
        "still running"
    );
    assert_eq!(child.wait().unwrap().code(), Some(1));
}

#[test]
fn a_closed_terminal_ends_the_program() {
    let (master, slave) = pty();
    let mut child = start(slave, "hangup-closed");
    let seen = drain_until(&master, UP, |s| has(s, ALT_ON));
    assert!(
        has(&seen, ALT_ON),
        "the ui never came up: {} bytes",
        seen.len()
    );
    drop(master);
    let gone = gone_within(&mut child, LEAVE);
    if !gone {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(gone, "still running {LEAVE:?} after its terminal closed");
    // it leaves through its own exit: giving the screen back to a window that is gone has nobody to tell,
    // and used to panic inside the panic hook and abort (a core dump every time a window was closed). a
    // program that was not scheduled for two seconds is ended by its own alarm (intr.rs): that is the
    // safeguard working on a starved machine, not this bug, so only the abort fails here
    use std::os::unix::process::ExitStatusExt;
    let status = child.wait().unwrap();
    assert_ne!(
        status.signal(),
        Some(libc::SIGABRT),
        "aborted instead of leaving: {status:?}"
    );
}

/// the same close, with what the program says on stderr kept in a file (the one above leaves it on the
/// dead terminal, which is what made a panic there abort): a panic anywhere on the way out is read
/// back as the failure, with its backtrace, so a red run says why by itself.
#[test]
fn a_closed_terminal_leaves_without_a_panic_and_says_what_it_did() {
    let (master, slave) = pty();
    let log = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("hangup-closed-stderr.txt");
    let file = File::create(&log).unwrap();
    let mut child = start_with(
        slave,
        "hangup-closed-log",
        &[],
        &[],
        &[("RUST_BACKTRACE", "1")],
        Some(file),
    );
    let seen = drain_until(&master, UP, |s| has(s, ALT_ON));
    assert!(has(&seen, ALT_ON), "the ui never came up");
    drop(master);
    let gone = gone_within(&mut child, LEAVE);
    if !gone {
        let _ = child.kill();
    }
    let status = child.wait().unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        gone,
        "still running after its terminal closed; stderr:\n{said}"
    );
    assert!(
        !said.contains("panicked at"),
        "a panic on the way out ({status:?}):\n{said}"
    );
    use std::os::unix::process::ExitStatusExt;
    assert_ne!(
        status.signal(),
        Some(libc::SIGABRT),
        "aborted instead of leaving; stderr:\n{said}"
    );
}

#[test]
fn a_kill_on_a_live_terminal_leaves_through_the_normal_exit() {
    let (master, slave) = pty();
    let mut child = start(slave, "hangup-kill");
    let seen = drain_until(&master, UP, |s| has(s, ALT_ON));
    assert!(has(&seen, ALT_ON), "the ui never came up");
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    let mut after = drain_until(&master, UP, |s| has(s, b"\x1b[?1049l"));
    let gone = gone_while_read(&master, &mut child, LEAVE, &mut after);
    // the terminal goes before the last wait: with it gone nothing holds the program's exit
    drop(master);
    if !gone {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(gone, "still running after SIGTERM");
    assert!(
        has(&after, b"\x1b[?1049l"),
        "the alternate screen was not given back"
    );
}

/// leaving the screen and taking it back: what a suspend and a resume do to the terminal. a test's
/// terminal has no shell holding the job, so the kernel drops the stop itself (an orphaned process
/// group is never stopped) and the program runs straight on: what is seen is the whole dance.
fn suspend_gives_and_takes_the_screen(ask: impl Fn(&Child, &OwnedFd)) {
    let (master, slave) = pty();
    let mut child = start(slave, "suspend");
    let seen = drain_until(&master, UP, |s| has(s, ALT_ON));
    assert!(has(&seen, ALT_ON), "the ui never came up");
    ask(&child, &master);
    let after = drain_until(&master, UP, |s| {
        s.windows(8)
            .position(|w| w == b"\x1b[?1049l")
            .is_some_and(|at| has(&s[at..], ALT_ON))
    });
    let at = after.windows(8).position(|w| w == b"\x1b[?1049l");
    let back = at.is_some_and(|at| has(&after[at..], ALT_ON));
    let mut tail = Vec::new();
    // and it still takes keys: `q` leaves
    unsafe { libc::write(master.as_raw_fd(), b"q".as_ptr().cast(), 1) };
    let gone = gone_while_read(&master, &mut child, LEAVE, &mut tail);
    drop(master);
    if !gone {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(
        at.is_some(),
        "the screen was not given back for the suspend"
    );
    assert!(back, "the screen was not taken again after the suspend");
    assert!(gone, "a key did nothing after the resume");
}

#[test]
fn a_stop_signal_gives_the_terminal_back_and_a_resume_takes_it_again() {
    suspend_gives_and_takes_the_screen(|child, _| unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTSTP);
    });
}

#[test]
fn ctrl_z_suspends_the_way_a_shell_expects() {
    suspend_gives_and_takes_the_screen(|_, master| unsafe {
        libc::write(master.as_raw_fd(), b"\x1a".as_ptr().cast(), 1);
    });
}

/// ctrl-l: the screen is wiped and drawn again from nothing. a draw that only writes what changed never
/// repairs text something else wrote over it.
#[test]
fn ctrl_l_wipes_the_screen_and_draws_it_again() {
    let (master, slave) = pty();
    let mut child = start(slave, "ctrl-l");
    let seen = drain_until(&master, UP, |s| has(s, ALT_ON));
    assert!(has(&seen, ALT_ON), "the ui never came up");
    // let the first frames land, then see that a quiet moment writes no wipe
    let _ = drain(&master, Duration::from_millis(800));
    unsafe { libc::write(master.as_raw_fd(), b"\x0c".as_ptr().cast(), 1) };
    let after = drain_until(&master, UP, |s| has(s, b"\x1b[2J"));
    unsafe { libc::write(master.as_raw_fd(), b"q".as_ptr().cast(), 1) };
    let mut tail = Vec::new();
    let gone = gone_while_read(&master, &mut child, LEAVE, &mut tail);
    drop(master);
    if !gone {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(has(&after, b"\x1b[2J"), "ctrl-l wiped nothing");
    assert!(gone, "the program did not leave on q");
}

/// `--mock` is offline: in a namespace with no network (not even a loopback that is up) it starts,
/// draws its rooms and stays up. skipped where the machine does not allow a user namespace.
#[test]
#[cfg(target_os = "linux")]
fn the_demo_starts_and_stays_up_with_no_network_at_all() {
    let allowed = Command::new("unshare")
        .args(["-rn", "true"])
        .status()
        .is_ok_and(|s| s.success());
    if !allowed {
        eprintln!("skipped: `unshare -rn` is not allowed here");
        return;
    }
    let (master, slave) = pty();
    let mut child = start_in(slave, "offline-demo", &["unshare", "-rn"]);
    let rooms = ["pixelpond", "nightshift", "kettle"];
    let mut seen = drain_until(&master, UP, |s| rooms.iter().all(|r| has(s, r.as_bytes())));
    // and it stays up a while after
    seen.extend(drain(&master, Duration::from_secs(2)));
    let alive = child.try_wait().unwrap().is_none();
    // the terminal goes before the kill (see `screens`)
    drop(master);
    let _ = child.kill();
    let _ = child.wait();
    assert!(alive, "the demo stopped without a network");
    assert!(has(&seen, ALT_ON), "the ui never came up");
    for room in rooms {
        assert!(has(&seen, room.as_bytes()), "{room} was never drawn");
    }
}

/// does this output pick a colour (an SGR 30-37, 40-47, 90-97, 100-107, 38 or 48).
fn picks_a_colour(out: &[u8]) -> bool {
    let text = String::from_utf8_lossy(out);
    let mut rest = text.as_ref();
    while let Some(i) = rest.find("\x1b[") {
        rest = &rest[i + 2..];
        let Some(end) = rest.find(|c: char| !(c.is_ascii_digit() || c == ';' || c == ':')) else {
            break;
        };
        if rest.as_bytes()[end] == b'm'
            && rest[..end].split([';', ':']).any(|p| {
                matches!(
                    p.parse::<u16>(),
                    Ok(30..=38 | 40..=48 | 90..=97 | 100..=107)
                )
            })
        {
            return true;
        }
        rest = &rest[end..];
    }
    false
}

/// the demo's first screens, as bytes, with `args` after `--mock` and `env` set.
fn screens(tag: &str, args: &[&str], env: &[(&str, &str)]) -> Vec<u8> {
    let (master, slave) = pty();
    let mut child = start_with(slave, tag, &[], args, env, None);
    let rooms = ["pixelpond", "nightshift", "kettle"];
    let mut seen = drain_until(&master, UP, |s| rooms.iter().all(|r| has(s, r.as_bytes())));
    seen.extend(drain(&master, Duration::from_millis(500)));
    // the terminal goes before the kill, as everywhere in this file: the demo draws until it is ended, and
    // macos holds a program's exit until what it wrote has been read (see `gone_while_read`). killed with
    // the terminal still open and nobody reading, it never finished exiting and the `wait` never returned:
    // the macos job ran to its 20 minute cap inside the no-colour test
    drop(master);
    let _ = child.kill();
    let _ = child.wait();
    assert!(has(&seen, ALT_ON), "{tag}: the ui never came up");
    seen
}

/// NO_COLOR (no-color.org) on the real program, on a real pty: no colour reaches the terminal, the flag
/// can turn it back on (the library under the screen has its own NO_COLOR check, which has to be told
/// to stand down for that), and an empty NO_COLOR counts as unset.
#[test]
fn no_color_takes_every_colour_out_and_the_flag_wins() {
    assert!(
        picks_a_colour(&screens("color-plain", &[], &[])),
        "the demo draws in colour"
    );
    assert!(
        !picks_a_colour(&screens("color-env", &[], &[("NO_COLOR", "1")])),
        "NO_COLOR is set and colour was written"
    );
    assert!(
        picks_a_colour(&screens("color-empty", &[], &[("NO_COLOR", "")])),
        "an empty NO_COLOR is no NO_COLOR"
    );
    assert!(
        !picks_a_colour(&screens("color-never", &["--color", "never"], &[])),
        "--color never and colour was written"
    );
    assert!(
        picks_a_colour(&screens(
            "color-always",
            &["--color=always"],
            &[("NO_COLOR", "1")]
        )),
        "--color always did not beat NO_COLOR"
    );
}
