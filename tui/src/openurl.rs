//! open a web link from chat in the system browser. the text is hostile, so it is never what reaches
//! the opener: [`target`] parses it with the WHATWG url parser (the one browsers use: it resolves
//! `user@host` tricks and backslashes, decodes a percent-encoded host, and writes a non-ascii host in
//! its `xn--` form), refuses everything but http(s) with a host, and hands back the parser's own
//! normalised url and host. that url goes to the opener as ONE argument, never through a shell, with
//! the opener's output thrown away so nothing it prints reaches the screen the chat owns.

use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

use heatsync_core::i18n::tr;

const MAX: usize = 2048;

/// a link that may open: the normalised url handed to the opener, and the host shown to the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) url: String,
    pub(crate) host: String,
}

/// the check every open goes through. the Err is the plain line to show.
pub(crate) fn target(raw: &str) -> Result<Target, String> {
    let bad = || tr("input.status_link_bad").to_string();
    // a control character or whitespace is never part of a link someone meant: refused, not repaired
    // (the parser would silently drop a tab or newline)
    if raw.len() > MAX || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(bad());
    }
    let u = url::Url::parse(raw).map_err(|_| {
        if non_ascii_host(raw) {
            tr("input.status_link_idn").to_string()
        } else {
            bad()
        }
    })?;
    if !matches!(u.scheme(), "http" | "https") || u.as_str().len() > MAX {
        return Err(bad());
    }
    let host = u.host_str().filter(|h| !h.is_empty()).ok_or_else(bad)?;
    Ok(Target {
        host: host.to_string(),
        url: u.as_str().to_string(),
    })
}

/// the text between the scheme and the first `/ ? #` has a non-ascii letter. the url crate's idna
/// backend in this build (idna_adapter 1.0.0, no unicode tables) cannot turn such a host into its
/// `xn--` form and refuses it; that is said in its own words, not as "not a web link". with a real
/// adapter the parse succeeds and the host shows as `xn--…` (see the lookalike test).
fn non_ascii_host(raw: &str) -> bool {
    let rest = raw.split_once(':').map_or("", |p| p.1);
    let rest = rest.trim_start_matches(['/', '\\']);
    rest.split(['/', '?', '#', '\\'])
        .next()
        .is_some_and(|h| !h.is_ascii())
}

/// the systems an opener is chosen for. a plain value so every one is testable on any host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    #[cfg(not(test))]
    fn here() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// the opener and its arguments for `os`: the url is the last and only argument that carries it, and
/// no shell is ever named.
pub(crate) fn argv_for(os: Os, url: &str) -> (&'static str, Vec<String>) {
    match os {
        Os::Mac => ("open", vec![url.to_string()]),
        // no `cmd /c start`: that reads the url through a shell and `&` would end it
        Os::Windows => (
            "rundll32",
            vec!["url.dll,FileProtocolHandler".to_string(), url.to_string()],
        ),
        Os::Linux => ("xdg-open", vec![url.to_string()]),
    }
}

/// start `prog` on `args` with its output thrown away, and reap it on its own thread. when it exits
/// without success the line saying so goes down `failed`, for the status line.
/// the Err is only a spawn that never started.
// the tests that start a real program are unix only, and tests never launch one: unused in a windows test build
#[cfg_attr(all(test, not(unix)), allow(dead_code))]
fn run(prog: &str, args: &[String], failed: &Sender<String>) -> Result<(), ()> {
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // its own process group: whatever the opener turns out to be (xdg-open falls back to links, lynx
    // or w3m), it is not the terminal's foreground program, so it can neither read the keys nor
    // change how the terminal behaves
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|_| ())?;
    let (name, failed) = (prog.to_string(), failed.clone());
    std::thread::spawn(move || {
        if !child.wait().is_ok_and(|s| s.success()) {
            let _ = failed.send(heatsync_core::i18n::trf(
                "input.status_link_failed",
                &[("opener", &name)],
            ));
        }
    });
    Ok(())
}

/// a graphical session to open a browser in. only linux can know it is missing (an ssh login with no
/// display); macos and windows always have one.
pub(crate) fn display_ok(linux: bool, display: bool, wayland: bool) -> bool {
    !linux || display || wayland
}

#[cfg(not(test))]
pub(crate) fn session_ok() -> bool {
    let set = |k| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    display_ok(
        cfg!(all(unix, not(target_os = "macos"))),
        set("DISPLAY"),
        set("WAYLAND_DISPLAY"),
    )
}

