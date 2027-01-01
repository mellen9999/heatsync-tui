//! a login made in another terminal (`heatsync-tui login`, `login twitch`, `login kick`) reaches the running app
//! without a restart. a thread of its own looks at the two files a login writes (`token`, `session`) once a
//! second: two `stat`s, no read unless a file's size, time or inode moved (or it was written in the last few seconds,
//! which a coarse clock cannot tell from a rewrite of the same size), and a file that moved is read only
//! after it has held still for a whole look (a write that is half done is waited out, never taken). what it reads
//! is compared with the login this copy already holds: only a different, whole, usable login is sent up
//! (`liveswap.rs` takes it in). a file that is gone, empty, cut short or not readable changes nothing: the login
//! in hand stays, and a file that could not be read is said once. nothing here ever signs anyone out, and
//! nothing runs on the key or draw path: the main loop only asks a channel whether something came.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, SystemTime};

use crate::config::Auth;
use crate::grant::{self, Held};
use crate::hsauth::{self, Session};
use crate::tokens;

/// how often the files are looked at.
const LOOK: Duration = Duration::from_secs(1);

/// what the files say now that they did not before.
#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    Twitch(Held),
    Kick(Held),
    Heatsync(Session),
    /// the file (named) is there and cannot be used: the login in hand stays.
    Unreadable(&'static str),
}

/// what one stat says of a file. a rename over it moves the inode, a rewrite the time, a cut the size.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Print {
    len: u64,
    at: Option<SystemTime>,
    ino: u64,
}

fn print(p: &Path) -> Option<Print> {
    let m = std::fs::metadata(p).ok()?;
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let ino = 0;
    Some(Print {
        len: m.len(),
        at: m.modified().ok(),
        ino,
    })
}

/// a file written this recently cannot be told from its print alone: a clock that ticks coarsely (windows files
/// are stamped to the system tick, a fat disk to two seconds) gives a rewrite of the same size the same time,
/// and no rename moves an inode there. a print this fresh is read again on every look until it has aged.
const RACY: Duration = Duration::from_secs(3);

/// was the file written within [`RACY`] of now (or at a time still to come)?
fn racy(p: Option<Print>) -> bool {
    p.and_then(|p| p.at).is_some_and(|at| {
        SystemTime::now()
            .duration_since(at)
            .map_or(true, |age| age < RACY)
    })
}

/// one file and what has been made of it.
struct Eye {
    path: PathBuf,
    /// the file as it was when it was last taken in (or when the app began).
    taken: Option<Print>,
    /// that print was too fresh to trust: the file is read again until it has aged.
    fresh: bool,
    /// the file as it was at the last look.
    last: Option<Print>,
}

impl Eye {
    fn new(path: PathBuf) -> Eye {
        let p = print(&path);
        Eye {
            path,
            taken: p,
            fresh: racy(p),
            last: p,
        }
    }

    /// true once per change, after the file has held still for a look: a file still being written moves
    /// between looks and is left for the next one. a fresh print (see [`RACY`]) says true on every look until
    /// it ages: the caller compares what it reads with what it holds, so a read that finds nothing new costs
    /// a tiny file's read and says nothing.
    fn settled(&mut self) -> bool {
        let now = print(&self.path);
        let held_still = now == self.last;
        self.last = now;
        if !held_still || (now == self.taken && !self.fresh) {
            return false;
        }
        self.taken = now;
        self.fresh = racy(now);
        now.is_some()
    }
}

/// every field of a login is one clean word (what the writer of the file guarantees): a login that is not has
/// been cut or mangled and is not taken.
fn usable(h: &Held) -> bool {
    let word = |s: &str| s.is_empty() || tokens::clean(s);
    tokens::clean(&h.access)
        && word(&h.user)
        && word(&h.expires)
        && word(&h.base)
        && h.refresh.as_deref().is_none_or(tokens::clean)
}

