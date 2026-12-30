//! a downloaded copy keeps itself current. once a day at most it asks heatsync.org for the newest
//! version (`/api/tui/latest`, nothing about you is sent) and the footer says when one is out;
//! `heatsync-tui update` fetches that release's file for this machine, checks that the release's
//! SHA256SUMS is signed with the release key (`KEYS`), the file against that list and the version it
//! says it is, then swaps it in. a copy a package manager
//! installed (aur, brew, scoop, winget, cargo) never asks: its manager updates it, and `update` says how.
//! the .deb, .rpm and .apk from the release page are the exception: they have no repository to update
//! from, so they ask like a downloaded copy, and `update` fetches the newest file itself, checks it the
//! same way (the signed SHA256SUMS), and only then prints the one command that installs that checked
//! file. a file that fails any check is deleted and nothing is printed to install.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use heatsync_core::i18n::trf;

/// where the release files live; `HEATSYNC_RELEASES` points a test at a local server instead.
const RELEASES: &str = "https://github.com/mellen9999/heatsync-tui/releases/download";
/// a day between asks: a new release is news for a day, not a minute.
const EVERY_SECS: u64 = 24 * 3600;
/// the answer is `{"version":"x.y.z"}`: anything longer is not it.
const MAX_ANSWER: u64 = 256;
/// SHA256SUMS lists a handful of files.
const MAX_SUMS: u64 = 64 * 1024;
/// the biggest release file is ~15MB; four times that is no build of ours.
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// an ed25519 signature is 64 bytes.
const MAX_SIG: u64 = 256;

/// the keys a release has to be signed with (ed25519 public keys): the release key, and a spare kept
/// offline, so a lost or leaked key is replaced by a release the spare signed and no installed copy is
/// stranded. the desktop app trusts the same two (heatsync-chat `src/net/update.rs`).
const KEYS: [[u8; 32]; 2] = [
    [
        0xae, 0x71, 0x6b, 0x0a, 0x24, 0x99, 0x5a, 0x7d, 0x7c, 0xf7, 0x4f, 0x62, 0x46, 0x37, 0x6a,
        0xf9, 0x22, 0xa1, 0x68, 0x92, 0x96, 0x14, 0x32, 0x8b, 0xc3, 0x99, 0xa6, 0x64, 0x97, 0x14,
        0x43, 0xe7,
    ],
    [
        0x10, 0x6f, 0xd7, 0x64, 0x59, 0x70, 0x6e, 0x9b, 0x3d, 0xc4, 0xfa, 0x4a, 0xfc, 0x4b, 0x22,
        0x90, 0xe2, 0x8e, 0x8b, 0xaa, 0x00, 0x0f, 0x56, 0x00, 0x73, 0x1c, 0xfc, 0x7e, 0x8e, 0x17,
        0xbf, 0x30,
    ],
];
/// what a signature covers: this line, the version, then the sha256 of the release's SHA256SUMS in hex,
/// a line each. `packaging/sign.sh` writes the same bytes.
const DOMAIN: &str = "heatsync-tui update v1\n";

fn signed_message(version: &str, sums: &[u8]) -> Vec<u8> {
    let sum = hex(ring::digest::digest(&ring::digest::SHA256, sums).as_ref());
    format!("{DOMAIN}{version}\n{sum}\n").into_bytes()
}

/// is `sig` the signature of one of `keys` over exactly this version's SHA256SUMS. the version is part
/// of what is signed, so an old release's signed list cannot be served again as a newer one.
fn signed_by(keys: &[[u8; 32]], version: &str, sums: &[u8], sig: &[u8]) -> bool {
    // a newline in it would let one message read as another
    if version.contains('\n') {
        return false;
    }
    let msg = signed_message(version, sums);
    keys.iter().any(|k| {
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, k)
            .verify(&msg, sig)
            .is_ok()
    })
}

