use super::*;
#[cfg(unix)]
use std::io::{Read, Write};

#[test]
fn where_the_program_sits_says_what_installed_it() {
    let k = |p| kind_of(p, None);
    // a package manager's own places
    assert_eq!(k("/usr/bin/heatsync-tui"), Kind::System, "the aur");
    assert_eq!(k("/usr/lib/heatsync-tui/heatsync-tui"), Kind::System);
    assert_eq!(
        k("/nix/store/abc-heatsync-tui/bin/heatsync-tui"),
        Kind::System
    );
    assert_eq!(
        k("/opt/homebrew/Cellar/heatsync-tui/0.19.0/bin/heatsync-tui"),
        Kind::Brew
    );
    assert_eq!(
        k("/usr/local/Cellar/heatsync-tui/0.19.0/bin/heatsync-tui"),
        Kind::Brew,
        "intel brew: /usr/local is no system path"
    );
    assert_eq!(
        k("/home/linuxbrew/.linuxbrew/Cellar/heatsync-tui/0.19.0/bin/heatsync-tui"),
        Kind::Brew
    );
    assert_eq!(
        k(r"\\?\C:\Users\u\scoop\apps\heatsync-tui\current\heatsync-tui.exe"),
        Kind::Scoop
    );
    assert_eq!(
        k(r"C:\Users\u\AppData\Local\Microsoft\WinGet\Packages\HeatSync.TUI_x\heatsync-tui.exe"),
        Kind::Winget
    );
    assert_eq!(k("/home/u/.cargo/bin/heatsync-tui"), Kind::Cargo);
    assert_eq!(k(r"C:\Users\u\.cargo\bin\heatsync-tui.exe"), Kind::Cargo);
    assert_eq!(
        kind_of("/opt/rust/bin/heatsync-tui", Some("/opt/rust/")),
        Kind::Cargo,
        "$CARGO_HOME"
    );
    assert_eq!(
        k("/home/u/src/heatsync-tui/target/release/heatsync-tui"),
        Kind::Source
    );
    assert_eq!(
        k(r"C:\src\heatsync-tui\target\debug\heatsync-tui.exe"),
        Kind::Source
    );
    // everything else is a downloaded file, the README's first way
    assert_eq!(k("/home/u/.local/bin/heatsync-tui"), Kind::Downloaded);
    assert_eq!(k("/usr/local/bin/heatsync-tui"), Kind::Downloaded);
    assert_eq!(
        k("/usrx/bin/heatsync-tui"),
        Kind::Downloaded,
        "a prefix is a folder"
    );
    assert_eq!(
        k(r"C:\Users\u\Downloads\heatsync-tui.exe"),
        Kind::Downloaded
    );
    assert_eq!(
        kind_of("/bin/heatsync-tui", Some("")),
        Kind::Downloaded,
        "an empty $CARGO_HOME is no folder"
    );
    // only a downloaded copy is the program's to change
    assert_eq!(Kind::Downloaded.command(), None);
    for kind in [
        Kind::Source,
        Kind::System,
        Kind::Brew,
        Kind::Scoop,
        Kind::Winget,
        Kind::Cargo,
    ] {
        assert!(kind.command().is_some(), "{kind:?} says how it updates");
    }
}

#[test]
fn versions_compare_number_by_number_and_a_bent_one_is_never_newer() {
    assert!(newer("0.19.1", "0.19.0"));
    assert!(newer("0.20.0", "0.19.9"));
    assert!(newer("0.10.0", "0.9.0"), "numbers, not letters");
    assert!(newer("1.0.0", "0.99.99"));
    assert!(newer("0.19.0.1", "0.19.0"));
    assert!(!newer("0.19.0", "0.19.0"));
    assert!(!newer("0.19", "0.19.0"), "a missing part is a 0");
    assert!(!newer("0.18.9", "0.19.0"));
    for bent in [
        "",
        "v0.20.0",
        "0.20.0-rc1",
        "1..2",
        ".1.2",
        "1.2.",
        "99999999999999999999999.0",
        "0.20.0 ",
        "0.20.0\x1b[2J",
    ] {
        assert!(!newer(bent, "0.19.0"), "{bent:?}");
    }
}