/// what the app holds of the logins, and the eyes on the files they live in.
pub(crate) struct Tracker {
    token: Eye,
    session: Eye,
    /// the print of the file an unreadable line was last said for: said once per state of the file, not once per look.
    told: [Option<Print>; 2],
    env: [Option<String>; 4],
    twitch: Option<Held>,
    kick: Option<Held>,
    hs: Option<Session>,
}

impl Tracker {
    /// looks at the files as they are now: this is what the app starts with.
    pub(crate) fn new(token: PathBuf, session: PathBuf, env: [Option<String>; 4]) -> Tracker {
        let mut t = Tracker {
            token: Eye::new(token),
            session: Eye::new(session),
            told: [None; 2],
            env,
            twitch: None,
            kick: None,
            hs: None,
        };
        let (tw, kk) = t.logins().unwrap_or_default();
        t.twitch = tw.filter(usable);
        t.kick = kk.filter(usable);
        t.hs = hsauth::peek_session(&t.session.path).ok().flatten();
        t
    }

    /// the twitch and kick logins the token file and the environment make; none = the file cannot be read.
    fn logins(&self) -> Option<(Option<Held>, Option<Held>)> {
        let file = match tokens::read_at(&self.token.path) {
            Some(f) => f,
            None if !self.token.path.exists() => Default::default(),
            None => return None,
        };
        let auth: Auth = crate::config::auth_of(&file, self.env.clone());
        Some((grant::twitch_held(&auth), grant::kick_held(&auth)))
    }

    /// one look: the logins that are new since the last.
    pub(crate) fn look(&mut self) -> Vec<Change> {
        let mut out = Vec::new();
        if self.token.settled() {
            self.token_moved(&mut out);
        }
        if self.session.settled() {
            self.session_moved(&mut out);
        }
        out
    }

    fn token_moved(&mut self, out: &mut Vec<Change>) {
        let Some((tw, kk)) = self.logins() else {
            return self.unreadable(0, out);
        };
        let mut bad = false;
        let mut take = |was: &mut Option<Held>, now: Option<Held>, mk: fn(Held) -> Change| {
            match now {
                // not in the file (a logout in the other terminal, or never): the login in hand stays
                None => {}
                Some(h) if !usable(&h) => bad = true,
                Some(h) if was.as_ref() == Some(&h) => {}
                Some(h) => {
                    *was = Some(h.clone());
                    out.push(mk(h));
                }
            }
        };
        take(&mut self.twitch, tw, Change::Twitch);
        take(&mut self.kick, kk, Change::Kick);
        if bad {
            self.unreadable(0, out);
        }
    }

    /// the file (0 = token, 1 = session) cannot be used: said once for the file as it is.
    fn unreadable(&mut self, file: usize, out: &mut Vec<Change>) {
        let eye = if file == 0 {
            &self.token
        } else {
            &self.session
        };
        if self.told[file] != eye.taken || eye.taken.is_none() {
            self.told[file] = eye.taken;
            out.push(Change::Unreadable(["token", "session"][file]));
        }
    }

    fn session_moved(&mut self, out: &mut Vec<Change>) {
        match hsauth::peek_session(&self.session.path) {
            // gone since the look: the login in hand stays
            Ok(None) => {}
            Ok(Some(s)) if self.hs.as_ref() == Some(&s) => {}
            Ok(Some(s)) => {
                self.hs = Some(s.clone());
                out.push(Change::Heatsync(s));
            }
            Err(()) => self.unreadable(1, out),
        }
    }
}

/// the files in the settings folder, watched from now on; what comes is what the app should take in. none when
/// there is no settings folder to look in.
pub(crate) fn watch() -> Option<Receiver<Change>> {
    let (token, session) = (tokens::path()?, hsauth::session_path()?);
    let mut tracker = Tracker::new(token, session, crate::config::auth_env());
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("logins".into())
        .spawn(move || loop {
            std::thread::sleep(LOOK);
            for c in tracker.look() {
                if tx.send(c).is_err() {
                    return; // the app is gone
                }
            }
        })
        .ok()?;
    Some(rx)
}

#[cfg(test)]
#[path = "livelogin_tests.rs"]
mod tests;
