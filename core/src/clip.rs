//! yank target. tries the system clipboard first, then, inside tmux, tmux's own copy (which also asks
//! the terminal around it), then OSC 52 so a yank still lands over ssh, where there is no local
//! clipboard daemon to talk to. returns a short label naming which path worked, for the status line: a
//! helper's own name when it took the text and exited well, `"tmux"` when tmux took it and passes it on
//! to the terminal, [`TMUX_ONLY`] when tmux took it and nothing outside tmux will see it (the caller
//! must not say it was copied to the clipboard), `"osc52 sent"` when only the terminal was asked (a
//! terminal gives no answer, and many ignore it).

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use crate::block::b64;
use crate::i18n::trf;

/// a clipboard tool: its name, its arguments, and whether it wants UTF-16 on stdin.
type Helper = (&'static str, &'static [&'static str], bool);

/// the tools to try in order on this system — whichever is installed.
#[cfg(target_os = "macos")]
const HELPERS: &[Helper] = &[("pbcopy", &[], false)];
/// `clip` reads the console's code page unless it is handed UTF-16 with a byte-order mark.
#[cfg(windows)]
const HELPERS: &[Helper] = &[("clip", &[], true)];
#[cfg(not(any(target_os = "macos", windows)))]
const HELPERS: &[Helper] = &[
    ("wl-copy", &[], false),
    ("xclip", &["-selection", "clipboard"], false),
];

/// how long a helper gets to take the text and exit. one still running after this is
/// serving the selection from the foreground (the clipboard is set); it is reaped
/// whenever it ends.
const WAIT: Duration = Duration::from_secs(2);

/// hands the text to tmux; true = tmux took it
type GiveToTmux = fn(&str) -> bool;

/// the label of a copy that only tmux holds: paste it inside tmux, nowhere else.
pub const TMUX_ONLY: &str = "tmux only";

/// how long tmux gets to take a copy: a stuck server never holds the screen longer than this.
const TMUX_WAIT: Duration = Duration::from_secs(2);

/// copy `text` to the clipboard. `Err` carries something worth showing the user. inside tmux a copy
/// that tmux took is [`TMUX_ONLY`]: this caller cannot tell whether tmux passes it on.
pub fn copy(text: &str) -> Result<&'static str, String> {
    copy_in(text, || false)
}

/// [`copy`], where the caller knows whether tmux passes a copy on to the terminal around it
/// (asked only when tmux took the text).
pub fn copy_in(
    text: &str,
    tmux_passes_it_on: impl FnOnce() -> bool,
) -> Result<&'static str, String> {
    let in_tmux = std::env::var_os("TMUX").is_some();
    copy_with(
        HELPERS,
        text,
        in_tmux.then_some((tmux_buffer as GiveToTmux, tmux_passes_it_on)),
        osc52,
    )
}

/// the helpers in order: one that is missing or fails hands over to the next, then tmux (when this
/// is tmux: `Some((how to give it to tmux, whether tmux passes it on))`), and when none took it the
/// terminal is asked. the error is only the terminal's own (a write that failed).
fn copy_with<F: FnOnce() -> bool>(
    helpers: &[Helper],
    text: &str,
    tmux: Option<(GiveToTmux, F)>,
    ask_terminal: impl FnOnce(&str) -> Result<(), String>,
) -> Result<&'static str, String> {
    for &(bin, args, utf16) in helpers {
        if let Ok(true) = pipe_to(bin, args, utf16, text) {
            return Ok(bin);
        }
    }
    if let Some((give, passes_on)) = tmux {
        if give(text) {
            return Ok(if passes_on() { "tmux" } else { TMUX_ONLY });
        }
    }
    ask_terminal(text).map(|_| "osc52 sent")
}

/// `tmux set-buffer -w -- text`: tmux keeps the text in its own paste buffer and, with the default
/// `set-clipboard external`, sends it to the clipboard of the terminal around it. a plain OSC 52 is
/// eaten by a default tmux, so this is the way a copy gets out of one. true = tmux took it, in time.
fn tmux_buffer(text: &str) -> bool {
    use std::time::Instant;
    let Ok(mut child) = Command::new("tmux")
        .args(["set-buffer", "-w", "--", text])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + TMUX_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return st.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// spawn `bin`, hand it `text` on stdin, and wait for it to say it took it. `Ok(false)` = not
/// installed; `Err` = it ran and failed (a bad exit, or it closed its stdin on us).
fn pipe_to(bin: &str, args: &[&str], utf16: bool, text: &str) -> Result<bool, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // pbcopy reads the locale's encoding, which a bare environment (ssh, cron) leaves as ascii
    #[cfg(target_os = "macos")]
    cmd.env("LC_CTYPE", "UTF-8");
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{bin}: {e}")),
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(trf("clip.no_stdin", &[("bin", bin)]));
    };
    let bytes = if utf16 {
        utf16_bom(text)
    } else {
        text.as_bytes().to_vec()
    };
    let wrote = stdin.write_all(&bytes);
    drop(stdin);
    // every child is waited for, or it stays a zombie until we exit. the wait is on a thread
    // so a helper that stays up (it serves the selection) cannot hold the terminal.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait());
    });
    let ended = rx.recv_timeout(WAIT);
    if let Err(e) = wrote {
        return Err(format!("{bin}: {e}"));
    }
    match ended {
        Ok(Ok(st)) if !st.success() => Err(format!("{bin}: {st}")),
        Ok(Err(e)) => Err(format!("{bin}: {e}")),
        _ => Ok(true),
    }
}

