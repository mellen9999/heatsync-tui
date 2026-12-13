//! `~/.config/heatsync/token` — the platform logins that live on this machine only (`key=value` lines:
//! twitch_user, twitch_oauth, twitch_refresh, twitch_expires, twitch_base (the server that issued it), kick_user, kick_token, kick_refresh,
//! kick_expires, kick_base, and the admin glance's admin_token). `heatsync-tui login twitch|kick` writes it; people
//! who paste their own tokens write it by hand. a change rewrites the whole file through a temp file made
//! 0600 from the start and renamed over the old one, so it is never half written and never readable by
//! anyone else, and every line this code does not own (comments, other keys) comes through as it was.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

pub fn path() -> Option<PathBuf> {
    Some(crate::config::dir()?.join("token"))
}

/// the keys of a token file's text, last one wins. a comment or a line with no `=` is nobody's key.
pub fn parse(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for line in text.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            if !v.is_empty() {
                m.insert(k.trim().to_string(), v.to_string());
            }
        }
    }
    m
}

/// `None` = the file is missing or unreadable (an empty file is `Some(empty)`).
pub fn read_at(p: &Path) -> Option<HashMap<String, String>> {
    Some(parse(&std::fs::read_to_string(p).ok()?))
}

/// a value that can sit on one line and never be taken for another key.
pub(crate) fn clean(v: &str) -> bool {
    !v.is_empty() && v.len() <= 4096 && !v.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// `text` with each `(key, value)` set (`Some`) or removed (`None`). every other line stays, in order;
/// a key that was not there is added at the end; a repeated key keeps its first place.
pub fn rewrite(text: &str, updates: &[(&str, Option<&str>)]) -> String {
    let mut done = vec![false; updates.len()];
    let mut out = String::new();
    for line in text.lines() {
        let key = (!line.trim_start().starts_with('#'))
            .then(|| line.split_once('=').map(|(k, _)| k.trim()))
            .flatten();
        match key.and_then(|k| updates.iter().position(|(u, _)| *u == k)) {
            Some(i) => {
                if let (false, Some(v)) = (done[i], updates[i].1) {
                    out.push_str(&format!("{}={v}\n", updates[i].0));
                }
                done[i] = true;
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    for (i, (k, v)) in updates.iter().enumerate() {
        if let (false, Some(v)) = (done[i], v) {
            out.push_str(&format!("{k}={v}\n"));
        }
    }
    out
}

/// one change to the file at a time, in this process (the gate) and across terminals (an advisory lock on
/// a sibling file: the token file itself is replaced by a rename, so a lock on it would not outlive a write).
/// held only for a read-decide-write, never across a network call. a filesystem with no locks falls back to
/// the gate alone.
pub(crate) struct Lock {
    _gate: std::sync::MutexGuard<'static, ()>,
    _file: Option<std::fs::File>,
}

pub(crate) fn lock(p: &Path) -> io::Result<Lock> {
    static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(p.with_extension("lock"))?;
    let file = match f.lock() {
        Ok(()) => Some(f),
        Err(e) if e.kind() == io::ErrorKind::Unsupported => None,
        Err(e) => return Err(e),
    };
    Ok(Lock {
        _gate: gate,
        _file: file,
    })
}

fn read_text(p: &Path) -> io::Result<String> {
    match std::fs::read_to_string(p) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

fn check(updates: &[(&str, Option<&str>)]) -> io::Result<()> {
    if updates.iter().any(|(_, v)| v.is_some_and(|v| !clean(v))) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a token that is not one clean word",
        ));
    }
    Ok(())
}

/// set / remove keys in the file at `p`. a value that is not one clean token is refused before
/// anything is written (a stray newline would otherwise plant a key).
pub fn update_at(p: &Path, updates: &[(&str, Option<&str>)]) -> io::Result<()> {
    check(updates)?;
    let _lock = lock(p)?;
    crate::usagestore::write_atomic(p, &rewrite(&read_text(p)?, updates))
}

/// what a change that only holds while the file still says what the caller last saw came to.
#[derive(Debug, PartialEq)]
pub enum Swap {
    /// the file still held `old`: the change is written.
    Done,
    /// the key is gone (a logout in another terminal, or no file): nothing is written.
    Gone,
    /// the key holds something else (another terminal renewed or logged in again): nothing is written, and
    /// this is what the file holds now.
    Other(HashMap<String, String>),
}

/// `updates`, but only when `key` in the file still equals `old`. read, decide and write happen under one
/// lock, so two renewals at once cannot write each other's spent token back over a newer login, and a
/// renewal never brings back a login that was logged out meanwhile.
pub fn swap_at(
    p: &Path,
    key: &str,
    old: &str,
    updates: &[(&str, Option<&str>)],
) -> io::Result<Swap> {
    check(updates)?;
    let _lock = lock(p)?;
    let text = read_text(p)?;
    let now = parse(&text);
    match now.get(key) {
        None => Ok(Swap::Gone),
        Some(v) if v != old => Ok(Swap::Other(now)),
        Some(_) => {
            crate::usagestore::write_atomic(p, &rewrite(&text, updates))?;
            Ok(Swap::Done)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-tok-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("token")
    }

    #[test]
    fn a_rewrite_keeps_every_line_it_does_not_own() {
        let old =
            "# mine\nadmin_token=ADM\ntwitch_user=amy\ntwitch_oauth=OLD\nnote with no equals\n";
        let new = rewrite(
            old,
            &[
                ("twitch_oauth", Some("NEW")),
                ("twitch_refresh", Some("R1")),
            ],
        );
        assert_eq!(
            new,
            "# mine\nadmin_token=ADM\ntwitch_user=amy\ntwitch_oauth=NEW\nnote with no equals\ntwitch_refresh=R1\n"
        );
    }

    #[test]
    fn a_none_removes_the_key_and_a_repeat_collapses() {
        let new = rewrite(
            "kick_token=A\nkick_token=B\nkick_refresh=R\nx=1\n",
            &[("kick_token", None), ("kick_refresh", None)],
        );
        assert_eq!(new, "x=1\n");
        let new = rewrite("a=1\na=2\n", &[("a", Some("3"))]);
        assert_eq!(new, "a=3\n", "the first place keeps it, the repeat goes");
    }

    #[test]
    fn a_comment_that_looks_like_a_key_is_left_alone() {
        let new = rewrite("# twitch_oauth=KEEP\n", &[("twitch_oauth", Some("N"))]);
        assert_eq!(new, "# twitch_oauth=KEEP\ntwitch_oauth=N\n");
    }

    #[test]
    fn parse_reads_keys_and_skips_comments_and_blanks() {
        let m = parse("# c\ntwitch_user = amy \nkick_token=\nbad line\ntwitch_user=bob\n");
        assert_eq!(m.get("twitch_user").map(String::as_str), Some("bob"));
        assert!(!m.contains_key("kick_token"), "an empty value is no value");
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn a_write_is_0600_atomic_and_leaves_no_temp_file() {
        let p = tmp("write");
        std::fs::write(&p, "admin_token=ADM\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        update_at(&p, &[("twitch_oauth", Some("TOK"))]).unwrap();
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "admin_token=ADM\ntwitch_oauth=TOK\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "a loose file is made private again");
        }
        let left: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        let mut left = left;
        left.sort();
        assert_eq!(
            left,
            vec!["token".to_string(), "token.lock".to_string()],
            "no temp file is left behind"
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_new_file_in_a_new_folder_is_private_from_the_start() {
        let p = tmp("fresh").parent().unwrap().join("deeper").join("token");
        update_at(&p, &[("kick_token", Some("K"))]).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        assert_eq!(read_at(&p).unwrap().get("kick_token").unwrap(), "K");
        let _ = std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn a_value_that_could_plant_a_key_is_refused_and_nothing_is_written() {
        let p = tmp("inject");
        std::fs::write(&p, "twitch_oauth=GOOD\n").unwrap();
        for bad in ["a\nadmin_token=EVIL", "a b", "", "tab\there", "cr\rx"] {
            let e = update_at(&p, &[("twitch_oauth", Some(bad))]).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "twitch_oauth=GOOD\n",
            "the file is as it was"
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_swap_writes_only_while_the_file_still_holds_the_old_token() {
        let p = tmp("swap");
        std::fs::write(&p, "admin_token=ADM\ntwitch_oauth=A1\ntwitch_refresh=R1\n").unwrap();
        let up = [("twitch_oauth", Some("A2")), ("twitch_refresh", Some("R2"))];
        assert_eq!(swap_at(&p, "twitch_oauth", "A1", &up).unwrap(), Swap::Done);
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "admin_token=ADM\ntwitch_oauth=A2\ntwitch_refresh=R2\n"
        );
        // another terminal moved on: this one's pair is spent and must not go back
        let up = [("twitch_oauth", Some("A3")), ("twitch_refresh", Some("R3"))];
        let Swap::Other(now) = swap_at(&p, "twitch_oauth", "A1", &up).unwrap() else {
            panic!("a different token")
        };
        assert_eq!(now.get("twitch_oauth").map(String::as_str), Some("A2"));
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "admin_token=ADM\ntwitch_oauth=A2\ntwitch_refresh=R2\n",
            "nothing written"
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_swap_over_a_logout_brings_nothing_back() {
        let p = tmp("swap-gone");
        let up = [("kick_token", Some("K2"))];
        // no file at all, and a file without the login
        assert_eq!(swap_at(&p, "kick_token", "K1", &up).unwrap(), Swap::Gone);
        std::fs::write(&p, "admin_token=ADM\n").unwrap();
        assert_eq!(swap_at(&p, "kick_token", "K1", &up).unwrap(), Swap::Gone);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "admin_token=ADM\n");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn many_writers_at_once_lose_nothing_and_leave_one_whole_file() {
        let p = tmp("many");
        std::fs::write(&p, "n=0\n").unwrap();
        let hands: Vec<_> = (0..8)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || {
                    for j in 0..10 {
                        update_at(&p, &[(&format!("k{i}_{j}"), Some("v"))]).unwrap();
                    }
                })
            })
            .collect();
        for h in hands {
            h.join().unwrap();
        }
        let m = read_at(&p).unwrap();
        assert_eq!(m.len(), 81, "every write is there: {}", m.len());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn two_renewals_at_once_write_one_pair_and_the_loser_sees_it() {
        let p = tmp("race");
        std::fs::write(&p, "twitch_oauth=A1\n").unwrap();
        let hands: Vec<_> = (0..8)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || {
                    let a = format!("N{i}");
                    swap_at(&p, "twitch_oauth", "A1", &[("twitch_oauth", Some(&a))]).unwrap()
                })
            })
            .collect();
        let done = hands
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|s| *s == Swap::Done)
            .count();
        assert_eq!(done, 1, "exactly one renewal lands");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_write_waits_for_another_terminals_lock_on_the_file() {
        let p = tmp("xproc");
        std::fs::write(&p, "a=1\n").unwrap();
        // another terminal holds the lock (its own open file, not this process's gate)
        let other = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(p.with_extension("lock"))
            .unwrap();
        other.lock().unwrap();
        let q = p.clone();
        let h = std::thread::spawn(move || update_at(&q, &[("a", Some("2"))]).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "a=1\n", "it waits");
        drop(other);
        h.join().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "a=2\n");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
