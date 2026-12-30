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
    // a package file is fetched and checked by the program, never handed to a shell as a fetch line
    for kind in [Kind::Deb, Kind::Rpm, Kind::Apk] {
        assert_eq!(kind.command(), None, "{kind:?}");
    }
}

/// a tree like the one dpkg or rpm leaves: `<root>/bin/heatsync-tui` and the package's marker.
#[cfg(unix)]
fn package_tree(name: &str, marker: Option<&[u8]>) -> PathBuf {
    let root = std::env::temp_dir().join(format!("hst-pkg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/heatsync-tui"), b"x").unwrap();
    if let Some(m) = marker {
        std::fs::create_dir_all(root.join("share/heatsync-tui")).unwrap();
        std::fs::write(root.join("share/heatsync-tui/package"), m).unwrap();
    }
    root
}

#[cfg(unix)]
#[test]
fn a_copy_a_deb_rpm_or_apk_installed_is_told_from_the_aur_and_a_downloaded_one() {
    for (word, kind) in [("deb", Kind::Deb), ("rpm", Kind::Rpm), ("apk", Kind::Apk)] {
        let root = package_tree(word, Some(format!("{word}\n").as_bytes()));
        assert_eq!(package_kind(&root.join("bin/heatsync-tui")), Some(kind));
        let _ = std::fs::remove_dir_all(root);
    }
    // no marker (the aur, nix, a copy someone put in /usr/bin), or one that is not ours: still just System
    let none = package_tree("none", None);
    assert_eq!(package_kind(&none.join("bin/heatsync-tui")), None);
    let _ = std::fs::remove_dir_all(none);
    for junk in [&b"zip\n"[..], b"", &[b'a'; 4096]] {
        let root = package_tree("junk", Some(junk));
        assert_eq!(package_kind(&root.join("bin/heatsync-tui")), None);
        let _ = std::fs::remove_dir_all(root);
    }
    assert_eq!(package_kind(Path::new("heatsync-tui")), None);
}

#[test]
fn a_package_file_is_installed_only_from_the_checked_local_copy() {
    let os = "ID=fedora\n";
    let path = "/tmp/heatsync-tui-update-1-2/heatsync-tui-x86_64.deb";
    for kind in [Kind::Deb, Kind::Rpm, Kind::Apk] {
        let cmd = kind.install_command(os, path).unwrap();
        assert!(
            cmd.starts_with("sudo "),
            "{kind:?}: installing is root's: {cmd}"
        );
        assert!(cmd.ends_with(&format!("'{path}'")), "{kind:?}: {cmd}");
        assert!(
            !cmd.contains("curl"),
            "{kind:?} never fetches as root's line: {cmd}"
        );
        assert!(!cmd.contains("http"), "{kind:?}: {cmd}");
        assert!(kind.is_package_file());
    }
    assert!(Kind::Deb
        .install_command(os, path)
        .unwrap()
        .contains("apt install '"));
    assert!(Kind::Apk
        .install_command(os, path)
        .unwrap()
        .contains("apk add --allow-untrusted '"));
    // a quote in the path cannot end the word early
    let odd = Kind::Deb.install_command(os, "/a'b c/x.deb").unwrap();
    assert_eq!(odd, "sudo apt install '/a'\\''b c/x.deb'");
    // no other kind installs a package file
    for kind in [Kind::System, Kind::Brew, Kind::Source, Kind::Downloaded] {
        assert!(!kind.is_package_file(), "{kind:?}");
        assert_eq!(kind.install_command(os, path), None, "{kind:?}");
    }
    // the aur copy keeps its own command
    assert_eq!(
        Kind::System.command().as_deref(),
        Some("paru -Syu heatsync-tui")
    );
}

#[test]
fn an_rpm_installs_with_the_tool_its_distro_has_and_never_with_a_bare_rpm_u() {
    let f = "'/x/heatsync-tui-x86_64.rpm'";
    for os in [
        "NAME=\"Fedora Linux\"\nID=fedora\n",
        "ID=\"rhel\"\nID_LIKE=\"fedora\"\n",
        "",
    ] {
        assert_eq!(rpm_install(os, f), format!("sudo dnf install {f}"), "{os}");
    }
    for os in [
        "NAME=\"openSUSE Leap\"\nID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"\n",
        "ID=\"sles\"\nID_LIKE=\"suse\"\n",
        "ID=opensuse-tumbleweed\n",
    ] {
        assert_eq!(
            rpm_install(os, f),
            format!("sudo zypper install --allow-unsigned-rpm {f}"),
            "{os}"
        );
    }
}