/// how this copy got here, from where it sits.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Kind {
    /// a file someone downloaded (the README's first way): it updates itself
    Downloaded,
    /// built here from the source (`target/release`, `target/debug`)
    Source,
    /// the system's package manager (`/usr/bin`, nix): the aur on arch
    System,
    /// a .deb, .rpm or .apk from the release page: in `/usr/bin` like `System`, but no repository
    /// updates it. the package says which it is (`/usr/share/heatsync-tui/package`)
    Deb,
    Rpm,
    Apk,
    Brew,
    Scoop,
    Winget,
    Cargo,
}

impl Kind {
    /// the command that updates a copy its manager owns. `None` for a downloaded copy.
    pub(crate) fn command(self) -> Option<String> {
        Some(match self {
            Kind::Downloaded => return None,
            Kind::Source => "git pull && cargo build --release".into(),
            Kind::System => "paru -Syu heatsync-tui".into(),
            Kind::Brew => "brew upgrade heatsync-tui".into(),
            Kind::Scoop => "scoop update heatsync-tui".into(),
            Kind::Winget => "winget upgrade HeatSync.TUI".into(),
            Kind::Cargo => "cargo install heatsync-tui".into(),
            // a package file updates through `run_package`: it fetches and checks the file first
            Kind::Deb | Kind::Rpm | Kind::Apk => return None,
        })
    }

    /// the command that installs the checked package file at `path`, or `None` for a kind that is no
    /// package file. the file is unsigned (rpm and apk need to be told to take it), which is why
    /// `run_package` has already checked it against the release's signed list: these flags are only
    /// ever printed for a file that passed.
    pub(crate) fn install_command(self, os_release: &str, path: &str) -> Option<String> {
        let at = quote(path);
        match self {
            Kind::Deb => Some(format!("sudo apt install {at}")),
            Kind::Rpm => Some(rpm_install(os_release, &at)),
            Kind::Apk => Some(format!("sudo apk add --allow-untrusted {at}")),
            _ => None,
        }
    }

    /// a copy a package file installed, which only a newer package file updates.
    pub(crate) fn is_package_file(self) -> bool {
        matches!(self, Kind::Deb | Kind::Rpm | Kind::Apk)
    }
}

/// a copy that asks heatsync.org once a day whether a newer version is out: the ones no manager
/// tells (a downloaded file, a package file). every other manager says so itself.
pub(crate) fn asks(kind: Kind) -> bool {
    kind == Kind::Downloaded || kind.is_package_file()
}

/// how this distro installs a checked .rpm at `file` (already shell-quoted). `rpm -U` is no answer: a
/// current rpm refuses an unsigned file, and these are unsigned. dnf takes it as is, zypper asks for the
/// flag. `os_release` is `/etc/os-release`.
pub(crate) fn rpm_install(os_release: &str, file: &str) -> String {
    let suse = os_release.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        (l.starts_with("id=") || l.starts_with("id_like=")) && l.contains("suse")
    });
    if suse {
        format!("sudo zypper install --allow-unsigned-rpm {file}")
    } else {
        format!("sudo dnf install {file}")
    }
}

/// `s` as one word for a shell: single quotes, with any quote in it closed and escaped.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// the release's package file for this machine, named like its other files: `heatsync-tui-x86_64.deb`.
fn package_file(ext: &str) -> String {
    format!("heatsync-tui-{}.{ext}", std::env::consts::ARCH)
}

/// what the package says it is: the one word in `<prefix>/share/heatsync-tui/package` beside the
/// `bin` the program sits in. `None` for any other word or no file.
pub(crate) fn package_kind(exe: &Path) -> Option<Kind> {
    let share = exe.parent()?.parent()?.join("share/heatsync-tui/package");
    // a file this small is the marker; anything bigger is not ours
    let mut word = String::new();
    std::fs::File::open(share)
        .ok()?
        .take(16)
        .read_to_string(&mut word)
        .ok()?;
    match word.trim() {
        "deb" => Some(Kind::Deb),
        "rpm" => Some(Kind::Rpm),
        "apk" => Some(Kind::Apk),
        _ => None,
    }
}