#[test]
fn the_sites_answer_is_one_plain_version_or_nothing() {
    assert_eq!(
        read_answer(r#"{"version":"0.19.1"}"#).as_deref(),
        Some("0.19.1")
    );
    assert_eq!(
        read_answer(r#"{"version":"0.19.1","at":1}"#).as_deref(),
        Some("0.19.1"),
        "more fields are fine"
    );
    for bad in [
        "",
        "0.19.1",
        r#""0.19.1""#,
        r#"{"version":1}"#,
        r#"{"version":"v0.19.1"}"#,
        r#"{"version":"0.19.1\u001b[2J"}"#,
        r#"{"version":"1"}"#,
        r#"{"latest":"0.19.1"}"#,
        "<html>404</html>",
    ] {
        assert_eq!(read_answer(bad), None, "{bad:?}");
    }
    let long = format!(r#"{{"version":"{}"}}"#, "1.".repeat(20) + "1");
    assert_eq!(read_answer(&long), None, "no version is that long");
}

#[test]
fn the_days_ask_is_kept_and_a_fresh_one_is_not_repeated() {
    let s = Seen {
        checked: 1_000_000,
        latest: Some("0.19.1".into()),
    };
    assert_eq!(Seen::parse(&s.text()), s);
    let none = Seen {
        checked: 5,
        latest: None,
    };
    assert_eq!(Seen::parse(&none.text()), none);
    // a hand-bent file reads as no answer, never as a footer full of junk
    assert_eq!(
        Seen::parse("checked=x\nlatest=\x1b[31mhi\nother=1\n"),
        Seen::default()
    );
    assert!(s.fresh(1_000_000 + 60));
    assert!(!s.fresh(1_000_000 + EVERY_SECS), "a day on, it asks again");
    assert!(
        s.fresh(10),
        "a clock that went back does not ask every start"
    );
    assert!(!Seen::default().fresh(10), "never asked: asks");
}

#[test]
fn the_release_lists_the_file_by_its_exact_name() {
    let a = "a".repeat(64);
    let b = "B".repeat(64);
    let sums = format!(
        "{a}  heatsync-tui-x86_64-linux-musl\n{b} *heatsync-tui-x86_64-linux\nshort  heatsync-tui-aarch64-linux\n"
    );
    assert_eq!(sum_for(&sums, "heatsync-tui-x86_64-linux-musl"), Some(a));
    assert_eq!(
        sum_for(&sums, "heatsync-tui-x86_64-linux"),
        Some("b".repeat(64)),
        "binary-mode star, upper case"
    );
    assert_eq!(
        sum_for(&sums, "heatsync-tui-aarch64-linux"),
        None,
        "not a sha256"
    );
    assert_eq!(sum_for(&sums, "heatsync-tui-aarch64-macos"), None);
}

#[test]
fn this_machines_file_is_one_the_release_builds() {
    let Ok(yml) = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows/release.yml"),
    ) else {
        return; // the published crate carries no workflows
    };
    // whole lines: a windows checkout ends them in \r\n
    let built = |a: &str| yml.lines().any(|l| l.trim() == format!("asset: {a}"));
    if let Some(a) = asset() {
        assert!(built(a), "{a}");
    }
    for a in [
        "heatsync-tui-x86_64-linux",
        "heatsync-tui-x86_64-linux-musl",
        "heatsync-tui-aarch64-linux",
        "heatsync-tui-aarch64-macos",
        "heatsync-tui-x86_64-windows.exe",
    ] {
        assert!(built(a), "{a}");
    }
}

#[test]
fn the_footer_word_is_there_only_when_a_newer_version_is() {
    assert_eq!(Note::default().newer(), None);
    assert!(Note::default().on, "on unless the config says off");
    assert_eq!(Note::with("9.9.9").newer(), Some("9.9.9"));
    let mut n = Note::default();
    assert!(!n.pump(), "nothing asked, nothing to say");
}

/// a server on this machine: `path → body`, 404 for the rest.
#[cfg(unix)]
fn serve(files: Vec<(String, Vec<u8>)>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut req = [0u8; 4096];
            let n = s.read(&mut req).unwrap_or(0);
            let req = String::from_utf8_lossy(&req[..n]);
            let path = req.split_whitespace().nth(1).unwrap_or("");
            let hit = files.iter().find(|(p, _)| p == path);
            let (status, body) = match hit {
                Some((_, b)) => ("200 OK", b.as_slice()),
                None => ("404 Not Found", &b"no"[..]),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(body);
        }
    });
    base
}

