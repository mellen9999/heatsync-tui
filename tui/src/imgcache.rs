//! the pictures already fetched, kept on disk, so a start does not fetch every emote of every room again.
//!
//! only pictures whose address names them by their id never change (an emote id on 7tv, betterttv, ffz, twitch,
//! kick, or a heatsync upload's hash): a hit is as good as the cdn's own answer. anything else (a role badge
//! heatsync may redraw) is fetched every time, as before. the folder is `$XDG_CACHE_HOME/heatsync/pics`, else
//! `~/.cache/heatsync/pics` (`%LOCALAPPDATA%\heatsync\pics` on windows); one file per address, named by its hash,
//! written whole and renamed into place (a cut file is never read), at most [`MAX_BYTES`] of them and none older
//! than [`MAX_AGE`]: the oldest go first. a folder that can not be made or written is no cache, never an error.
//! nothing here knows who asked or from where: an address and the bytes the cdn gave for it.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// what the folder may hold: the desktop app's own cap.
pub(crate) const MAX_BYTES: u64 = 256 << 20;
/// a file older than this is fetched again (and its space is the first taken back).
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
/// the folder is looked over on the first write of a run and after this many more.
const PRUNE_EVERY: u32 = 256;

/// the addresses that name a picture by its id, so it can be kept: the host and the start of the path.
const KEPT: &[&str] = &[
    "https://cdn.7tv.app/emote/",
    "https://cdn.7tv.app/badge/",
    "https://cdn.betterttv.net/emote/",
    "https://cdn.frankerfacez.com/emote/",
    "https://cdn.frankerfacez.com/room-badge/",
    "https://static-cdn.jtvnw.net/emoticons/",
    "https://static-cdn.jtvnw.net/badges/",
    "https://files.kick.com/emotes/",
    "https://cdn.heatsync.org/uploads/",
];

fn kept(url: &str) -> bool {
    KEPT.iter().any(|p| url.starts_with(p))
}

/// the cache folder: tests have none unless one pins its own (`test_dir`).
fn dir() -> Option<PathBuf> {
    #[cfg(test)]
    {
        TEST_DIR.lock().ok()?.clone()
    }
    #[cfg(not(test))]
    {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let base = var("XDG_CACHE_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".cache")))
            .or_else(|| var("LOCALAPPDATA").filter(|_| cfg!(windows)))?;
        Some(base.join("heatsync").join("pics"))
    }
}

#[cfg(test)]
pub(crate) static TEST_DIR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// the file an address is kept in: the first half of its sha-256, in hex.
fn file(dir: &std::path::Path, url: &str) -> PathBuf {
    let h = ring::digest::digest(&ring::digest::SHA256, url.as_bytes());
    let name: String = h.as_ref()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    dir.join(name)
}

/// the bytes kept for `url`, when it is an address that can be kept and the file is whole and young enough.
pub(crate) fn get(url: &str) -> Option<Vec<u8>> {
    get_in(&dir()?, url)
}

/// keep what the cdn gave for `url`. best effort: any trouble leaves the folder as it was.
pub(crate) fn put(url: &str, bytes: &[u8]) {
    if let Some(dir) = dir() {
        put_in(&dir, url, bytes);
    }
}

fn get_in(dir: &std::path::Path, url: &str) -> Option<Vec<u8>> {
    if !kept(url) {
        return None;
    }
    let path = file(dir, url);
    let age = fs::metadata(&path).ok()?.modified().ok()?.elapsed().ok()?;
    if age > MAX_AGE {
        return None;
    }
    fs::read(path).ok().filter(|b| !b.is_empty())
}

fn put_in(dir: &std::path::Path, url: &str, bytes: &[u8]) {
    static PUTS: AtomicU32 = AtomicU32::new(0);
    if !kept(url) || bytes.is_empty() || fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = file(dir, url);
    // written whole under a name nothing reads, then renamed over the real one
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let wrote = fs::File::create(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|_| f.flush()));
    if wrote.is_err() || fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if PUTS
        .fetch_add(1, Ordering::Relaxed)
        .is_multiple_of(PRUNE_EVERY)
    {
        prune(dir, SystemTime::now(), MAX_BYTES);
    }
}

