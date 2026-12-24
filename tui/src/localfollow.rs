//! follows made with no login: kept on this machine in `~/.config/heatsync/follows` (the site and the
//! extension keep the same list in the browser), and moved to the account one at a time the next time the
//! terminal starts logged in. the list is core's (`heatsync_core::localfollows`); this is the file, the
//! words, and the move.

use crate::app::{App, Feed};
use crate::hsauth::Client;
use crate::social::Msg;
use crate::talk;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::localfollows::{self as lf, Added, Entry, Follows, Verdict};
use std::path::{Path, PathBuf};

/// a file bigger than this is not ours; it reads as empty (200 follows is under 20k).
const MAX_FILE: u64 = 256 * 1024;

/// tests never reach the real file: they give a path of their own to the `_at` functions.
fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join("follows"))
}

fn read(p: &Path) -> Follows {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Follows::default();
    }
    std::fs::read(p).map_or_else(
        |_| Follows::default(),
        |b| Follows::parse(&String::from_utf8_lossy(&b)),
    )
}

pub(crate) fn load() -> Follows {
    path().map_or_else(Follows::default, |p| read(&p))
}

/// the list, kept. only a live run writes (the demo and the tests never touch the real file); an empty
/// list removes the file, so a person who followed nobody leaves nothing behind.
pub(crate) fn save(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    let Some(p) = path() else { return };
    keep_at(&p, &app.special.local_follows);
}

/// the list at `p`: an empty one removes the file; a write that fails is told to the person (the follow is
/// only on this run's list until it is kept).
fn keep_at(p: &Path, f: &Follows) {
    if f.is_empty() {
        let _ = std::fs::remove_file(p);
    } else if let Err(e) = crate::usagestore::write_atomic(p, &f.render()) {
        crate::config::save_failed("follows", &e);
    }
}

/// the list, kept (`import follows` writes it from outside the chat): an empty list removes the file.
pub(crate) fn save_list(f: &Follows) {
    if let Some(p) = path() {
        keep_at(&p, f);
    }
}

/// follow `id` on this machine; the words for the status line. `also` is the other platform's page,
/// said after a new follow only.
pub(crate) fn follow(app: &mut App, id: &str, name: &str, also: Option<&str>) -> String {
    match app.special.local_follows.add(id, name) {
        Added::New => {
            save(app);
            let said = trf("input.follow_local", &[("name", name)]);
            crate::follow::with_also(said, also)
        }
        Added::Have => trf("input.follow_already", &[("name", name)]),
        Added::Full => tr("input.follow_full").into(),
        Added::Bad => tr("input.follow_noid").into(),
    }
}

/// take `id` off the device list. true = it was there.
pub(crate) fn forget(app: &mut App, id: &str) -> bool {
    let was = app.special.local_follows.remove(id);
    if was {
        save(app);
    }
    was
}

/// the entry followed here under this name.
pub(crate) fn named(app: &App, name: &str) -> Option<Entry> {
    app.special.local_follows.named(name).cloned()
}

/// the move to the account, when the terminal starts logged in: each follow is asked for, one at a time,
/// on its own thread. what the account took (or never could) comes back as `Msg::LocalMoved`.
pub(crate) fn merge(app: &App) {
    let entries = app.special.local_follows.list().to_vec();
    if entries.is_empty() {
        return;
    }
    if let Some(c) = talk::client(app) {
        talk::spawn(app, c, move |c| move_all(c, &entries));
    }
}

fn move_all(c: &Client, entries: &[Entry]) -> Msg {
    let mut gone = Vec::new();
    for e in entries {
        let kick = e.id.starts_with("kick_").then(|| e.name.to_lowercase());
        match lf::verdict(c.follow_status(&e.id, kick.as_deref())) {
            Verdict::Leave => gone.push(e.id.clone()),
            Verdict::Keep => {}
            Verdict::Stop => break,
        }
    }
    Msg::LocalMoved(gone)
}

