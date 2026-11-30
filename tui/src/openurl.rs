//! open a web link from chat in the system browser. the text is hostile: `heatsync_core::links::target`
//! has already refused everything but plain http(s) (no control chars, no whitespace, bounded), and here
//! the url is handed to the opener as ONE argument, never through a shell, with the opener's output
//! thrown away so nothing it prints reaches the screen the chat owns.

#[cfg(not(test))]
use std::process::{Command, Stdio};

use heatsync_core::i18n::tr;
use heatsync_core::links;

/// the opener and its arguments: the url is the last and only argument that carries it.
pub(crate) fn argv(url: &str) -> (&'static str, Vec<String>) {
    if cfg!(target_os = "macos") {
        ("open", vec![url.to_string()])
    } else if cfg!(windows) {
        // no `cmd /c start`: that reads the url through a shell and `&` would end it
        (
            "rundll32",
            vec!["url.dll,FileProtocolHandler".to_string(), url.to_string()],
        )
    } else {
        ("xdg-open", vec![url.to_string()])
    }
}

/// a graphical session to open a browser in. only linux can know it is missing (an ssh login with no
/// display); macos and windows always have one.
pub(crate) fn display_ok(linux: bool, display: bool, wayland: bool) -> bool {
    !linux || display || wayland
}

#[cfg(not(test))]
fn session_ok() -> bool {
    let set = |k| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    display_ok(
        cfg!(all(unix, not(target_os = "macos"))),
        set("DISPLAY"),
        set("WAYLAND_DISPLAY"),
    )
}

#[cfg(test)]
thread_local! {
    static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// the links `open` was asked to open on this thread (tests only).
#[cfg(test)]
pub(crate) fn opened() -> Vec<String> {
    OPENED.with(|o| o.borrow().clone())
}

/// open `url`; the Err is the plain line to show. nothing is copied or retried.
pub(crate) fn open(url: &str) -> Result<(), String> {
    let t = links::target(url).map_err(|_| tr("input.status_link_bad").to_string())?;
    launch(&t.url)
}

/// tests never start a program: they read what would have been opened.
#[cfg(test)]
fn launch(url: &str) -> Result<(), String> {
    OPENED.with(|o| o.borrow_mut().push(url.to_string()));
    Ok(())
}

#[cfg(not(test))]
fn launch(url: &str) -> Result<(), String> {
    if !session_ok() {
        return Err(tr("input.status_link_nobrowser").into());
    }
    let (prog, args) = argv(url);
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| tr("input.status_link_nobrowser").to_string())?;
    // reap it so it never lingers as a zombie
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_url_is_one_argument_whatever_it_holds() {
        for url in [
            "https://a.com/x",
            "https://a.com/$(rm -rf ~)",
            "https://a.com/;touch${IFS}x",
            "https://a.com/`id`&&echo",
            "https://a.com/--help",
        ] {
            let (prog, args) = argv(url);
            assert!(!prog.contains(' ') && !["sh", "bash", "cmd"].contains(&prog));
            assert_eq!(
                args.iter().filter(|a| a.contains("a.com")).count(),
                1,
                "{args:?}"
            );
            assert_eq!(args.last().map(String::as_str), Some(url));
        }
    }

    #[test]
    fn a_link_that_fails_the_check_never_reaches_the_opener() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://a b",
            "-h",
            "https://a.com/\x1b]0;x\x07",
        ] {
            assert_eq!(open(bad), Err(tr("input.status_link_bad").to_string()));
        }
    }

    #[test]
    fn no_display_on_linux_is_said_not_tried() {
        assert!(!display_ok(true, false, false));
        assert!(display_ok(true, true, false));
        assert!(display_ok(true, false, true));
        assert!(
            display_ok(false, false, false),
            "macos and windows have one"
        );
    }
}
