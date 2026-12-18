//! mutes and no-pings changed with no login, waiting in `~/.config/heatsync/unsent` for the account.
//! the local list is always the truth on this machine; this is only the note of what the account has not
//! been told, so the next logged-in start files each change (`mutesync::pull`) instead of guessing from a
//! diff: a mute lifted on another device while this one was away must not come back. the last change to
//! a name wins; blocks are not here (the account takes none from a terminal).

use crate::mutesync::Op;
use std::path::{Path, PathBuf};

/// more changes than this are not a note, they are a file that is not ours.
const MAX_OPS: usize = 2000;
const MAX_FILE: u64 = 512 * 1024;

/// tests never reach the real file: they give a path of their own to the `_at` functions.
fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join("unsent"))
}

/// what a change is about: a mute and its lifting are one thing, a no-ping and its undoing another, a
/// block and its lifting a third.
fn about(op: &Op) -> (u8, &str) {
    match op {
        Op::Add(k, _) | Op::Remove(k) => (0, k),
        Op::PingOff(k) | Op::PingOn(k) => (1, k),
        Op::Block(k) | Op::Unblock(k) => (2, k),
    }
}

/// `ops` with `op` noted: the last change to a name is the only one kept.
pub(crate) fn fold(mut ops: Vec<Op>, op: Op) -> Vec<Op> {
    ops.retain(|o| about(o) != about(&op));
    ops.push(op);
    if ops.len() > MAX_OPS {
        ops.remove(0);
    }
    ops
}

fn clean(k: &str) -> bool {
    !k.is_empty() && k.chars().all(|c| !c.is_control())
}

pub(crate) fn render(ops: &[Op]) -> String {
    ops.iter()
        .map(|o| match o {
            Op::Add(k, Some(u)) => format!("mute\t{k}\t{u}\n"),
            Op::Add(k, None) => format!("mute\t{k}\n"),
            Op::Remove(k) => format!("unmute\t{k}\n"),
            Op::PingOff(k) => format!("pingoff\t{k}\n"),
            Op::PingOn(k) => format!("pingon\t{k}\n"),
            Op::Block(k) => format!("block\t{k}\n"),
            Op::Unblock(k) => format!("unblock\t{k}\n"),
        })
        .collect()
}

pub(crate) fn parse(text: &str) -> Vec<Op> {
    let mut ops = Vec::new();
    for line in text.lines() {
        let mut f = line.split('\t');
        let (Some(verb), Some(k)) = (f.next(), f.next()) else {
            continue;
        };
        if !clean(k) {
            continue;
        }
        let k = k.to_string();
        let op = match verb {
            "mute" => Op::Add(k, f.next().and_then(|u| u.parse().ok())),
            "unmute" => Op::Remove(k),
            "pingoff" => Op::PingOff(k),
            "pingon" => Op::PingOn(k),
            "block" => Op::Block(k),
            "unblock" => Op::Unblock(k),
            _ => continue,
        };
        ops = fold(ops, op);
    }
    ops
}

fn read(p: &Path) -> Vec<Op> {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Vec::new();
    }
    std::fs::read(p).map_or_else(|_| Vec::new(), |b| parse(&String::from_utf8_lossy(&b)))
}

fn note_at(p: &Path, op: Op) {
    // one reader or writer of the file at a time: the start-up flush runs on a thread, and another terminal
    // may be noting a change of its own (`tokens::lock` is the lock the login files use)
    let _g = match crate::tokens::lock(p) {
        Ok(g) => g,
        Err(e) => return crate::config::save_failed("unsent", &e),
    };
    let ops = fold(read(p), op);
    if let Err(e) = crate::usagestore::write_atomic(p, &render(&ops)) {
        crate::config::save_failed("unsent", &e);
    }
}

fn take_at(p: &Path) -> Vec<Op> {
    let Ok(_g) = crate::tokens::lock(p) else {
        return Vec::new();
    };
    let ops = read(p);
    let _ = std::fs::remove_file(p);
    ops
}

/// a change made with no login: noted for the account.
pub(crate) fn note(op: Op) {
    if let Some(p) = path() {
        note_at(&p, op);
    }
}