/// what installed the program at `exe` (its real path, links followed). `cargo_home` is `$CARGO_HOME`.
pub(crate) fn kind_of(exe: &str, cargo_home: Option<&str>) -> Kind {
    let cargo_home = cargo_home.filter(|h| !h.trim().is_empty());
    let p = exe.replace('\\', "/").to_lowercase();
    let under = |dir: &str| {
        let d = dir.replace('\\', "/").to_lowercase();
        let d = d.trim_end_matches('/');
        !d.is_empty() && p.starts_with(&format!("{d}/"))
    };
    if p.contains("/target/release/") || p.contains("/target/debug/") {
        Kind::Source
    } else if p.contains("/cellar/") || under("/opt/homebrew") || under("/home/linuxbrew") {
        Kind::Brew
    } else if p.contains("/scoop/apps/") {
        Kind::Scoop
    } else if p.contains("/microsoft/winget/") {
        Kind::Winget
    } else if p.contains("/.cargo/bin/")
        || cargo_home.is_some_and(|h| under(&format!("{}/bin", h.trim_end_matches(['/', '\\']))))
    {
        Kind::Cargo
    } else if (under("/usr") && !under("/usr/local")) || under("/nix/store") {
        Kind::System
    } else {
        Kind::Downloaded
    }
}

/// this copy's kind.
pub(crate) fn this_kind() -> Kind {
    let Some(exe) = this_exe() else {
        return Kind::Downloaded;
    };
    let home = std::env::var("CARGO_HOME").ok();
    match kind_of(&exe.to_string_lossy(), home.as_deref()) {
        Kind::System => package_kind(&exe).unwrap_or(Kind::System),
        other => other,
    }
}

fn this_exe() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?;
    Some(std::fs::canonicalize(&p).unwrap_or(p))
}

/// the release file built for this machine, named as the release workflow names it.
pub(crate) fn asset() -> Option<&'static str> {
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "musl"
    )) {
        Some("heatsync-tui-x86_64-linux-musl")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("heatsync-tui-x86_64-linux")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("heatsync-tui-aarch64-linux")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("heatsync-tui-aarch64-macos")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("heatsync-tui-x86_64-windows.exe")
    } else {
        None
    }
}

/// a version as the site says it: dotted numbers only (`0.19.0`), at most 32 characters.
pub(crate) fn clean_version(s: &str) -> Option<&str> {
    let ok = !s.is_empty()
        && s.len() <= 32
        && s.split('.').count() >= 2
        && s.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    ok.then_some(s)
}

fn parts(v: &str) -> Option<Vec<u64>> {
    clean_version(v)?
        .split('.')
        .map(|p| p.parse().ok())
        .collect()
}

/// `latest` is a later version than `have`, number by number (0.9 < 0.10). anything that is not a
/// plain version is never newer.
pub(crate) fn newer(latest: &str, have: &str) -> bool {
    let (Some(l), Some(h)) = (parts(latest), parts(have)) else {
        return false;
    };
    let n = l.len().max(h.len());
    let at = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..n)
        .map(|i| at(&l, i).cmp(&at(&h, i)))
        .find(|o| o.is_ne())
        .is_some_and(|o| o.is_gt())
}

/// the version out of the site's answer, or `None` for anything that is not exactly one.
pub(crate) fn read_answer(body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    clean_version(v.get("version")?.as_str()?).map(str::to_owned)
}

/// what the last ask found, kept in `~/.config/heatsync/update`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) checked: u64,
    pub(crate) latest: Option<String>,
}

impl Seen {
    pub(crate) fn parse(text: &str) -> Seen {
        let mut s = Seen::default();
        for l in text.lines() {
            match l.split_once('=') {
                Some(("checked", v)) => s.checked = v.trim().parse().unwrap_or(0),
                Some(("latest", v)) => s.latest = clean_version(v.trim()).map(str::to_owned),
                _ => {}
            }
        }
        s
    }

    pub(crate) fn text(&self) -> String {
        let mut t = format!("checked={}\n", self.checked);
        if let Some(l) = &self.latest {
            t.push_str(&format!("latest={l}\n"));
        }
        t
    }

    /// asked within the last day (a clock that went back counts as asked, so it never spins).
    pub(crate) fn fresh(&self, now: u64) -> bool {
        self.checked > 0 && now.saturating_sub(self.checked) < EVERY_SECS
    }
}