/// take back what is too old, then the oldest until the folder is under nine tenths of `max`, so one prune lasts
/// a while. one at a time: a second caller finds it running and leaves it be. a file a crash left half written
/// is only a file here, and goes with the rest by its age.
fn prune(dir: &std::path::Path, now: SystemTime, max: u64) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    prune_now(dir, now, max);
    BUSY.store(false, Ordering::Release);
}

/// the prune itself, with no one-at-a-time guard: the tests call it on their own folders, which a prune another
/// test started must not turn into a no-op
fn prune_now(dir: &std::path::Path, now: SystemTime, max: u64) {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    files.retain(|(t, _, p)| {
        let old = now.duration_since(*t).is_ok_and(|a| a > MAX_AGE);
        !(old && fs::remove_file(p).is_ok())
    });
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total > max {
        files.sort_by_key(|f| f.0);
        for (_, len, p) in files {
            if total <= max / 10 * 9 {
                break;
            }
            if fs::remove_file(p).is_ok() {
                total -= len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://cdn.7tv.app/emote/01F6X47D7G0000374S98XE8M00/1x.webp";

    /// a folder of this test's own, removed when it ends (these never touch the folder the app's reads use)
    struct Own(PathBuf);

    fn own(name: &str) -> Own {
        let p = std::env::temp_dir().join(format!("hs-imgcache-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Own(p)
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_kept_picture_comes_back_and_one_never_put_does_not() {
        let d = own("roundtrip");
        assert_eq!(get_in(&d.0, URL), None);
        put_in(&d.0, URL, b"pixels");
        assert_eq!(get_in(&d.0, URL).as_deref(), Some(&b"pixels"[..]));
        assert_eq!(
            get_in(&d.0, &format!("{URL}?other")),
            None,
            "an address is its own entry"
        );
    }

    #[test]
    fn only_addresses_that_name_a_picture_by_its_id_are_kept() {
        let d = own("allowed");
        for url in [
            "https://heatsync.org/badges/kick/mod.png",
            "https://example.com/emote/x.png",
            "https://cdn.7tv.app.evil.example/emote/x",
        ] {
            put_in(&d.0, url, b"pixels");
            assert_eq!(get_in(&d.0, url), None, "{url}");
        }
        assert!(
            !d.0.exists() || fs::read_dir(&d.0).unwrap().next().is_none(),
            "nothing was written for them"
        );
    }

    #[test]
    fn an_empty_or_too_old_file_is_not_a_hit() {
        let d = own("old");
        put_in(&d.0, URL, b"pixels");
        let path = file(&d.0, URL);
        let old = SystemTime::now() - MAX_AGE - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(get_in(&d.0, URL), None, "past its age: fetched again");
        fs::write(&path, b"").unwrap();
        assert_eq!(get_in(&d.0, URL), None, "an empty file is no picture");
    }

    #[test]
    fn a_prune_takes_the_aged_first_and_then_the_oldest_down_to_the_trim() {
        let d = own("prune");
        fs::create_dir_all(&d.0).unwrap();
        let now = SystemTime::now();
        let at = |i: u64| now - Duration::from_secs(3600 * (i + 1));
        let make = |name: &str, len: usize, t: SystemTime| {
            let p = d.0.join(name);
            fs::write(&p, vec![1u8; len]).unwrap();
            fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        };
        let left = || {
            let mut v: Vec<String> = fs::read_dir(&d.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        make("aged", 10, now - MAX_AGE - Duration::from_secs(3600));
        make("a", 100, at(3));
        make("b", 100, at(2));
        make("c", 100, at(1));
        // under the cap: only the aged one goes
        prune_now(&d.0, now, 1000);
        assert_eq!(left(), ["a", "b", "c"]);
        // over it (300 > 250): the oldest goes until it is under nine tenths (225)
        prune_now(&d.0, now, 250);
        assert_eq!(left(), ["b", "c"]);
    }
}