/// the tests have no desktop.
#[cfg(test)]
pub(crate) fn session_ok() -> bool {
    false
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
pub(crate) fn open(url: &str, failed: &Sender<String>) -> Result<(), String> {
    launch(&target(url)?.url, failed)
}

/// the login's "open the page for me": the same opener and the same rules as a link in chat, and
/// nothing to say when it does not open, because the address is already printed. with no graphical
/// session (an ssh login, a bare tty) nothing is started at all: there `xdg-open` picks a text
/// browser, which took over the terminal the login was about to ask its question in.
pub(crate) fn open_quietly(url: &str) {
    let (failed, _nobody) = std::sync::mpsc::channel();
    let _ = open(url, &failed);
}

/// tests never start a program: they read what would have been opened.
#[cfg(test)]
fn launch(url: &str, _failed: &Sender<String>) -> Result<(), String> {
    OPENED.with(|o| o.borrow_mut().push(url.to_string()));
    Ok(())
}

#[cfg(not(test))]
fn launch(url: &str, failed: &Sender<String>) -> Result<(), String> {
    if !session_ok() {
        return Err(tr("input.status_link_nobrowser").into());
    }
    let (prog, args) = argv_for(Os::here(), url);
    run(prog, &args, failed).map_err(|_| tr("input.status_link_nobrowser").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(raw: &str) -> (String, String) {
        let t = target(raw).unwrap_or_else(|e| panic!("{raw:?} refused: {e}"));
        (t.host, t.url)
    }

    fn refused(raw: &str) -> String {
        target(raw).expect_err(&format!("{raw:?} should not open"))
    }

    #[test]
    fn the_host_shown_is_the_one_a_browser_would_open() {
        // userinfo is a login, never the host
        assert_eq!(
            ok("https://google.com@evil.example/p"),
            (
                "evil.example".into(),
                "https://google.com@evil.example/p".into()
            )
        );
        // a backslash ends the host, as in every browser: this opens evil.example, not good.com
        assert_eq!(
            ok("https://evil.example\\@good.com/"),
            (
                "evil.example".into(),
                "https://evil.example/@good.com/".into()
            )
        );
        // a trailing dot is kept, so it is seen
        assert_eq!(ok("https://example.com./x").0, "example.com.");
        // ip literals, written however, shown as the address that will be dialled
        assert_eq!(ok("http://127.0.0.1:8080/x").0, "127.0.0.1");
        assert_eq!(
            ok("http://0x7f.1/"),
            ("127.0.0.1".into(), "http://127.0.0.1/".into())
        );
        assert_eq!(ok("https://[::1]:3000/x").0, "[::1]");
        // a percent-encoded host is decoded before it is shown
        assert_eq!(
            ok("https://%65vil.example/"),
            ("evil.example".into(), "https://evil.example/".into())
        );
        // an upper-case scheme and host are normalised: the opener gets the parser's form
        assert_eq!(
            ok("HTTP://Heatsync.ORG/X"),
            ("heatsync.org".into(), "http://heatsync.org/X".into())
        );
        // no slashes after the scheme: a browser reads it as a host, so it is shown as one
        // three slashes: the same, the parser drops the empty one
        assert_eq!(ok("https:///x.com/p").0, "x.com");
        assert_eq!(
            ok("https:evil.example"),
            ("evil.example".into(), "https://evil.example/".into())
        );
    }

    #[test]
    fn what_is_not_a_plain_web_link_is_refused_in_plain_words() {
        let bad = tr("input.status_link_bad").to_string();
        for raw in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "vbscript:x",
            "vscode://x",
            "ftp://x.com/a",
            "mailto:a@b.c",
            "heatsync.org",
            "--help",
            "-h",
            "",
            "https://",
            "https://a b",
        ] {
            assert_eq!(refused(raw), bad, "{raw:?}");
        }
        // a tab, a newline or any control character: refused, not quietly repaired
        for raw in [
            "https://a.com/x\ty",
            "https://a.com/x\ny",
            "https://a.com/x\ry",
            "https://a.com/\x1b]0;x\x07",
            "https://a.com/\u{9c}",
            "https://a.com/\u{85}",
        ] {
            assert_eq!(refused(raw), bad, "{raw:?}");
        }
        // 3000 bytes
        assert_eq!(refused(&format!("https://a.com/{}", "x".repeat(3000))), bad);
        assert!(target(&format!("https://a.com/{}", "x".repeat(1900))).is_ok());
    }

    #[test]
    fn a_lookalike_host_never_shows_as_the_real_one() {
        // a cyrillic а in apple.com. this build's idna backend cannot write it as xn--pple-43d.com and
        // the parse refuses it (said in its own words); with a full backend it would show as xn-- . what
        // can never happen is a non-ascii host passing, or showing as apple.com
        for raw in ["https://\u{0430}pple.com/login", "https://m\u{fc}nchen.de/"] {
            match target(raw) {
                Err(e) => assert_eq!(e, tr("input.status_link_idn"), "{raw:?}"),
                Ok(t) => {
                    assert!(t.host.is_ascii() && t.host.contains("xn--"), "{t:?}");
                    assert!(t.url.is_ascii(), "{t:?}");
                }
            }
        }
        // a host already in xn-- form is shown as it is
        assert_eq!(ok("https://xn--pple-43d.com/login").0, "xn--pple-43d.com");
    }

    #[test]
    fn the_url_is_one_argument_whatever_it_holds() {
        let urls = [
            "https://a.com/x",
            "https://a.com/$(rm -rf ~)",
            "https://a.com/;touch${IFS}x",
            "https://a.com/`id`&&echo",
            "https://a.com/--help",
            "https://a.com/?a=1&b=2|c^d%PATH%\"q\"'r'%20s",
        ];
        let want = [
            (Os::Linux, "xdg-open", 0),
            (Os::Mac, "open", 0),
            (Os::Windows, "rundll32", 1),
        ];
        for (os, prog, lead) in want {
            for url in urls {
                let (p, args) = argv_for(os, url);
                assert_eq!(p, prog);
                assert_eq!(args.len(), lead + 1, "{os:?} {args:?}");
                assert_eq!(args.last().map(String::as_str), Some(url), "{os:?}");
                assert!(args.iter().filter(|a| a.contains("a.com")).count() == 1);
                for bad in ["cmd", "sh", "bash", "powershell", "start"] {
                    assert_ne!(p, bad);
                    assert!(args.iter().all(|a| a != bad), "{os:?} {args:?}");
                }
            }
        }
        assert_eq!(
            argv_for(Os::Windows, "https://a.com/").1[0],
            "url.dll,FileProtocolHandler"
        );
    }

    // over ssh `login twitch` used to start xdg-open, which started links in the login's own terminal:
    // it took the keys and left the terminal raw, so "is that you? [y/N]" could not be answered
    #[cfg(unix)]
    #[test]
    fn the_opener_is_never_the_terminals_foreground_program() {
        let dir = std::env::temp_dir().join(format!("hs-opener-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("pgid");
        let (tx, _rx) = std::sync::mpsc::channel();
        // the child writes its own pid and its process group: they are the same only for a group leader
        let script = format!("echo $$ $(ps -o pgid= -p $$) > '{}'", out.to_string_lossy());
        assert!(run("sh", &["-c".to_string(), script], &tx).is_ok());
        let mut said = String::new();
        for _ in 0..200 {
            said = std::fs::read_to_string(&out).unwrap_or_default();
            if said.split_whitespace().count() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&dir);
        let mut it = said.split_whitespace();
        let (pid, pgid) = (it.next(), it.next());
        assert!(pid.is_some(), "the opener never ran: {said:?}");
        assert_eq!(pid, pgid, "the opener shares the terminal's process group");
        let ours = std::process::Command::new("ps")
            .args(["-o", "pgid=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        assert_ne!(
            pgid,
            Some(String::from_utf8_lossy(&ours.stdout).trim()),
            "the opener is in this program's own group"
        );
    }

    #[test]
    fn the_logins_open_goes_through_the_same_check_as_a_link() {
        open_quietly("https://heatsync.org/cli");
        open_quietly("javascript:alert(1)");
        open_quietly("not a link");
        assert_eq!(opened(), vec!["https://heatsync.org/cli".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn an_opener_that_fails_is_reported_and_one_that_works_is_silent() {
        use std::{sync::mpsc::channel, time::Duration};
        let wait = Duration::from_secs(5);
        let (tx, rx) = channel();
        assert!(run("false", &[], &tx).is_ok());
        assert_eq!(
            rx.recv_timeout(wait).as_deref(),
            Ok("false did not open the link")
        );
        // a program that is not there never started: the caller says so at once
        assert!(run("heatsync-no-such-opener", &[], &tx).is_err());
        assert!(rx.try_recv().is_err());
        // success sends nothing; the channel closing (all senders gone) proves the thread finished
        let (tx, rx) = channel();
        assert!(run("true", &[], &tx).is_ok());
        drop(tx);
        assert!(rx.recv_timeout(wait).is_err());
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
            assert_eq!(
                open(bad, &std::sync::mpsc::channel().0),
                Err(tr("input.status_link_bad").to_string())
            );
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