/// everything noted so far, and the note emptied: the caller owes the account each one.
pub(crate) fn take() -> Vec<Op> {
    path().map_or_else(Vec::new, |p| take_at(&p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(k: &str, u: Option<i64>) -> Op {
        Op::Add(k.into(), u)
    }

    #[test]
    fn the_notes_are_written_and_taken_under_the_file_lock_other_terminals_honour() {
        let d = std::env::temp_dir().join(format!("hs-outbox-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = d.join("unsent");
        note_at(&p, add("twitch:amy", None));
        assert!(
            p.with_extension("lock").exists(),
            "the lock file is the one the login files use"
        );
        // a second terminal that holds the lock keeps this one out until it lets go
        let held = crate::tokens::lock(&p).unwrap();
        let q = p.clone();
        let t = std::thread::spawn(move || take_at(&q));
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(!t.is_finished(), "the take waits for the lock");
        drop(held);
        assert_eq!(t.join().unwrap(), vec![add("twitch:amy", None)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_last_change_to_a_name_is_the_only_one_kept() {
        let mut ops = Vec::new();
        for op in [
            add("twitch:amy", None),
            Op::PingOff("twitch:amy".into()),
            Op::Remove("twitch:amy".into()),
            add("twitch:bob", Some(5)),
            add("twitch:amy", Some(9)),
        ] {
            ops = fold(ops, op);
        }
        assert_eq!(
            ops,
            vec![
                Op::PingOff("twitch:amy".into()),
                add("twitch:bob", Some(5)),
                add("twitch:amy", Some(9)),
            ]
        );
    }

    #[test]
    fn the_file_round_trips_and_drops_what_is_not_ours() {
        let ops = vec![
            add("twitch:amy", None),
            add("kick:bob", Some(1_900_000_000_000)),
            Op::Remove("twitch:cy".into()),
            Op::PingOff("kick:dee".into()),
            Op::PingOn("twitch:eve".into()),
        ];
        assert_eq!(parse(&render(&ops)), ops);
        let text = "nonsense\nmute\n\tx\nmute\ta\u{7}b\nwarp\tamy\nmute\tok\tnot-a-number\n";
        assert_eq!(parse(text), vec![add("ok", None)]);
    }

    #[test]
    fn a_note_survives_until_it_is_taken_and_only_once() {
        let d = std::env::temp_dir().join(format!("hs-ob-{}", std::process::id()));
        let p = d.join("unsent");
        assert!(take_at(&p).is_empty());
        note_at(&p, add("twitch:amy", None));
        note_at(&p, Op::Remove("twitch:amy".into()));
        note_at(&p, Op::PingOff("kick:bob".into()));
        assert_eq!(
            take_at(&p),
            vec![
                Op::Remove("twitch:amy".into()),
                Op::PingOff("kick:bob".into())
            ]
        );
        assert!(take_at(&p).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_note_is_bounded() {
        let mut ops = Vec::new();
        for i in 0..MAX_OPS + 10 {
            ops = fold(ops, add(&format!("twitch:u{i}"), None));
        }
        assert_eq!(ops.len(), MAX_OPS);
        assert_eq!(ops[0], add("twitch:u10", None));
    }
    /// a path that cannot be written: its folder is a file.
    fn unwritable(tag: &str) -> std::path::PathBuf {
        let f = std::env::temp_dir().join(format!("hs-unwritable-{tag}-{}", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        f.join("list")
    }

    #[test]
    fn a_change_that_could_not_be_noted_is_told() {
        let _ = crate::config::take_note();
        note_at(&unwritable("outbox"), add("twitch:amy", None));
        let said = crate::config::take_note().expect("the failed write is said");
        assert!(said.contains("unsent"), "{said}");
    }

    #[test]
    fn a_block_and_its_lifting_are_kept_apart_from_a_mute_of_the_same_name() {
        let mut ops = Vec::new();
        for op in [
            add("kick:troll", None),
            Op::Block("kick:troll".into()),
            Op::Unblock("kick:troll".into()),
        ] {
            ops = fold(ops, op);
        }
        assert_eq!(
            ops,
            vec![add("kick:troll", None), Op::Unblock("kick:troll".into())]
        );
        let text = render(&[
            Op::Block("twitch:amy".into()),
            Op::Unblock("kick:bob".into()),
        ]);
        assert_eq!(text, "block\ttwitch:amy\nunblock\tkick:bob\n");
        assert_eq!(
            parse(&text),
            vec![
                Op::Block("twitch:amy".into()),
                Op::Unblock("kick:bob".into())
            ]
        );
    }
}
