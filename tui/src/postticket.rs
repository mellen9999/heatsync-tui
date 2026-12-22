//! the keys to feed posts made with no login: kept on this machine in `~/.config/heatsync/post-tickets`
//! (the site and the extension keep the same in the browser). a key is the whole proof the post is yours,
//! so the file is the owner's alone and the site keeps only a hash: lose the file and the post stays as it
//! is. the list is core's (`heatsync_core::posttickets`); this is the file and the words.

use crate::app::{App, Feed};
use heatsync_core::posttickets::Tickets;
use std::path::{Path, PathBuf};

/// a file bigger than this is not ours; it reads as empty (300 keys are under 25k).
const MAX_FILE: u64 = 256 * 1024;

/// tests never reach the real file: they give a path of their own to the `_at` functions.
fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join("post-tickets"))
}

fn read(p: &Path) -> Tickets {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Tickets::default();
    }
    std::fs::read(p).map_or_else(
        |_| Tickets::default(),
        |b| Tickets::parse(&String::from_utf8_lossy(&b)),
    )
}

pub(crate) fn load() -> Tickets {
    path().map_or_else(Tickets::default, |p| read(&p))
}

/// the list, kept. only a live run writes; an empty list removes the file. `write_atomic` makes the file
/// the owner's alone (it is a secret).
fn save(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let Some(p) = path() else { return };
    keep_at(&p, &app.special.post_tickets);
}

fn keep_at(p: &Path, t: &Tickets) {
    if t.is_empty() {
        let _ = std::fs::remove_file(p);
    } else if let Err(e) = crate::usagestore::write_atomic(p, &t.render()) {
        crate::config::save_failed("post-tickets", &e);
    }
}

/// a post just made with no login: its key goes on this machine's list.
pub(crate) fn keep(app: &mut App, id: &str, secret: &str) {
    if app
        .special
        .post_tickets
        .keep(id, secret, crate::clock::now_secs())
    {
        save(app);
    }
}

/// the post is gone (deleted, or the site says it is): its key is no use.
pub(crate) fn forget(app: &mut App, id: &str) {
    if app.special.post_tickets.drop_id(id) {
        save(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_oversized_or_hostile_file_is_an_empty_list() {
        let d = std::env::temp_dir().join(format!("hs-pt-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(read(&d.join("nope")).is_empty());
        let big = d.join("big");
        std::fs::write(&big, "a\tb\t1\n".repeat(100_000)).unwrap();
        assert!(read(&big).is_empty());
        let odd = d.join("odd");
        let key = "A".repeat(43);
        let mut bytes = vec![0xff, 0xfe, b'\n'];
        bytes.extend(format!("k3x9\t{key}\t5\n").bytes());
        std::fs::write(&odd, bytes).unwrap();
        assert_eq!(read(&odd).len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_file_is_kept_private_and_an_empty_list_leaves_nothing() {
        let d = std::env::temp_dir().join(format!("hs-pt2-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("post-tickets");
        let mut t = Tickets::default();
        t.keep("k3x9", &"B".repeat(43), 7);
        keep_at(&p, &t);
        assert_eq!(read(&p), t);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode & 0o077, 0, "a key is the owner's alone");
        }
        keep_at(&p, &Tickets::default());
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
