//! yank target. tries the system clipboard first, then falls back to OSC 52 so
//! a yank still lands over ssh, where there is no local clipboard daemon to talk
//! to. returns a short label naming which path worked, for the status line: a
//! helper's own name when it took the text and exited well, `"osc52 sent"` when
//! only the terminal was asked (a terminal gives no answer, and many ignore it).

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

/// copy `text` to the clipboard. `Err` carries something worth showing the user.
pub fn copy(text: &str) -> Result<&'static str, String> {
    copy_with(HELPERS, text, osc52)
}

/// the helpers in order: one that is missing or fails hands over to the next, and when none
/// took it the terminal is asked. the error is only the terminal's own (a write that failed).
fn copy_with(
    helpers: &[Helper],
    text: &str,
    ask_terminal: impl FnOnce(&str) -> Result<(), String>,
) -> Result<&'static str, String> {
    for &(bin, args, utf16) in helpers {
        if let Ok(true) = pipe_to(bin, args, utf16, text) {
            return Ok(bin);
        }
    }
    ask_terminal(text).map(|_| "osc52 sent")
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
    use std::cell::Cell;

    /// a `sh` helper: reads all of stdin, then runs `after`.
    #[cfg(unix)]
    fn sh(after: &'static str) -> Helper {
        let args: &'static [&'static str] = Box::leak(Box::new(["-c", after]));
        ("sh", args, false)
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
        assert_eq!(copy_with(&h, "hello", |_| panic!("no osc")), Ok("sh"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_helper_hands_over_to_the_next_and_then_to_the_terminal() {
        let bad = sh("cat >/dev/null; exit 3");
        assert!(pipe_to(bad.0, bad.1, false, "x").is_err());
        let asked = Cell::new(false);
        let ok = sh("cat >/dev/null");
        assert_eq!(copy_with(&[bad, ok], "x", |_| unreachable!()), Ok("sh"));
        let r = copy_with(&[bad, bad], "x", |t| {
            asked.set(t == "x");
            Ok(())
        });
        assert_eq!(r, Ok("osc52 sent"));
        assert!(asked.get(), "the terminal was asked, with the text");
        // a helper that dies without reading is a failure too, not an abort of the chain
        let dead = sh("exit 1");
        assert_eq!(
            copy_with(&[dead, ok], &"y".repeat(1 << 20), |_| unreachable!()),
            Ok("sh")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_stays_up_serving_the_selection_counts_as_taken() {
        // gives the text to nobody but stays running past the wait: copied, and reaped later
        let h = sh("cat >/dev/null; sleep 3");
        let t = std::time::Instant::now();
        assert_eq!(copy_with(&[h], "x", |_| unreachable!()), Ok("sh"));
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn the_terminals_own_failure_is_the_error_when_nothing_else_took_it() {
        let r = copy_with(&[], "x", |_| Err("closed".into()));
        assert_eq!(r, Err("closed".to_string()));
    }

    #[test]
    fn clip_gets_utf16_with_a_byte_order_mark() {
        assert_eq!(utf16_bom("hé"), [0xFF, 0xFE, b'h', 0, 0xE9, 0]);
        assert_eq!(utf16_bom("😀"), [0xFF, 0xFE, 0x3D, 0xD8, 0x00, 0xDE]);
    }
}