/// the move answered: those are off the list, and the person is told how many.
pub(crate) fn moved(app: &mut App, gone: Vec<String>) {
    let n = gone.iter().filter(|id| forget(app, id)).count();
    if n > 0 {
        app.status = Some(trf("input.follow_moved", &[("n", &n.to_string())]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn a_missing_oversized_or_hostile_file_is_an_empty_list() {
        let d = std::env::temp_dir().join(format!("hs-lf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(read(&d.join("nope")).is_empty());
        let big = d.join("big");
        std::fs::write(&big, "1\tx\n".repeat(100_000)).unwrap();
        assert!(read(&big).is_empty());
        let odd = d.join("odd");
        std::fs::write(&odd, [0xff, 0xfe, b'\n', b'1', b'\t', b'a', b'\n']).unwrap();
        assert_eq!(read(&odd).len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn app_with(f: &std::sync::Arc<Fake>, list: &[(&str, &str)]) -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        for (id, n) in list {
            a.special.local_follows.add(id, n);
        }
        a
    }

    fn answered(a: &mut App) {
        let m = a
            .special
            .social_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the move answered");
        a.special.social_tx.send(m).unwrap();
        talk::drain(a);
    }

    #[test]
    fn the_move_asks_for_each_and_drops_what_the_account_took_or_never_could() {
        let f = Fake::new(vec![
            Ok((200, json!({}))),
            Ok((409, json!({}))),
            Ok((404, json!({}))),
            Ok((503, json!({}))),
        ]);
        let mut a = app_with(
            &f,
            &[
                ("1", "amy"),
                ("kick_2", "Bob"),
                ("3", "gone"),
                ("4", "later"),
            ],
        );
        merge(&a);
        answered(&mut a);
        let ids: Vec<&str> = a
            .special
            .local_follows
            .list()
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["4"], "a hiccup stays for next time");
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.follow_moved", &[("n", "3")]).as_str())
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/follow/1");
        assert_eq!(
            seen[1].1,
            "https://h.test/api/cli/follow/kick_2?kickUsername=bob"
        );
        assert!(seen
            .iter()
            .all(|s| s.0 == "POST" && s.2.as_deref() == Some("hscli_SECRET")));
    }

    #[test]
    fn too_fast_or_not_really_logged_in_ends_the_move_and_keeps_the_rest() {
        for st in [429, 401] {
            let f = Fake::new(vec![Ok((200, json!({}))), Ok((st, json!({})))]);
            let mut a = app_with(&f, &[("1", "a"), ("2", "b"), ("3", "c")]);
            merge(&a);
            answered(&mut a);
            let ids: Vec<&str> = a
                .special
                .local_follows
                .list()
                .iter()
                .map(|e| e.id.as_str())
                .collect();
            assert_eq!(ids, ["2", "3"], "{st}");
            assert_eq!(f.seen.lock().unwrap().len(), 2, "no third call after {st}");
        }
    }

    #[test]
    fn nothing_to_move_makes_no_call_and_says_nothing() {
        let f = Fake::new(vec![]);
        let a = app_with(&f, &[]);
        merge(&a);
        assert!(f.seen.lock().unwrap().is_empty());
        assert!(a.status.is_none());
    }

    #[test]
    fn following_here_says_where_it_lives_and_a_repeat_says_so() {
        let f = Fake::new(vec![]);
        let mut a = app_with(&f, &[]);
        let said = follow(&mut a, "123", "Amy", None);
        assert_eq!(said, trf("input.follow_local", &[("name", "Amy")]));
        assert_eq!(
            follow(&mut a, "123", "Amy", None),
            trf("input.follow_already", &[("name", "Amy")])
        );
        assert_eq!(follow(&mut a, "a/b", "x", None), tr("input.follow_noid"));
        assert!(forget(&mut a, "123"));
        assert!(!forget(&mut a, "123"));
    }
    /// a path that cannot be written: its folder is a file.
    fn unwritable(tag: &str) -> std::path::PathBuf {
        let f = std::env::temp_dir().join(format!("hs-unwritable-{tag}-{}", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        f.join("list")
    }

    #[test]
    fn a_follow_that_could_not_be_kept_is_told() {
        let mut f = Follows::default();
        f.add("1234", "amy");
        let _ = crate::config::take_note();
        keep_at(&unwritable("follows"), &f);
        let said = crate::config::take_note().expect("the failed write is said");
        assert!(said.contains("follows"), "{said}");
    }
}
