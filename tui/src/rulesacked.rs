//! the ids of the rules this terminal made that the account has been seen to hold: the merge base of the
//! rule sync. a rule here whose id is in this set and not on the account was deleted elsewhere, so it goes;
//! one that is not in it (made logged out, or its write failed) has never reached the account, so it goes
//! up. kept beside the `filters` file as `filters.acked`, one id a line, written the same atomic way and
//! never inside a rule's own json. a missing or unreadable file reads as nothing acknowledged: the safe
//! side, where no rule is dropped.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// older ids fall off the front past this; a rule that old and still only here reads as never sent.
const KEEP: usize = 1000;
/// a file bigger than this is not ours; it reads as empty.
const MAX_FILE: u64 = 256 * 1024;

/// one lock per file: two writers of the same file (the main loop and a finished write) never lose each
/// other's ids, and writers of different files (a test's own folder) never wait on each other's disk.
static WRITE: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

fn lock_of(p: &Path) -> Arc<Mutex<()>> {
    let mut all = WRITE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    Arc::clone(all.entry(p.to_path_buf()).or_default())
}

pub(crate) fn path() -> Option<PathBuf> {
    Some(crate::config::dir()?.join("filters.acked"))
}

fn read(p: &Path) -> Vec<String> {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Vec::new();
    }
    std::fs::read(p).map_or_else(
        |_| Vec::new(),
        |b| {
            String::from_utf8_lossy(&b)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && l.len() <= 64)
                .map(str::to_string)
                .collect()
        },
    )
}

/// the acknowledged ids; none when there is no file.
pub(crate) fn load() -> HashSet<String> {
    path().map_or_else(HashSet::new, |p| read(&p).into_iter().collect())
}

/// these ids were seen on the account (or a write of them answered ok).
pub(crate) fn add_at(p: &Path, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let lock = lock_of(p);
    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read(p);
    let before = all.len();
    let have: HashSet<String> = all.iter().cloned().collect();
    all.extend(ids.iter().filter(|i| !have.contains(*i)).cloned());
    if all.len() == before {
        return;
    }
    if all.len() > KEEP {
        all.drain(..all.len() - KEEP);
    }
    let mut text = all.join("\n");
    text.push('\n');
    let _ = crate::usagestore::write_atomic_keeping_mode(p, &text);
}

pub(crate) fn add(ids: &[String]) {
    if let Some(p) = path() {
        add_at(&p, ids);
    }
}

/// the login that knew them is over: the next one starts from nothing acknowledged.
pub(crate) fn clear() {
    if let Some(p) = path() {
        let lock = lock_of(&p);
        let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_kept_once_in_order_and_a_missing_or_bad_file_reads_as_none() {
        let _d = crate::config::own_test_dir();
        assert!(load().is_empty(), "no file");
        let p = path().unwrap();
        add_at(&p, &["tui1".into(), "tui2".into()]);
        add_at(&p, &["tui2".into(), "tui3".into()]);
        assert_eq!(read(&p), ["tui1", "tui2", "tui3"]);
        std::fs::write(&p, b"\xff\xfe\0\0 not ids \n").unwrap();
        assert!(!load().contains("tui1"), "unreadable text names no rule");
        clear();
        assert!(load().is_empty());
    }

    #[test]
    fn the_oldest_ids_fall_off_past_the_cap() {
        let _d = crate::config::own_test_dir();
        let p = path().unwrap();
        let ids: Vec<String> = (0..KEEP + 5).map(|i| format!("tui{i}")).collect();
        add_at(&p, &ids);
        let got = read(&p);
        assert_eq!(got.len(), KEEP);
        assert_eq!(got[0], "tui5");
    }
}