#[test]
fn only_a_copy_nothing_else_tells_asks_for_the_newest_version() {
    for kind in [Kind::Downloaded, Kind::Deb, Kind::Rpm, Kind::Apk] {
        assert!(asks(kind), "{kind:?}");
    }
    for kind in [
        Kind::System,
        Kind::Source,
        Kind::Brew,
        Kind::Scoop,
        Kind::Winget,
        Kind::Cargo,
    ] {
        assert!(!asks(kind), "{kind:?}: its manager tells it");
    }
}

/// the file names the app sends a package user to are the ones packaging/pkg.sh builds.
#[test]
fn the_package_files_the_app_names_are_the_ones_pkg_sh_builds() {
    let Ok(sh) = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/pkg.sh"),
    ) else {
        return; // the published crate carries no packaging
    };
    let built = |f: &str| {
        sh.lines()
            .any(|l| l.trim_start().starts_with("build ") && l.ends_with(f))
    };
    // the app names `heatsync-tui-<uname -m>.<ext>`
    for arch in ["x86_64", "aarch64"] {
        assert!(built(&format!("heatsync-tui-{arch}.deb")), "{arch} deb");
        assert!(built(&format!("heatsync-tui-{arch}.rpm")), "{arch} rpm");
    }
    assert!(built("heatsync-tui-x86_64.apk"));
    assert!(
        package_file("deb").starts_with("heatsync-tui-") && package_file("deb").ends_with(".deb")
    );
    let mark = |kind: &str| sh.contains(&format!("build {kind} "));
    assert!(
        mark("deb") && mark("rpm") && mark("apk"),
        "the marker word is the format's name"
    );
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

/// a release key for one test run: what signs, and the public half the updater is told to trust
#[cfg(unix)]
struct Key(ring::signature::Ed25519KeyPair);

#[cfg(unix)]
impl Key {
    fn new() -> Key {
        let rng = ring::rand::SystemRandom::new();
        let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        Key(ring::signature::Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap())
    }
    fn public(&self) -> [u8; 32] {
        use ring::signature::KeyPair;
        self.0.public_key().as_ref().try_into().unwrap()
    }
    fn sign(&self, version: &str, sums: &str) -> Vec<u8> {
        self.0
            .sign(&signed_message(version, sums.as_bytes()))
            .as_ref()
            .to_vec()
    }
}

/// release 9.9.9 as github serves it: the list, its signature (none when `sig` is None), the file
#[cfg(unix)]
fn release_with(script: &[u8], sums: &str, sig: Option<Vec<u8>>) -> String {
    let mut files = vec![
        ("/v9.9.9/SHA256SUMS".into(), sums.as_bytes().to_vec()),
        (format!("/v9.9.9/{FILE}"), script.to_vec()),
    ];
    if let Some(sig) = sig {
        files.push(("/v9.9.9/SHA256SUMS.sig".into(), sig));
    }
    serve(files)
}

#[cfg(unix)]
fn says(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho 'heatsync-tui {version}'\n").into_bytes()
}