fn seen_path() -> Option<PathBuf> {
    crate::config::dir().map(|d| d.join("update"))
}

fn load_seen() -> Seen {
    seen_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| Seen::parse(&t))
        .unwrap_or_default()
}

fn save_seen(s: &Seen) {
    if let Some(p) = seen_path() {
        let _ = crate::usagestore::write_atomic(&p, &s.text());
    }
}

/// where the files come from: `HEATSYNC_RELEASES` (plain http only to this machine, as `HEATSYNC_URL`)
/// or github.
fn releases() -> Result<String, String> {
    match std::env::var("HEATSYNC_RELEASES") {
        Ok(v) if !v.trim().is_empty() => crate::hsauth::clean_base(&v),
        _ => Ok(RELEASES.to_owned()),
    }
}

/// the newest version heatsync.org knows, or `None` for any failure (offline, a 404, a bent answer).
fn ask(wait: Duration) -> Option<String> {
    let base = crate::hsauth::base_url().ok()?;
    let mut resp = crate::http::agent()
        .get(&format!("{base}/api/tui/latest"))
        .config()
        .timeout_global(Some(wait))
        .build()
        .call()
        .ok()?;
    let body = resp
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .ok()?;
    read_answer(&body)
}

/// a program left running asks again this often: the footer learns of a new version without a restart.
const AGAIN: Duration = Duration::from_secs(6 * 3600);

/// the footer's word that a newer version is out: filled by the start's ask, and again every few hours of a long run.
pub(crate) struct Note {
    /// the `update_check` setting, kept so a save writes it back as it was
    pub(crate) on: bool,
    rx: Option<Receiver<Option<String>>>,
    newer: Option<String>,
    /// when the next ask of a long run is due; `None` for a copy that is never asked (a package manager's own).
    next: Option<Instant>,
}

impl Default for Note {
    fn default() -> Note {
        Note {
            on: true,
            rx: None,
            newer: None,
            next: None,
        }
    }
}