#[cfg(unix)]
fn sha(b: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, b).as_ref())
}

/// a folder holding a program that says `old`, for one test.
fn bin(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hs-update-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let exe = d.join("heatsync-tui");
    std::fs::write(&exe, "old").unwrap();
    exe
}

#[cfg(unix)]
const FILE: &str = "heatsync-tui-test";

#[cfg(unix)]
fn release(script: &[u8], sums: &str) -> String {
    serve(vec![
        ("/v9.9.9/SHA256SUMS".into(), sums.as_bytes().to_vec()),
        (format!("/v9.9.9/{FILE}"), script.to_vec()),
    ])
}

#[cfg(unix)]
fn says(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho 'heatsync-tui {version}'\n").into_bytes()
}

#[cfg(unix)]
#[test]
fn an_update_lands_only_when_it_matches_the_release_and_says_its_version() {
    let leftover = |exe: &Path| temp_beside(exe).exists();

    // the real thing: checked, run, swapped in
    let exe = bin("ok");
    let new = says("9.9.9");
    let base = release(&new, &format!("{}  {FILE}\n", sha(&new)));
    assert_eq!(replace(&exe, &base, "9.9.9", FILE), Ok(()));
    assert_eq!(std::fs::read(&exe).unwrap(), new);
    assert!(!leftover(&exe));

    // a file that is not the one the release lists: refused, the program untouched
    let exe = bin("tampered");
    let base = release(&new, &format!("{}  {FILE}\n", sha(b"something else")));
    let err = replace(&exe, &base, "9.9.9", FILE).unwrap_err();
    assert!(err.contains("SHA256SUMS"), "{err}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    assert!(!leftover(&exe));

    // a file that matches but says it is another version: refused
    let exe = bin("wrong-version");
    let other = says("9.9.8");
    let base = release(&other, &format!("{}  {FILE}\n", sha(&other)));
    let err = replace(&exe, &base, "9.9.9", FILE).unwrap_err();
    assert!(err.contains("9.9.8"), "{err}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    assert!(!leftover(&exe));

    // the release lists no file for this machine: nothing fetched
    let exe = bin("unlisted");
    let base = release(&new, &format!("{}  heatsync-tui-other\n", sha(&new)));
    let err = replace(&exe, &base, "9.9.9", FILE).unwrap_err();
    assert!(err.contains(FILE), "{err}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");

    // no such release
    let exe = bin("missing");
    let err = replace(&exe, &base, "9.9.7", FILE).unwrap_err();
    assert!(err.contains("can't fetch"), "{err}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");

    for n in ["ok", "tampered", "wrong-version", "unlisted", "missing"] {
        let _ = std::fs::remove_dir_all(bin(n).parent().unwrap());
    }
}

#[test]
fn the_swap_leaves_the_new_file_in_place_and_nothing_beside_it() {
    let exe = bin("swap");
    let new = temp_beside(&exe);
    std::fs::write(&new, "new").unwrap();
    assert_eq!(swap(&exe, &new), Ok(()));
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    assert!(!new.exists());
    let dir = exe.parent().unwrap();
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let left = if cfg!(windows) { 2 } else { 1 };
    assert_eq!(names.len(), left, "{names:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_download_checking_its_version_sweeps_nothing_and_so_never_itself() {
    let exe = bin("sweep");
    let new = temp_beside(&exe);
    let old = old_beside(&exe);
    std::fs::write(&new, "new").unwrap();
    std::fs::write(&old, "old").unwrap();
    sweep_beside(&new);
    assert!(new.exists(), "the download's own run left it in place");
    assert!(old.exists());
    sweep_beside(&exe);
    assert!(
        !new.exists(),
        "a download a kill cut short is gone at the next start"
    );
    assert!(!old.exists());
    assert!(exe.exists());
    let _ = std::fs::remove_dir_all(exe.parent().unwrap());
}