#[cfg(unix)]
#[test]
fn an_update_lands_only_when_it_matches_the_release_and_says_its_version() {
    let leftover = |exe: &Path| temp_beside(exe).exists();

    let key = Key::new();
    let keys = [key.public()];
    // release 9.9.9 with this list of sums, signed the way packaging/sign.sh signs
    let release =
        |script: &[u8], sums: &str| release_with(script, sums, Some(key.sign("9.9.9", sums)));
    let replace = |exe: &Path, base: &str, version: &str, asset: &str| {
        replace_signed(&keys, exe, base, version, asset)
    };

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

/// github's word that a file is part of the release is not enough: the list of sums has to carry the
/// release key's signature for that very version, or nothing is fetched and the program stays as it was
#[cfg(unix)]
#[test]
fn an_update_is_refused_unless_the_release_key_signed_this_versions_list() {
    let key = Key::new();
    let keys = [key.public()];
    let new = says("9.9.9");
    let sums = format!("{}  {FILE}\n", sha(&new));
    let refused = |name: &str, base: &str, why: &str| {
        let exe = bin(name);
        let err = replace_signed(&keys, &exe, base, "9.9.9", FILE).unwrap_err();
        assert!(err.contains(why), "{name}: {err}");
        assert_eq!(std::fs::read(&exe).unwrap(), b"old", "{name}");
        assert!(!temp_beside(&exe).exists(), "{name}");
        let _ = std::fs::remove_dir_all(exe.parent().unwrap());
    };

    // a release nobody signed (or not yet)
    refused(
        "unsigned",
        &release_with(&new, &sums, None),
        "no signature yet",
    );
    // signed by a key that is not ours: someone who can put files on the page, and cannot sign
    let stranger = Key::new();
    refused(
        "stranger",
        &release_with(&new, &sums, Some(stranger.sign("9.9.9", &sums))),
        "not signed with the heatsync release key",
    );
    // their file, their list, and the real signature of the list it replaced
    let theirs = says("9.9.9 ");
    let their_sums = format!("{}  {FILE}\n", sha(&theirs));
    refused(
        "swapped-list",
        &release_with(&theirs, &their_sums, Some(key.sign("9.9.9", &sums))),
        "not signed with the heatsync release key",
    );
    // an older release's list and signature, served again as this one
    refused(
        "replayed",
        &release_with(&new, &sums, Some(key.sign("9.9.8", &sums))),
        "not signed with the heatsync release key",
    );
    // a signature cut short, and one with junk after it
    let good = key.sign("9.9.9", &sums);
    refused(
        "short",
        &release_with(&new, &sums, Some(good[..63].to_vec())),
        "not signed with the heatsync release key",
    );
    let mut long = good.clone();
    long.push(0);
    refused(
        "long",
        &release_with(&new, &sums, Some(long)),
        "not signed with the heatsync release key",
    );

    // and a second trusted key (the spare) signs a release as well as the first
    let spare = Key::new();
    let exe = bin("spare");
    let base = release_with(&new, &sums, Some(spare.sign("9.9.9", &sums)));
    assert_eq!(
        replace_signed(&[key.public(), spare.public()], &exe, &base, "9.9.9", FILE),
        Ok(())
    );
    assert_eq!(std::fs::read(&exe).unwrap(), new);
    let _ = std::fs::remove_dir_all(exe.parent().unwrap());
}

/// a package file as the release serves it: the bytes are no program, only bytes the sums name
#[cfg(unix)]
#[test]
fn a_package_is_handed_on_only_when_the_signed_list_names_exactly_those_bytes() {
    let key = Key::new();
    let keys = [key.public()];
    let pkg = b"pretend this is a package".to_vec();
    let sums = format!("{}  {FILE}\n", sha(&pkg));
    let signed = |sums: &str| Some(key.sign("9.9.9", sums));

    // the real thing: it lands in a folder only this user can enter, byte for byte
    let base = release_with(&pkg, &sums, signed(&sums));
    let at = fetch_package(&keys, &base, "9.9.9", FILE).unwrap();
    assert_eq!(std::fs::read(&at).unwrap(), pkg);
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = at.parent().unwrap();
        assert_eq!(
            std::fs::metadata(dir).unwrap().permissions().mode() & 0o777,
            0o700,
            "{dir:?}"
        );
    }
    let _ = std::fs::remove_dir_all(at.parent().unwrap());

    // a file swapped on the release page: its sum is not the list's. refused, and nothing left behind
    let evil = b"pretend this is something else".to_vec();
    let base = release_with(&evil, &sums, signed(&sums));
    let err = fetch_package(&keys, &base, "9.9.9", FILE).unwrap_err();
    assert!(
        err.contains("doesn't match the release's SHA256SUMS"),
        "{err}"
    );
    assert!(no_folder_left(), "a refused file is deleted");

    // their file with their own list, and a signature made by a key that is not ours
    let stranger = Key::new();
    let their_sums = format!("{}  {FILE}\n", sha(&evil));
    let base = release_with(
        &evil,
        &their_sums,
        Some(stranger.sign("9.9.9", &their_sums)),
    );
    let err = fetch_package(&keys, &base, "9.9.9", FILE).unwrap_err();
    assert!(
        err.contains("not signed with the heatsync release key"),
        "{err}"
    );

    // their file with their list and the real signature of the list it replaced
    let base = release_with(&evil, &their_sums, signed(&sums));
    let err = fetch_package(&keys, &base, "9.9.9", FILE).unwrap_err();
    assert!(
        err.contains("not signed with the heatsync release key"),
        "{err}"
    );

    // no signature at all (not published yet, or stripped)
    let base = release_with(&pkg, &sums, None);
    let err = fetch_package(&keys, &base, "9.9.9", FILE).unwrap_err();
    assert!(err.contains("no signature yet"), "{err}");

    // a signed list that does not name the package
    let other = format!("{}  heatsync-tui-other\n", sha(&pkg));
    let base = release_with(&pkg, &other, signed(&other));
    let err = fetch_package(&keys, &base, "9.9.9", FILE).unwrap_err();
    assert!(err.contains(FILE), "{err}");
    assert!(no_folder_left());
}

/// no download folder of this process is still in the temp dir
#[cfg(unix)]
fn no_folder_left() -> bool {
    let mine = format!("heatsync-tui-update-{}-", std::process::id());
    !std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(&mine))
}