impl Note {
    /// start the day's ask, for a downloaded copy with the check on. a fresh answer from earlier
    /// today is used as it is, with no ask.
    pub(crate) fn start(on: bool) -> Note {
        let quiet = Note {
            on,
            ..Note::default()
        };
        if !on || !asks(this_kind()) || asset().is_none() {
            return quiet;
        }
        let seen = load_seen();
        let have = env!("CARGO_PKG_VERSION");
        let quiet = Note {
            next: Some(Instant::now() + AGAIN),
            ..quiet
        };
        if seen.fresh(crate::clock::now_secs()) {
            let newer = seen.latest.filter(|l| newer(l, have));
            return Note { newer, ..quiet };
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let latest = ask(Duration::from_secs(3));
            // an answer or not, the day's ask is spent: offline is not a reason to ask every start
            let latest = latest.or(seen.latest);
            save_seen(&Seen {
                checked: crate::clock::now_secs(),
                latest: latest.clone(),
            });
            let _ = tx.send(latest.filter(|l| newer(l, have)));
        });
        Note {
            rx: Some(rx),
            ..quiet
        }
    }

    /// take the ask's answer when it has come. true = the footer has something new to say.
    pub(crate) fn pump(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(v) => {
                self.rx = None;
                self.newer = v;
                self.newer.is_some()
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                false
            }
        }
    }

    /// a long run asks again every few hours (from the main loop, a compare of two clocks until then). the ask
    /// runs on its own thread; a failed one keeps what the footer already says.
    pub(crate) fn again(&mut self, now: Instant) {
        self.again_with(now, ask);
    }

    fn again_with(&mut self, now: Instant, asker: fn(Duration) -> Option<String>) {
        let Some(due) = self.next else {
            return;
        };
        if now < due || self.rx.is_some() {
            return;
        }
        self.next = Some(now + AGAIN);
        if !self.on {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let have = env!("CARGO_PKG_VERSION");
        let held = self.newer.clone();
        std::thread::spawn(move || {
            let latest = asker(Duration::from_secs(3));
            let _ = tx.send(latest.filter(|l| newer(l, have)).or(held));
        });
        self.rx = Some(rx);
    }

    /// the newer version, when one is out.
    pub(crate) fn newer(&self) -> Option<&str> {
        self.newer.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn with(v: &str) -> Note {
        Note {
            newer: Some(v.to_owned()),
            ..Note::default()
        }
    }
}

/// what an update can leave beside the program: the old exe on windows (a running exe can only be
/// moved aside) and a download a kill cut short. both are gone at the next start.
pub(crate) fn sweep() {
    if let Some(exe) = this_exe() {
        sweep_beside(&exe);
    }
}

/// the download is itself run (`--version`) before it is swapped in: that run is the download, and
/// sweeps nothing, or it would delete itself.
pub(crate) fn sweep_beside(exe: &Path) {
    if exe.file_name() == temp_beside(exe).file_name() {
        return;
    }
    let _ = std::fs::remove_file(old_beside(exe));
    let _ = std::fs::remove_file(temp_beside(exe));
}

fn old_beside(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

/// `heatsync-tui update`.
pub fn run() -> std::io::Result<()> {
    let have = env!("CARGO_PKG_VERSION");
    let kind = this_kind();
    if kind.is_package_file() {
        return run_package(kind, have);
    }
    if let Some(cmd) = kind.command() {
        let key = if kind == Kind::System {
            "cli.update_system"
        } else {
            "cli.update_managed"
        };
        println!("{}", trf(key, &[("cmd", &cmd)]));
        return Ok(());
    }
    let Some(asset) = asset() else {
        println!(
            "{}",
            trf(
                "cli.update_no_build",
                &[("cmd", "cargo install heatsync-tui")]
            )
        );
        std::process::exit(1);
    };
    let Some(latest) = ask(Duration::from_secs(10)) else {
        eprintln!(
            "{}",
            trf("cli.update_no_answer", &[("cmd", &manual_line(asset))])
        );
        std::process::exit(1);
    };
    save_seen(&Seen {
        checked: crate::clock::now_secs(),
        latest: Some(latest.clone()),
    });
    if !newer(&latest, have) {
        println!("{}", trf("cli.update_newest", &[("version", have)]));
        return Ok(());
    }
    let Some(exe) = this_exe() else {
        eprintln!(
            "{}",
            trf("cli.update_failed", &[("why", "no path to this program")])
        );
        std::process::exit(1);
    };
    println!(
        "{}",
        trf(
            "cli.update_getting",
            &[("version", &latest), ("have", have)]
        )
    );
    match releases().and_then(|base| replace(&exe, &base, &latest, asset)) {
        Ok(()) => {
            println!("{}", trf("cli.update_done", &[("version", &latest)]));
            Ok(())
        }
        Err(why) => {
            eprintln!("{}", trf("cli.update_failed", &[("why", &why)]));
            std::process::exit(1);
        }
    }
}

/// `update` for a .deb, .rpm or .apk copy: ask for the newest version, fetch that release's package into
/// a folder of its own, check it, and print the command that installs it. nothing is installed from here.
fn run_package(kind: Kind, have: &str) -> std::io::Result<()> {
    let ext = match kind {
        Kind::Deb => "deb",
        Kind::Rpm => "rpm",
        _ => "apk",
    };
    let file = package_file(ext);
    let Some(latest) = ask(Duration::from_secs(10)) else {
        eprintln!(
            "{}",
            trf("cli.update_no_answer", &[("cmd", &manual_line(&file))])
        );
        std::process::exit(1);
    };
    save_seen(&Seen {
        checked: crate::clock::now_secs(),
        latest: Some(latest.clone()),
    });
    if !newer(&latest, have) {
        println!("{}", trf("cli.update_newest", &[("version", have)]));
        return Ok(());
    }
    println!(
        "{}",
        trf(
            "cli.update_getting",
            &[("version", &latest), ("have", have)]
        )
    );
    let got = releases().and_then(|base| fetch_package(&KEYS, &base, &latest, &file));
    match got {
        Ok(path) => {
            let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
            let cmd = kind
                .install_command(&os, &path.to_string_lossy())
                .unwrap_or_default();
            println!("{}", trf("cli.update_managed", &[("cmd", &cmd)]));
            Ok(())
        }
        Err(why) => {
            eprintln!("{}", trf("cli.update_failed", &[("why", &why)]));
            std::process::exit(1);
        }
    }
}

/// the README's download line for this file, for when the site can't be asked.
fn manual_line(asset: &str) -> String {
    format!("https://github.com/mellen9999/heatsync-tui/releases/latest/download/{asset}")
}

/// fetch `version`'s `asset` from `base`, check the release's signature and the file's sum, and put it where `exe` is. any failure leaves
/// `exe` exactly as it was. Err = the reason, in words.
pub(crate) fn replace(exe: &Path, base: &str, version: &str, asset: &str) -> Result<(), String> {
    replace_signed(&KEYS, exe, base, version, asset)
}

fn replace_signed(
    keys: &[[u8; 32]],
    exe: &Path,
    base: &str,
    version: &str,
    asset: &str,
) -> Result<(), String> {
    let url = |f: &str| format!("{base}/v{version}/{f}");
    let want = signed_sum(keys, base, version, asset)?;
    let new = temp_beside(exe);
    let done = fetch_to(&url(asset), &new)
        .and_then(|got| same_sum(&got, &want, asset))
        .and_then(|()| runs_as(&new, version))
        .and_then(|()| swap(exe, &new));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// the sha256 the release's SHA256SUMS lists for `asset`, once the release key's signature over that
/// list (for exactly this version) has checked out. nothing is fetched or run on a list that fails it.
fn signed_sum(keys: &[[u8; 32]], base: &str, version: &str, asset: &str) -> Result<String, String> {
    let url = |f: &str| format!("{base}/v{version}/{f}");
    let sums = get(&url("SHA256SUMS"), MAX_SUMS)?;
    // the list of sums is only worth believing when the release key signed it: github's own word that a
    // file belongs to the release is not enough to run it (a stolen login could put one there)
    let sig = get(&url("SHA256SUMS.sig"), MAX_SIG).map_err(|_| {
        format!("release {version} has no signature yet (it is added a few minutes after a release). try again later")
    })?;
    if !signed_by(keys, version, &sums, &sig) {
        return Err(format!(
            "release {version} is not signed with the heatsync release key"
        ));
    }
    sum_for(&String::from_utf8_lossy(&sums), asset)
        .ok_or_else(|| format!("the release lists no {asset}"))
}

fn same_sum(got: &str, want: &str, asset: &str) -> Result<(), String> {
    if got == want {
        Ok(())
    } else {
        Err(format!("{asset} doesn't match the release's SHA256SUMS"))
    }
}

/// fetch `version`'s package `file` from `base` into a new private folder, and return where it landed
/// only when it is the file the release key's signed list names. on any failure the folder is gone and
/// the reason is in words: no package is ever handed on unchecked.
pub(crate) fn fetch_package(
    keys: &[[u8; 32]],
    base: &str,
    version: &str,
    file: &str,
) -> Result<PathBuf, String> {
    let want = signed_sum(keys, base, version, file)?;
    let dir = package_dir()?;
    let at = dir.join(file);
    let done = fetch_to(&format!("{base}/v{version}/{file}"), &at)
        .and_then(|got| same_sum(&got, &want, file));
    match done {
        Ok(()) => Ok(at),
        Err(why) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(why)
        }
    }
}

/// a folder no one else can enter, new for this run, for the package to sit in until it is installed.
/// it must not exist yet: a link planted at a guessable name is never written through.
fn package_dir() -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let dir = std::env::temp_dir().join(format!(
        "heatsync-tui-update-{}-{nanos}",
        std::process::id()
    ));
    #[cfg(unix)]
    let b = {
        use std::os::unix::fs::DirBuilderExt;
        let mut b = std::fs::DirBuilder::new();
        b.mode(0o700);
        b
    };
    #[cfg(not(unix))]
    let b = std::fs::DirBuilder::new();
    b.create(&dir).map_err(|e| {
        format!(
            "can't make a folder for the download ({}): {e}",
            dir.display()
        )
    })?;
    Ok(dir)
}

/// the sha256 SHA256SUMS lists for `file` (`<hex>  <name>` lines), lowercase.
pub(crate) fn sum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (sum, name) = (it.next()?, it.next()?);
        let name = name.trim_start_matches('*');
        (name == file && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| sum.to_ascii_lowercase())
    })
}

