//! chat logs on this machine, as the desktop app keeps them: off until `chat_logs=on`. every live line of
//! every open channel is appended to `<settings folder>/logs/<platform>/<channel>/<yyyy-mm-dd>.log` as
//! `[hh:mm:ss] name: text`, local only, never sent anywhere. whispers, dms and the app's own notes are
//! never logged; the demo writes into its throwaway folder. read one with any pager: `less <file>`.
//!
//! the screen only builds a line and hands it to a thread of its own (a bounded queue: a full one drops the
//! line rather than stall a frame). the thread writes in batches, nothing waits more than 2s, and it sleeps
//! on the queue, so idle costs nothing. a write that fails is said once and logging stops until the switch
//! is turned off and on. the folders are owner-only (0700), the files too (0600).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use heatsync_core::i18n::trf;
use heatsync_core::{Message, Platform};

/// nothing waits longer than this to reach the disk.
const BATCH: Duration = Duration::from_secs(2);
/// lines waiting for the thread; a stalled disk drops the rest instead of growing.
const QUEUE: usize = 8192;
/// a channel folder is at most this many characters, a logged line keeps this many of a message.
const MAX_CHAN: usize = 64;
const MAX_LINE: usize = 1200;

/// one line on its way to a file.
struct Entry {
    platform: &'static str,
    chan: String,
    day: String,
    line: String,
}

#[derive(Default)]
pub(crate) struct ChatLog {
    tx: Option<SyncSender<Entry>>,
    /// a failed write's words, said once by [`ChatLog::trouble`].
    fail: Arc<Mutex<Option<String>>>,
    /// a line was dropped because the queue was full: said once, cleared when the writer catches up.
    behind: Arc<AtomicBool>,
    said_behind: bool,
}

impl ChatLog {
    /// the switch: on starts a writer, off lets it write what it holds and end.
    pub(crate) fn set(&mut self, on: bool) {
        if !on {
            self.tx = None;
        } else if self.tx.is_none() {
            if let Some(root) = crate::config::dir().map(|d| d.join("logs")) {
                self.tx = start(root, Arc::clone(&self.fail), Arc::clone(&self.behind));
            }
        }
    }

    pub(crate) fn on(&self) -> bool {
        self.tx.is_some()
    }

    /// one live line of a channel. off costs one branch.
    pub(crate) fn log(&self, chan: &str, m: &Message, now_secs: u64) {
        let Some(tx) = &self.tx else { return };
        let Some(line) = text(m, now_secs) else {
            return;
        };
        let e = Entry {
            platform: word(m.platform),
            chan: chan_dir(chan),
            day: crate::clock::local_day(now_secs),
            line,
        };
        if let Err(TrySendError::Full(_)) = tx.try_send(e) {
            self.behind.store(true, Ordering::Relaxed);
        }
    }

    /// what went wrong since last asked, once: a failed write (logging has stopped) or a full queue.
    pub(crate) fn trouble(&mut self) -> Option<String> {
        if let Some(why) = self.fail.lock().ok().and_then(|mut f| f.take()) {
            self.tx = None;
            return Some(trf("chatlog.failed", &[("why", &why)]));
        }
        let behind = self.behind.load(Ordering::Relaxed);
        let say = behind && !self.said_behind;
        self.said_behind = behind;
        say.then(|| heatsync_core::i18n::tr("chatlog.behind").to_string())
    }
}

