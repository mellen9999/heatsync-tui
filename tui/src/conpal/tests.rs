use super::*;
use std::sync::atomic::AtomicBool;

fn live() -> &'static AtomicBool {
    Box::leak(Box::new(AtomicBool::new(false)))
}

fn facts(passthrough: &str) -> Facts {
    Facts {
        termname: "linux".into(),
        passthrough: passthrough.into(),
        ..Facts::default()
    }
}

/// the 16 sequences, byte for byte: `ESC ] P`, the slot in one hex digit, then rrggbb.
#[test]
fn the_palette_is_sixteen_sequences_in_heatsyncs_exact_colours() {
    let b = set_bytes();
    assert_eq!(b.len(), 16 * 10);
    let text = String::from_utf8(b.clone()).unwrap();
    let seqs: Vec<&str> = text.split('\x1b').filter(|s| !s.is_empty()).collect();
    assert_eq!(seqs.len(), 16);
    // black, the read gray, the zebra stripe, the link blue, white
    assert_eq!(seqs[0], "]P0000000");
    assert_eq!(seqs[7], "]P7808080");
    assert_eq!(seqs[8], "]P8444444");
    assert_eq!(seqs[12], "]Pc8888ff");
    assert_eq!(seqs[15], "]Pfffffff");
    // the dim fills
    assert_eq!(seqs[1], "]P15f0000");
    assert_eq!(seqs[3], "]P3808000");
    assert_eq!(seqs[5], "]P5800080");
    // the whole thing is EXACT, slot by slot
    for (n, s) in seqs.iter().enumerate() {
        let [r, g, bl] = EXACT[n];
        assert_eq!(*s, format!("]P{n:x}{r:02x}{g:02x}{bl:02x}"));
    }
}

#[test]
fn the_reset_is_esc_bracket_r() {
    assert_eq!(RESET, b"\x1b]R");
}

/// tmux hands the console what is inside `ESC P tmux ;` ... `ESC \`, with every escape in it doubled.
#[test]
fn through_tmux_the_bytes_ride_its_passthrough_with_every_escape_doubled() {
    assert_eq!(wrap(RESET), b"\x1bPtmux;\x1b\x1b]R\x1b\\");
    assert_eq!(wrap(RESET), RESET_TMUX, "the handler's copy is the same");
    let w = wrap(&set_bytes());
    assert!(w.starts_with(b"\x1bPtmux;") && w.ends_with(b"\x1b\\"));
    let inner = &w[b"\x1bPtmux;".len()..w.len() - 2];
    // 16 sequences, each opened by two escapes: tmux takes one off each
    assert_eq!(inner.windows(2).filter(|p| *p == b"\x1b\x1b").count(), 16);
    let mut undoubled = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        undoubled.push(inner[i]);
        i += if inner[i] == 0x1b { 2 } else { 1 };
    }
    assert_eq!(undoubled, set_bytes());
}

/// who may send, and how: the bare console sends directly; tmux only when it lets them out.
#[test]
fn the_route_follows_where_the_app_runs_and_what_tmux_allows() {
    assert_eq!(route(false, false, None), None, "not a console");
    assert_eq!(route(false, true, Some(&facts("on"))), None);
    assert_eq!(route(true, false, None), Some(Route::Bare));
    for on in ["on", "all", ""] {
        assert_eq!(
            route(true, true, Some(&facts(on))),
            Some(Route::Tmux),
            "{on:?}"
        );
    }
    assert_eq!(route(true, true, Some(&facts("off"))), Some(Route::Blocked));
    // tmux that did not answer: never guess, never write into it
    assert_eq!(route(true, true, None), Some(Route::Blocked));
}

#[test]
fn a_blocked_route_sends_nothing_and_holds_nothing() {
    let live = live();
    let mut out = Vec::new();
    assert!(!engage_to(&mut out, Route::Blocked, live));
    assert!(out.is_empty());
    assert!(!live.load(Ordering::SeqCst), "nothing to give back");
    restore_to(&mut out, Route::Blocked, live);
    assert!(out.is_empty(), "and nothing is written on the way out");
}

#[test]
fn setting_it_twice_writes_once() {
    let live = live();
    let mut out = Vec::new();
    assert!(engage_to(&mut out, Route::Bare, live));
    assert_eq!(out, set_bytes());
    assert!(!engage_to(&mut out, Route::Bare, live));
    assert_eq!(out, set_bytes());
    let mut t = Vec::new();
    assert!(engage_to(&mut t, Route::Tmux, self::live()));
    assert_eq!(t, wrap(&set_bytes()));
}