/// the download lands beside the program, so the swap is a rename on one disk.
fn temp_beside(exe: &Path) -> PathBuf {
    let name = ".heatsync-tui-update";
    exe.parent()
        .map_or_else(|| PathBuf::from(name), |d| d.join(name))
}

fn get(url: &str, cap: u64) -> Result<Vec<u8>, String> {
    let mut resp = crate::http::agent()
        .get(url)
        .call()
        .map_err(|e| format!("can't fetch {url}: {e}"))?;
    resp.body_mut()
        .with_config()
        .limit(cap)
        .read_to_vec()
        .map_err(|e| format!("can't read {url}: {e}"))
}

/// stream `url` into a new file at `to`, returning its sha256 (lowercase hex).
fn fetch_to(url: &str, to: &Path) -> Result<String, String> {
    // the shared agent gives a request 12s; ~15MB on a slow line needs minutes
    let resp = crate::http::agent()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .call()
        .map_err(|e| format!("can't fetch {url}: {e}"))?;
    let mut body = resp.into_body().into_reader().take(MAX_FILE + 1);
    let mut out = std::fs::File::create(to)
        .map_err(|e| format!("can't write beside this program ({}): {e}", dir_of(to)))?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = body
            .read(&mut buf)
            .map_err(|e| format!("the download broke off: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_FILE {
            return Err("the download is far bigger than any build".into());
        }
        ctx.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("can't write the download: {e}"))?;
    }
    out.sync_all()
        .map_err(|e| format!("can't write the download: {e}"))?;
    Ok(hex(ctx.finish().as_ref()))
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn dir_of(p: &Path) -> String {
    p.parent()
        .map_or_else(|| ".".into(), |d| d.display().to_string())
}

