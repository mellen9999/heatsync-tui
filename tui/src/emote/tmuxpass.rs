//! the picture library turns tmux's `allow-passthrough` on for the pane it runs in (`tmux set -p`, the
//! pane's own option, never the server's or the config file's) and never puts it back, so the shell in
//! that pane would keep it after the app is gone. the value the pane had is noted before the library
//! runs and put back on exit: unset again if the pane had none of its own.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// what the pane's own option was before: `Some(None)` = it had none (it followed the server's). left
/// empty when tmux could not be asked, so nothing is ever put back from a guess.
static WAS: Mutex<Option<Option<String>>> = Mutex::new(None);
/// noted once, before the library changes the option: a later call would read the changed value
static NOTED: AtomicBool = AtomicBool::new(false);

/// how long tmux gets to answer: quitting never waits on a stuck server for longer than this.
const WAIT: Duration = Duration::from_millis(400);

fn pane() -> Option<String> {
    std::env::var("TMUX_PANE").ok().filter(|p| !p.is_empty())
}

/// run a program with a deadline: `None` when it fails, cannot start, or is still running at the
/// deadline (it is killed by its own pid then).
pub(crate) fn run_bounded(program: &str, args: &[&str], wait: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    status.success().then(|| out.trim().to_string())
}

fn tmux(args: &[&str]) -> Option<String> {
    tmux_bounded(&[], args)
}

/// every call to tmux goes through here, so a hung server costs `WAIT`, never the whole app. `base`
/// picks the server (`-L name`); production leaves it empty. the answer is trimmed.
pub(crate) fn tmux_bounded(base: &[&str], args: &[&str]) -> Option<String> {
    tmux_bounded_wait(base, args, WAIT)
}

/// [`tmux_bounded`] with its own deadline: a test that starts a fresh server on a loaded machine
/// needs far longer than the app ever gives a running one.
pub(crate) fn tmux_bounded_wait(base: &[&str], args: &[&str], wait: Duration) -> Option<String> {
    let all: Vec<&str> = base.iter().chain(args).copied().collect();
    run_bounded("tmux", &all, wait)
}

/// this pane's own value of the option: `None` = tmux did not answer, `Some(None)` = the pane has no
/// value of its own, `Some(Some(v))` = it has.
fn pane_value(pane: &str) -> Option<Option<String>> {
    let v = tmux(&["show-options", "-p", "-v", "-t", pane, "allow-passthrough"])?;
    Some(Some(v).filter(|v| !v.is_empty()))
}

/// note the pane's value, once, before the library changes it. nothing outside tmux, and nothing noted
/// when tmux could not be asked (then nothing is put back either).
pub fn remember() {
    let Some(p) = pane() else { return };
    if std::env::var_os("TMUX").is_none() || NOTED.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(v) = pane_value(&p) {
        *WAS.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
    }
}

/// the tmux arguments that put the pane back, or `None` when it already is how it was. `now` is what the
/// pane holds (`None` = could not be read: put it back anyway, it is the same value or an unset).
fn undo(pane: &str, was: &Option<String>, now: &Option<Option<String>>) -> Option<Vec<String>> {
    if now.as_ref() == Some(was) {
        return None;
    }
    let mut a: Vec<String> = ["set-option", "-p", "-t", pane].map(String::from).to_vec();
    match was {
        Some(v) => {
            a.push("allow-passthrough".into());
            a.push(v.clone());
        }
        None => {
            a.push("-u".into());
            a.push("allow-passthrough".into());
        }
    }
    Some(a)
}

/// put the pane's option back. the very last thing an exit does, after the terminal is whole again;
/// bounded, and safe to run twice.
pub fn restore() {
    let Some(p) = pane() else { return };
    let Some(was) = WAS.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    if let Some(args) = undo(&p, &was, &pane_value(&p)) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        tmux(&args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    #[test]
    fn a_pane_that_had_none_is_unset_again() {
        let a = undo("%3", &None, &Some(s("on"))).unwrap();
        assert_eq!(
            a,
            ["set-option", "-p", "-t", "%3", "-u", "allow-passthrough"]
        );
    }

    #[test]
    fn a_pane_that_had_a_value_gets_it_back() {
        let a = undo("%3", &s("all"), &Some(s("on"))).unwrap();
        assert_eq!(
            a,
            ["set-option", "-p", "-t", "%3", "allow-passthrough", "all"]
        );
    }

    #[test]
    fn a_pane_already_as_it_was_is_left_alone() {
        assert_eq!(undo("%3", &s("on"), &Some(s("on"))), None);
        assert_eq!(undo("%3", &None, &Some(None)), None);
    }

    #[test]
    fn a_pane_that_cannot_be_read_is_put_back_to_what_was_noted() {
        assert!(undo("%3", &None, &None).is_some());
    }

    #[test]
    fn a_tmux_that_did_not_answer_at_the_start_puts_nothing_back() {
        // nothing noted: restore finds no value and does not touch the pane
        *WAS.lock().unwrap_or_else(|e| e.into_inner()) = None;
        restore();
        assert!(WAS.lock().unwrap_or_else(|e| e.into_inner()).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_stuck_program_is_given_up_on_and_killed() {
        let at = Instant::now();
        assert_eq!(
            run_bounded("sleep", &["5"], Duration::from_millis(150)),
            None
        );
        assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn an_answer_in_time_is_read_and_a_failure_or_missing_program_is_none() {
        assert_eq!(
            run_bounded("echo", &["hi"], Duration::from_secs(2)),
            s("hi")
        );
        assert_eq!(run_bounded("false", &[], Duration::from_secs(2)), None);
        assert_eq!(
            run_bounded("no-such-program-here", &[], Duration::from_secs(2)),
            None
        );
    }

    /// a bare `Command::new("tmux")` in the picture code would put a hung server on the ui or render
    /// thread again: every call goes through `tmux_bounded`.
    #[test]
    fn no_picture_code_asks_tmux_without_a_deadline() {
        let files = [
            ("render.rs", include_str!("render.rs")),
            ("fbvis.rs", include_str!("fbvis.rs")),
            ("fb.rs", include_str!("fb.rs")),
            ("da1.rs", include_str!("da1.rs")),
            ("blit.rs", include_str!("blit.rs")),
            ("kittycells.rs", include_str!("kittycells.rs")),
        ];
        for (name, src) in files {
            let code = src.split("#[cfg(test)]").next().unwrap_or(src);
            assert!(
                !code.contains("Command::new(\"tmux\")"),
                "{name} runs tmux without a deadline"
            );
        }
    }
}
