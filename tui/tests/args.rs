//! what the program says to an option it was never given, before it opens anything. runs the real
//! binary with its output piped, so a run that wrongly went on to open the chat would stop at the
//! "not a terminal" line instead (exit 1), and a typo is told from that.

use std::process::{Command, Stdio};

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let home = std::env::temp_dir().join(format!("hs-args-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_heatsync-tui"))
        .args(args)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn an_option_that_does_not_exist_is_refused_by_name() {
    for bad in ["--verison", "-x", "--bogus"] {
        let (code, _, err) = run(&[bad]);
        assert_eq!(code, Some(2), "{bad}: {err}");
        assert!(err.contains(bad), "{bad}: {err}");
        assert!(!err.contains("not a terminal"), "{bad}: {err}");
        // and what can be typed instead is right under it
        assert!(
            err.contains("--licenses") && err.contains("USAGE"),
            "{bad}: {err}"
        );
    }
    // beside a channel too
    let (code, _, err) = run(&["xqc", "--bogus"]);
    assert_eq!(code, Some(2), "{err}");
}

#[test]
fn help_and_version_answer_beside_a_channel() {
    let (code, out, _) = run(&["xqc", "--help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("USAGE"), "{out}");
    let (code, out, _) = run(&["xqc", "-V"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("heatsync-tui "), "{out}");
}

#[test]
fn the_demo_flag_is_not_an_unknown_option() {
    let (code, _, err) = run(&["--mock"]);
    // no terminal here: it got as far as asking for one
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("not a terminal"), "{err}");
}

#[test]
fn help_after_a_command_is_the_usage_and_runs_nothing() {
    for cmd in [
        "update", "search", "log", "login", "logout", "lang", "top", "status", "probe",
    ] {
        for flag in ["--help", "-h"] {
            let (code, out, err) = run(&[cmd, flag]);
            assert_eq!(code, Some(0), "{cmd} {flag}: {err}");
            assert!(out.contains("USAGE"), "{cmd} {flag}: {out} {err}");
        }
    }
}

#[test]
fn licenses_prints_the_notices_file_and_is_in_the_usage() {
    let file = include_str!("../THIRD-PARTY-NOTICES.txt");
    // alone, beside a channel, and as a command's flag nobody else owns
    for args in [&["--licenses"][..], &["xqc", "--licenses"]] {
        let (code, out, err) = run(args);
        assert_eq!(code, Some(0), "{args:?}: {err}");
        assert!(out == file, "{args:?}: not the notices file");
    }
    let (_, usage, _) = run(&["--help"]);
    assert!(usage.contains("--licenses"), "{usage}");
}

/// `heatsync-tui --licenses | head -1`: the reader goes away long before 240KB are written. that is a
/// normal end (exit 0, nothing on stderr), not a panic about a broken pipe.
#[test]
fn licenses_ends_quietly_when_the_reader_stops_early() {
    use std::io::{BufRead, BufReader};
    let home = std::env::temp_dir().join(format!("hs-lic-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    for args in [&["--licenses"][..], &["xqc", "--licenses"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_heatsync-tui"))
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut first = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut first)
            .unwrap();
        assert!(first.starts_with("third-party notices"), "{first}");
        // the reader (and its end of the pipe) is dropped here, with most of the file still unwritten
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("panicked"), "{args:?}: {err}");
        assert!(out.status.success(), "{args:?}: {:?} {err}", out.status);
        assert!(err.is_empty(), "{args:?}: {err}");
    }
}
