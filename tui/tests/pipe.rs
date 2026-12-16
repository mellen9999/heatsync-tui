//! a command that only prints ends quietly when what reads its output is gone (`| head`), as other
//! unix tools do: no panic about a broken pipe.
#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

#[test]
fn a_printing_command_whose_reader_is_gone_ends_without_a_panic() {
    let home = std::env::temp_dir().join(format!("hs-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    for args in [&["--help"][..], &["lang"][..], &["--version"][..]] {
        // the read end is closed before the program starts: its first line meets a broken pipe
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = Command::new(env!("CARGO_BIN_EXE_heatsync-tui"))
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("panicked"), "{args:?}: {err}");
        assert_eq!(
            out.status.signal(),
            Some(libc::SIGPIPE),
            "{args:?}: {:?}",
            out.status
        );
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// the same commands, their output going somewhere that is full (`> /dev/full`): a one line error
/// and exit 1, never a panic.
#[test]
#[cfg(target_os = "linux")]
fn a_printing_command_whose_output_is_full_says_so_without_a_panic() {
    let home = std::env::temp_dir().join(format!("hs-full-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    for args in [
        &["--help"][..],
        &["lang"][..],
        &["--version"][..],
        &["status"][..],
    ] {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_heatsync-tui"))
            .args(args)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .stdin(Stdio::null())
            .stdout(full)
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("panicked"), "{args:?}: {err}");
        assert!(err.contains("write error"), "{args:?}: {err}");
        assert_eq!(out.status.code(), Some(1), "{args:?}: {err}");
    }
    let _ = std::fs::remove_dir_all(&home);
}