/// UTF-16 little-endian with a byte-order mark, which is what `clip` takes to mean unicode.
fn utf16_bom(text: &str) -> Vec<u8> {
    std::iter::once(0xFEFF_u16)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// ask the terminal itself to set the clipboard (OSC 52). wrapped for tmux,
/// which otherwise swallows the sequence instead of passing it to the outer
/// terminal. many terminals require this to be enabled, so it is the last resort.
fn osc52(text: &str) -> Result<(), String> {
    let payload = b64(text.as_bytes());
    let seq = format!("\x1b]52;c;{payload}\x07");
    let out = if std::env::var_os("TMUX").is_some() {
        format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b"))
    } else {
        seq
    };
    let mut stdout = std::io::stdout();
    stdout
        .write_all(out.as_bytes())
        .map_err(|e| e.to_string())?;
    stdout.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a `sh` helper: reads all of stdin, then runs `after`.
    #[cfg(unix)]
    fn sh(after: &'static str) -> Helper {
        let args: &'static [&'static str] = Box::leak(Box::new(["-c", after]));
        ("sh", args, false)
    }

    /// not inside tmux
    const NO_TMUX: Option<(GiveToTmux, fn() -> bool)> = None;

    #[test]
    fn inside_tmux_a_copy_tmux_took_is_named_for_how_far_it_goes() {
        let took: fn(&str) -> bool = |t| t == "hi";
        let sent = copy_with(&[], "hi", Some((took, || true)), |_| unreachable!());
        assert_eq!(sent, Ok("tmux"));
        let kept = copy_with(&[], "hi", Some((took, || false)), |_| unreachable!());
        assert_eq!(kept, Ok(TMUX_ONLY));
        // whether tmux passes it on is only asked when tmux took it
        let refused: fn(&str) -> bool = |_| false;
        let r = copy_with(&[], "hi", Some((refused, || unreachable!())), |_| Ok(()));
        assert_eq!(r, Ok("osc52 sent"));
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_still_comes_before_tmux() {
        let took: fn(&str) -> bool = |_| unreachable!();
        let h = [sh("cat >/dev/null")];
        assert_eq!(
            copy_with(&h, "hi", Some((took, || true)), |_| unreachable!()),
            Ok("sh")
        );
    }

    #[test]
    fn a_missing_helper_is_not_an_error() {
        assert_eq!(
            pipe_to("hs-no-such-clipboard-tool", &[], false, "x"),
            Ok(false)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_took_it_and_exited_well_is_named() {
        let h = [sh("cat >/dev/null")];
        assert_eq!(
            copy_with(&h, "hello", NO_TMUX, |_| panic!("no osc")),
            Ok("sh")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_helper_hands_over_to_the_next_and_then_to_the_terminal() {
        let bad = sh("cat >/dev/null; exit 3");
        assert!(pipe_to(bad.0, bad.1, false, "x").is_err());
        let asked = std::cell::Cell::new(false);
        let ok = sh("cat >/dev/null");
        assert_eq!(
            copy_with(&[bad, ok], "x", NO_TMUX, |_| unreachable!()),
            Ok("sh")
        );
        let r = copy_with(&[bad, bad], "x", NO_TMUX, |t| {
            asked.set(t == "x");
            Ok(())
        });
        assert_eq!(r, Ok("osc52 sent"));
        assert!(asked.get(), "the terminal was asked, with the text");
        // a helper that dies without reading is a failure too, not an abort of the chain
        let dead = sh("exit 1");
        assert_eq!(
            copy_with(
                &[dead, ok],
                &"y".repeat(1 << 20),
                NO_TMUX,
                |_| unreachable!()
            ),
            Ok("sh")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_stays_up_serving_the_selection_counts_as_taken() {
        // gives the text to nobody but stays running past the wait: copied, and reaped later
        let h = sh("cat >/dev/null; sleep 3");
        let t = std::time::Instant::now();
        assert_eq!(copy_with(&[h], "x", NO_TMUX, |_| unreachable!()), Ok("sh"));
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn the_terminals_own_failure_is_the_error_when_nothing_else_took_it() {
        let r = copy_with(&[], "x", NO_TMUX, |_| Err("closed".into()));
        assert_eq!(r, Err("closed".to_string()));
    }

    #[test]
    fn clip_gets_utf16_with_a_byte_order_mark() {
        assert_eq!(utf16_bom("hé"), [0xFF, 0xFE, b'h', 0, 0xE9, 0]);
        assert_eq!(utf16_bom("😀"), [0xFF, 0xFE, 0x3D, 0xD8, 0x00, 0xDE]);
    }
}
