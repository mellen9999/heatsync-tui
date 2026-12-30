//! channels followed by name only, with no heatsync account behind them: kept on this machine in
//! `~/.config/heatsync/watch` (one `platform<TAB>login` a line), read for their went-live and switched-to rows
//! (`devlive`). the list is core's (`heatsync_core::localwatch`); this is the file and the words. a login to heatsync
//! takes none of them off: they have no heatsync id to move.

use crate::app::{App, Feed};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::localwatch::{Added, Watch};
use heatsync_core::Platform;
use std::path::{Path, PathBuf};

/// a file bigger than this is not ours; it reads as empty (200 names is under 10k).
const MAX_FILE: u64 = 256 * 1024;

/// tests never reach the real file.
fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join("watch"))
}

fn read(p: &Path) -> Watch {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Watch::default();
    }
    std::fs::read(p).map_or_else(
        |_| Watch::default(),
        |b| Watch::parse(&String::from_utf8_lossy(&b)),
    )
}

pub(crate) fn load() -> Watch {
    path().map_or_else(Watch::default, |p| read(&p))
}

/// the list, kept. only a live run writes; an empty list removes the file.
pub(crate) fn save(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    if let Some(p) = path() {
        keep_at(&p, &app.special.local_watch);
    }
}

fn keep_at(p: &Path, w: &Watch) {
    if w.is_empty() {
        let _ = std::fs::remove_file(p);
    } else if let Err(e) = crate::usagestore::write_atomic(p, &w.render()) {
        crate::config::save_failed("watch", &e);
    }
}

/// follow `login` on this machine for its live lines; the words for the status line.
pub(crate) fn follow(app: &mut App, p: Platform, login: &str) -> String {
    match app.special.local_watch.add(p, login) {
        Added::New => {
            save(app);
            trf("input.follow_watch", &[("name", login)])
        }
        Added::Have => trf("input.follow_already", &[("name", login)]),
        Added::Full => tr("input.follow_full").into(),
        Added::Bad => tr("input.follow_noid").into(),
    }
}

/// take it off. true = it was there.
pub(crate) fn forget(app: &mut App, p: Platform, login: &str) -> bool {
    let was = app.special.local_watch.remove(p, login);
    if was {
        save(app);
    }
    was
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_oversized_or_hostile_file_is_an_empty_list_and_a_kept_one_reads_back() {
        let d = std::env::temp_dir().join(format!("hs-lw-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(read(&d.join("nope")).is_empty());
        let big = d.join("big");
        std::fs::write(&big, vec![b'x'; (MAX_FILE + 1) as usize]).unwrap();
        assert!(read(&big).is_empty());
        let f = d.join("watch");
        let mut w = Watch::default();
        w.add(Platform::Kick, "some-slug");
        w.add(Platform::Twitch, "shroud");
        keep_at(&f, &w);
        assert_eq!(read(&f), w);
        keep_at(&f, &Watch::default());
        assert!(!f.exists(), "an empty list leaves nothing behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn following_by_name_keeps_it_says_so_once_and_unfollow_takes_it_off() {
        let mut a = crate::special::tests::app();
        let said = follow(&mut a, Platform::Kick, "Some-Slug");
        assert_eq!(said, trf("input.follow_watch", &[("name", "Some-Slug")]));
        assert!(a.special.local_watch.has(Platform::Kick, "some-slug"));
        assert!(
            a.special.local_follows.is_empty(),
            "no heatsync follow was made for it"
        );
        assert_eq!(
            follow(&mut a, Platform::Kick, "some-slug"),
            trf("input.follow_already", &[("name", "some-slug")])
        );
        assert_eq!(
            follow(&mut a, Platform::Youtube, "x"),
            tr("input.follow_noid")
        );
        assert!(
            forget(&mut a, Platform::Kick, "SOME-SLUG")
                && !forget(&mut a, Platform::Kick, "some-slug")
        );
    }
}