fn word(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

/// the folder a channel gets: letters, digits, `_` and `-` stay, everything else (`/`, `.`, NUL, spaces)
/// becomes `_`, so it can't climb out of the logs folder or hide; never empty. a windows device name
/// (con, nul, com1…) gets a `~` after it, a character no other name ends in.
pub(crate) fn chan_dir(chan: &str) -> String {
    let s: String = chan
        .chars()
        .take(MAX_CHAN)
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .to_lowercase();
    let b = s.as_bytes();
    let device = matches!(s.as_str(), "con" | "prn" | "aux" | "nul")
        || (b.len() == 4
            && (s.starts_with("com") || s.starts_with("lpt"))
            && matches!(b[3], b'1'..=b'9'));
    match () {
        _ if s.is_empty() => "_".into(),
        _ if device => s + "~",
        _ => s,
    }
}

/// any text as one line: control characters, line breaks and the marks that reorder text become visible
/// escapes, and a very long one is cut.
fn escape(text: &str, out: &mut String) {
    for (n, c) in text.chars().enumerate() {
        if n >= MAX_LINE {
            out.push('…');
            return;
        }
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control()
                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
}

/// `[hh:mm:ss] name: text`, a stream event or notice as its words alone; None for the app's own notes
/// and for what nobody said.
pub(crate) fn text(m: &Message, now_secs: u64) -> Option<String> {
    if m.extra.local {
        return None;
    }
    let secs = if m.extra.ts > 0 { m.extra.ts } else { now_secs };
    let (h, mi) = crate::clock::hhmm(secs);
    let mut out = format!("[{h:02}:{mi:02}:{:02}] ", crate::clock::sec_of(secs));
    match &m.note {
        Some(n) => {
            if n.what.is_empty() && m.text.is_empty() {
                return None;
            }
            if !m.user.is_empty() {
                escape(&m.user, &mut out);
                out.push(' ');
            }
            escape(&n.what, &mut out);
            if !m.text.is_empty() {
                out.push_str(" | ");
                escape(&m.text, &mut out);
            }
        }
        None => {
            if m.user.is_empty() && m.text.is_empty() {
                return None;
            }
            escape(&m.user, &mut out);
            out.push_str(if m.extra.action { " " } else { ": " });
            escape(&m.text, &mut out);
        }
    }
    out.push('\n');
    Some(out)
}

fn start(
    root: PathBuf,
    fail: Arc<Mutex<Option<String>>>,
    behind: Arc<AtomicBool>,
) -> Option<SyncSender<Entry>> {
    let (tx, rx) = sync_channel(QUEUE);
    std::thread::Builder::new()
        .name("chat-log".into())
        .spawn(move || run(&rx, &root, &fail, &behind))
        .ok()?;
    Some(tx)
}

fn run(rx: &Receiver<Entry>, root: &Path, fail: &Mutex<Option<String>>, behind: &AtomicBool) {
    let mut pending: Vec<Entry> = Vec::new();
    let mut due: Option<Instant> = None;
    loop {
        let got = match due {
            None => {
                // about to wait on an empty queue: caught up, so a later overflow is news again
                behind.store(false, Ordering::Relaxed);
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            }
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
        };
        let end = matches!(got, Err(RecvTimeoutError::Disconnected));
        if let Ok(e) = got {
            due.get_or_insert_with(|| Instant::now() + BATCH);
            pending.push(e);
            // a burst is written early, so what waits stays small
            if pending.len() < QUEUE {
                continue;
            }
        }
        if let Err(e) = write(root, &mut pending) {
            if let Ok(mut f) = fail.lock() {
                *f = Some(e.kind().to_string());
            }
            return;
        }
        due = None;
        if end {
            return;
        }
    }
}

/// one append per file: the lines of a file stay in the order they came.
fn write(root: &Path, all: &mut Vec<Entry>) -> std::io::Result<()> {
    all.sort_by(|a, b| (a.platform, &a.chan, &a.day).cmp(&(b.platform, &b.chan, &b.day)));
    let mut i = 0;
    while i < all.len() {
        let k = (all[i].platform, &all[i].chan, &all[i].day);
        let n = all[i..]
            .iter()
            .take_while(|e| (e.platform, &e.chan, &e.day) == k)
            .count();
        let dir = root.join(k.0).join(k.1);
        private_dir(&dir)?;
        let mut f = private_file(&dir.join(format!("{}.log", k.2)))?;
        let buf: String = all[i..i + n].iter().map(|e| e.line.as_str()).collect();
        f.write_all(buf.as_bytes())?;
        i += n;
    }
    all.clear();
    Ok(())
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

fn private_file(p: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(user: &str, text: &str) -> Message {
        let mut m = crate::feed::note_row(Platform::Twitch, "");
        (m.note, m.extra.local, m.user, m.text) = (None, false, user.into(), text.into());
        m.extra.ts = 1_766_016_005;
        m
    }

    #[test]
    fn a_line_is_one_line_with_its_time_and_hostile_text_shows_as_escapes() {
        let t = text(&said("bob", "hi\nthere\u{202e}x"), 0).unwrap();
        assert!(t.ends_with("] bob: hi\\nthere\\u{202e}x\n"), "{t}");
        assert_eq!(t.matches('\n').count(), 1);
        assert!(t.starts_with('[') && t[1..9].bytes().filter(|b| *b == b':').count() == 2);
        let mut me = said("bob", "waves");
        me.extra.action = true;
        assert!(text(&me, 0).unwrap().ends_with("] bob waves\n"));
        // the app's own notes are not chat
        assert_eq!(
            text(&crate::feed::note_row(Platform::Twitch, "saved"), 0),
            None
        );
    }

    #[test]
    fn a_channel_folder_cannot_climb_out_or_hide() {
        assert_eq!(chan_dir("../../etc"), "______etc");
        assert_eq!(chan_dir("X_7"), "x_7");
        assert_eq!(chan_dir(""), "_");
        assert_eq!(chan_dir("nul"), "nul~");
        assert_eq!(chan_dir("com1"), "com1~");
    }

    #[test]
    fn the_writer_appends_owner_only_day_files_and_ends_when_switched_off() {
        let root = crate::config::own_test_dir();
        let fail = Arc::new(Mutex::new(None));
        let tx = start(root.clone(), Arc::clone(&fail), Arc::default()).unwrap();
        for w in ["one", "two"] {
            tx.send(Entry {
                platform: "kick",
                chan: "room".into(),
                day: "2026-12-18".into(),
                line: format!("{w}\n"),
            })
            .unwrap();
        }
        drop(tx);
        let file = root.join("kick/room/2026-12-18.log");
        let deadline = Instant::now() + Duration::from_secs(10);
        while std::fs::read_to_string(&file).unwrap_or_default() != "one\ntwo\n" {
            assert!(Instant::now() < deadline, "the writer flushed on close");
            std::thread::sleep(Duration::from_millis(20));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(&root.join("kick/room")), 0o700);
        }
        assert!(fail.lock().unwrap().is_none());
        std::fs::remove_dir_all(root).ok();
    }
}