/// `new --version`. a file just written can be "text file busy" for a few milliseconds: any thread
/// that forks (the player, the browser, tmux) between our create and close hands the child a copy of
/// the open write handle, and exec refuses the file until that child has exec'd. that is never a
/// verdict on the file, so it is asked again (briefly, and only for that error).
fn run_version(new: &Path) -> std::io::Result<std::process::Output> {
    let mut busy = 0;
    loop {
        let r = std::process::Command::new(new)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output();
        match r {
            Err(e) if text_busy(&e) && busy < 100 => {
                busy += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

/// ETXTBSY (26 on linux and macos); windows has no such answer
fn text_busy(e: &std::io::Error) -> bool {
    cfg!(unix) && e.raw_os_error() == Some(26)
}

/// the new file runs here and says it is `version`.
fn runs_as(new: &Path, version: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("can't make the download runnable: {e}"))?;
    }
    let out = run_version(new).map_err(|e| format!("the download doesn't run here: {e}"))?;
    let said = String::from_utf8_lossy(&out.stdout);
    let says = said.split_whitespace().nth(1).unwrap_or("");
    if out.status.success() && says == version {
        Ok(())
    } else {
        Err(format!(
            "the download says it is {:?}, not {version}",
            said.trim()
        ))
    }
}

/// put `new` where `exe` is. unix: one rename, so the path holds the old file or the new one, never
/// half of either. windows can't replace a running exe, but can move it aside: it becomes `.old` (gone
/// at the next start), and is moved back if the new one can't take its place.
pub(crate) fn swap(exe: &Path, new: &Path) -> Result<(), String> {
    let fail =
        |e: std::io::Error| format!("can't put the new file in place ({}): {e}", exe.display());
    if cfg!(windows) {
        let old = old_beside(exe);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).map_err(fail)?;
        if let Err(e) = std::fs::rename(new, exe) {
            let _ = std::fs::rename(&old, exe);
            return Err(fail(e));
        }
        Ok(())
    } else {
        std::fs::rename(new, exe).map_err(fail)
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
