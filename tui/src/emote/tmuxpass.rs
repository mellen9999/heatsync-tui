//! the picture library turns tmux's `allow-passthrough` on for the pane it runs in (`tmux set -p`, the
//! pane's own option, never the server's or the config file's) and never puts it back, so the shell in
//! that pane would keep it after the app is gone. the value the pane had is noted before the library
//! runs and put back on exit: unset again if the pane had none of its own.

use std::process::{Command, Stdio};
use std::sync::Mutex;

/// what the pane's own option was before: `Some(None)` = it had none (it followed the server's).
static WAS: Mutex<Option<Option<String>>> = Mutex::new(None);

fn pane() -> Option<String> {
    std::env::var("TMUX_PANE").ok().filter(|p| !p.is_empty())
}

fn tmux(args: &[&str]) -> Option<String> {
    let out = Command::new("tmux")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// this pane's own value of the option (`None` = no value of its own).
fn pane_value(pane: &str) -> Option<String> {
    tmux(&["show-options", "-p", "-v", "-t", pane, "allow-passthrough"]).filter(|v| !v.is_empty())
}

/// note the pane's value, once, before the library changes it. nothing outside tmux.
pub fn remember() {
    let Some(p) = pane() else { return };
    if std::env::var_os("TMUX").is_none() {
        return;
    }
    let mut was = WAS.lock().unwrap_or_else(|e| e.into_inner());
    if was.is_none() {
        *was = Some(pane_value(&p));
    }
}

/// the tmux arguments that put the pane back, or `None` when it already is how it was.
fn undo(pane: &str, was: &Option<String>, now: &Option<String>) -> Option<Vec<String>> {
    if was == now {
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

/// put the pane's option back. runs on a normal exit and in the panic hook; safe to run twice.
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
        let a = undo("%3", &None, &s("on")).unwrap();
        assert_eq!(
            a,
            ["set-option", "-p", "-t", "%3", "-u", "allow-passthrough"]
        );
    }

    #[test]
    fn a_pane_that_had_a_value_gets_it_back() {
        let a = undo("%3", &s("all"), &s("on")).unwrap();
        assert_eq!(
            a,
            ["set-option", "-p", "-t", "%3", "allow-passthrough", "all"]
        );
    }

    #[test]
    fn a_pane_already_as_it_was_is_left_alone() {
        assert_eq!(undo("%3", &s("on"), &s("on")), None);
        assert_eq!(undo("%3", &None, &None), None);
    }
}