/// every way out ends in the same one function: the first gives it back, the rest find nothing to do.
#[test]
fn the_colours_go_back_once_whichever_way_out_runs_first() {
    for (route, want) in [(Route::Bare, RESET.to_vec()), (Route::Tmux, wrap(RESET))] {
        let live = live();
        let mut out = Vec::new();
        engage_to(&mut out, route, live);
        out.clear();
        restore_to(&mut out, route, live);
        assert_eq!(out, want);
        restore_to(&mut out, route, live);
        assert_eq!(out, want, "a second way out writes nothing");
    }
}

/// a suspend gives them back and a resume sets them again.
#[test]
fn a_suspend_gives_them_back_and_a_resume_sets_them_again() {
    let live = live();
    let mut out = Vec::new();
    engage_to(&mut out, Route::Bare, live);
    restore_to(&mut out, Route::Bare, live);
    assert!(!live.load(Ordering::SeqCst));
    engage_to(&mut out, Route::Bare, live);
    let mut want = set_bytes();
    want.extend_from_slice(RESET);
    want.extend(set_bytes());
    assert_eq!(out, want);
}

/// a normal return (and an unwinding panic) drops the guard: the console gets its colours back.
#[test]
fn dropping_the_guard_gives_the_console_its_colours_back() {
    let live = live();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    {
        let _g = Guard::new(Sink(log.clone()), Route::Tmux, live);
        engage_to(&mut Sink(log.clone()), Route::Tmux, live);
        log.lock().unwrap().clear();
    }
    assert_eq!(*log.lock().unwrap(), wrap(RESET));
    // the panic hook already gave them back: the guard, dropped after it, writes nothing
    log.lock().unwrap().clear();
    {
        let _g = Guard::new(Sink(log.clone()), Route::Bare, live);
        engage_to(&mut Sink(log.clone()), Route::Bare, live);
        restore_to(&mut Sink(log.clone()), Route::Bare, live);
        log.lock().unwrap().clear();
    }
    assert!(log.lock().unwrap().is_empty());
    // and a panic unwinding through a held guard ends the same way
    let live = self::live();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let l2 = log.clone();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _g = Guard::new(Sink(l2.clone()), Route::Bare, live);
        engage_to(&mut Sink(l2), Route::Bare, live);
        panic!("a panic with the palette set");
    }));
    assert!(log.lock().unwrap().ends_with(RESET));
}

/// SIGTERM and SIGHUP: the handler writes the reset itself (no allocation), once.
#[cfg(unix)]
#[test]
fn a_signal_handler_writes_the_reset_once() {
    let read = |route| {
        let live = live();
        live.store(true, Ordering::SeqCst);
        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        write_reset(fds[1], route, live);
        write_reset(fds[1], route, live);
        unsafe { libc::close(fds[1]) };
        let mut got = vec![0u8; 64];
        let n = unsafe { libc::read(fds[0], got.as_mut_ptr().cast(), got.len()) };
        unsafe { libc::close(fds[0]) };
        got.truncate(n as usize);
        got
    };
    assert_eq!(read(Route::Bare), RESET);
    assert_eq!(read(Route::Tmux), RESET_TMUX);
}

/// the panic hook and a suspend both run `alert::restore_terminal`, which ends in `release`.
#[test]
fn the_terminal_restore_ends_with_the_palette_given_back() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    pretend_set(Route::Bare);
    assert!(exact(), "set: the fold targets the exact slots");
    let mut o = Vec::new();
    crate::alert::restore_terminal_to(&mut o);
    assert!(o.ends_with(RESET), "{o:?}");
    assert!(!exact(), "given back: the fold is the console's own again");
    let mut again = Vec::new();
    crate::alert::restore_terminal_to(&mut again);
    assert!(!again.ends_with(RESET), "once");
    pretend_set(Route::Tmux);
    let mut t = Vec::new();
    crate::alert::restore_terminal_to(&mut t);
    assert!(t.ends_with(&wrap(RESET)));
    pretend_unset();
}

#[test]
fn the_words_for_a_blocked_tmux_say_the_line_to_paste() {
    let said = heatsync_core::i18n::tr("tmux.palette_hint");
    assert!(said.contains("set -g allow-passthrough on"), "{said}");
}

/// a resume sets them again after a wait, never before it: tmux drops passthrough sent while it redraws.
#[test]
fn a_resume_sets_the_colours_again_after_its_wait_not_before() {
    assert!(!again_due(0, 10_000), "nothing waiting");
    let due = 1_000 + RESUME_WAIT_MS + 1;
    assert!(!again_due(due, 1_000));
    assert!(!again_due(due, 1_000 + RESUME_WAIT_MS - 1));
    assert!(again_due(due, 1_000 + RESUME_WAIT_MS));
    assert!(again_due(due, 60_000));
}