/// the bytes a signature covers, spelled out: packaging/sign.sh builds the same with printf and sha256sum
#[test]
fn the_signed_message_is_the_header_the_version_and_the_lists_sum() {
    assert_eq!(
        String::from_utf8(signed_message("9.9.9", b"abc")).unwrap(),
        "heatsync-tui update v1\n9.9.9\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n"
    );
    assert!(
        !signed_by(&KEYS, "9.9.9\n", b"abc", &[0; 64]),
        "a version with a newline in it is never signed"
    );
    assert!(!signed_by(&KEYS, "9.9.9", b"abc", &[0; 64]));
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

/// run by packaging/sign.sh before it uploads: the signature openssl made on the release machine is
/// one this build's own check takes, with the keys it ships. HS_SIGNED is a folder holding VERSION,
/// SHA256SUMS and SHA256SUMS.sig
#[test]
#[ignore = "run by packaging/sign.sh, which sets HS_SIGNED"]
fn a_signature_made_by_the_release_script_is_one_this_build_takes() {
    let dir =
        std::path::PathBuf::from(std::env::var_os("HS_SIGNED").expect("HS_SIGNED is not set"));
    let read = |f: &str| std::fs::read(dir.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
    let version = String::from_utf8(read("VERSION")).unwrap();
    let (sums, sig) = (read("SHA256SUMS"), read("SHA256SUMS.sig"));
    assert!(
        signed_by(&KEYS, &version, &sums, &sig),
        "the shipped keys refuse it"
    );
    assert!(
        !signed_by(&KEYS, "0.0.0", &sums, &sig),
        "it is this version's alone"
    );
    assert!(
        !signed_by(&KEYS, &version, b"another list", &sig),
        "and this list's alone"
    );
}

/// a file another process still holds open for writing is "text file busy" to exec for a moment (a
/// child forked by another thread keeps the handle until it execs): the check waits it out instead of
/// calling the download broken
#[cfg(target_os = "linux")]
#[test]
fn a_download_still_held_open_for_writing_is_run_once_it_lets_go() {
    let exe = bin("busy");
    let new = exe.parent().unwrap().join("fresh");
    std::fs::write(&new, says("9.9.9")).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let held = std::fs::OpenOptions::new().append(true).open(&new).unwrap();
    assert!(
        std::process::Command::new(&new)
            .output()
            .is_err_and(|e| text_busy(&e)),
        "the file is busy while held"
    );
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(held);
    });
    assert_eq!(runs_as(&new, "9.9.9"), Ok(()));
    release.join().unwrap();
    // a file that is not busy but broken is still refused at once
    std::fs::write(&new, "not a program").unwrap();
    assert!(runs_as(&new, "9.9.9").is_err());
    let _ = std::fs::remove_dir_all(exe.parent().unwrap());
}

// a program left running for days learns of a new version without a restart
#[test]
fn a_long_run_asks_again_every_few_hours_and_keeps_what_it_knew_when_an_ask_fails() {
    fn said(_: Duration) -> Option<String> {
        Some("999.0.0".to_owned())
    }
    fn nothing(_: Duration) -> Option<String> {
        None
    }
    let t0 = Instant::now();
    let wait = |n: &mut Note| {
        for _ in 0..200 {
            if n.pump() || n.rx.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // not due yet: no ask
    let mut n = Note {
        next: Some(t0 + AGAIN),
        ..Note::default()
    };
    n.again_with(t0 + Duration::from_secs(60), said);
    assert!(n.rx.is_none());
    // due: one ask, and the footer learns of the version
    n.again_with(t0 + AGAIN, said);
    assert!(n.rx.is_some(), "asked");
    n.again_with(t0 + AGAIN, nothing);
    assert!(
        n.next == Some(t0 + AGAIN + AGAIN),
        "the next one is six hours on"
    );
    wait(&mut n);
    assert_eq!(n.newer(), Some("999.0.0"));
    // six hours on the ask fails: the footer still says what it did
    n.again_with(t0 + AGAIN + AGAIN, nothing);
    wait(&mut n);
    assert_eq!(n.newer(), Some("999.0.0"), "a failed ask keeps the word");
    // the setting off: the clock moves on and nothing is asked
    n.on = false;
    n.again_with(t0 + AGAIN * 3, said);
    assert!(n.rx.is_none());
    assert!(n.next == Some(t0 + AGAIN * 4));
    // a copy that is never asked (a package manager's own) has no clock
    let mut p = Note::default();
    p.again_with(t0 + AGAIN * 9, said);
    assert!(p.rx.is_none() && p.next.is_none());
}
