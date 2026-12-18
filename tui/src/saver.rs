//! the writer thread for what the screen saves (the settings, the sent-line history). a save on the
//! drawing thread ends in an fsync, and on a busy disk that took seconds with every key dead. here the
//! screen hands the file over and goes on; one thread writes. a newer save of the same file replaces one
//! still waiting (last write wins), a write goes through a temp file and a rename like every other save,
//! and [`flush`] waits for the thread to be empty so a quit loses nothing.

use std::sync::{Arc, Condvar, Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct State {
    /// waiting saves, oldest first, one per key.
    waiting: Vec<(String, Job)>,
    /// a save is being written right now.
    busy: bool,
    started: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Saver {
    at: Arc<(Mutex<State>, Condvar)>,
}

impl Saver {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.at.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// queue `job` under `key`: one already waiting under the same key is dropped for it. never blocks
    /// on the disk.
    pub(crate) fn submit(&self, key: String, job: Job) {
        let first = {
            let mut s = self.lock();
            match s.waiting.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = job,
                None => s.waiting.push((key, job)),
            }
            !std::mem::replace(&mut s.started, true)
        };
        if first {
            // the thread starts with the first save and ends with the program
            let me = self.clone();
            if std::thread::Builder::new()
                .name("saver".into())
                .spawn(move || me.work())
                .is_err()
            {
                // no thread to be had: the save is written here, as it always was, and never left
                // waiting for a writer that does not exist (a quit would wait on it for good)
                let jobs = std::mem::take(&mut self.lock().waiting);
                self.lock().started = false;
                for (_, job) in jobs {
                    job();
                }
            }
        }
        self.at.1.notify_all();
    }

    fn work(&self) {
        loop {
            // one at a time: whatever is still waiting stays replaceable by a newer save
            let job = {
                let mut s = self.lock();
                while s.waiting.is_empty() {
                    s = self.at.1.wait(s).unwrap_or_else(|e| e.into_inner());
                }
                s.busy = true;
                s.waiting.remove(0).1
            };
            job();
            self.lock().busy = false;
            self.at.1.notify_all();
        }
    }

    /// wait until nothing is waiting and nothing is being written.
    pub(crate) fn flush(&self) {
        let mut s = self.lock();
        while !s.waiting.is_empty() || s.busy {
            s = self.at.1.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// the one saver of this program.
pub(crate) fn global() -> &'static Saver {
    static G: OnceLock<Saver> = OnceLock::new();
    G.get_or_init(Saver::default)
}

/// wait for every save handed over so far to be on the disk (the end of the program).
pub(crate) fn flush() {
    global().flush();
}

/// test only: a disk that stops answering. while the guard lives, every write under `dir` waits (up to
/// 5s, so a test that blocks on it fails and does not hang).
#[cfg(test)]
pub(crate) mod stall {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    static STUCK: Mutex<Vec<(PathBuf, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

    pub(crate) struct Stuck(Arc<AtomicBool>);

    pub(crate) fn disk(dir: &Path) -> Stuck {
        let on = Arc::new(AtomicBool::new(true));
        STUCK
            .lock()
            .unwrap()
            .push((dir.to_path_buf(), Arc::clone(&on)));
        Stuck(on)
    }

    impl Drop for Stuck {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    /// called by a write, before it touches the disk.
    pub(crate) fn wait_if_stuck(p: &Path) {
        let on = STUCK
            .lock()
            .unwrap()
            .iter()
            .find(|(d, f)| p.starts_with(d) && f.load(Ordering::SeqCst))
            .map(|(_, f)| Arc::clone(f));
        let t = Instant::now();
        while on.as_ref().is_some_and(|f| f.load(Ordering::SeqCst))
            && t.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, sync_channel};
    use std::time::{Duration, Instant};

    #[test]
    fn a_slow_write_never_holds_the_caller() {
        let s = Saver::default();
        let (held_tx, held_rx) = sync_channel::<()>(0);
        let (done_tx, done_rx) = channel::<&str>();
        let d = done_tx.clone();
        let t = Instant::now();
        s.submit(
            "a".into(),
            Box::new(move || {
                let _ = held_rx.recv_timeout(Duration::from_secs(10));
                let _ = d.send("first");
            }),
        );
        for i in 0..50 {
            let d = done_tx.clone();
            s.submit(
                "b".into(),
                Box::new(move || {
                    let _ = d.send(if i == 49 { "last" } else { "stale" });
                }),
            );
        }
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "submit waited on the disk"
        );
        held_tx.send(()).unwrap();
        s.flush();
        let got: Vec<&str> = done_rx.try_iter().collect();
        assert_eq!(got, ["first", "last"], "last write wins, in order");
    }

    #[test]
    fn flush_waits_for_the_write_in_hand() {
        let s = Saver::default();
        let (tx, rx) = channel::<()>();
        let (go_tx, go_rx) = channel::<()>();
        s.submit(
            "a".into(),
            Box::new(move || {
                let _ = tx.send(());
                let _ = go_rx.recv_timeout(Duration::from_millis(300));
            }),
        );
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // it is out of the queue and still writing
        let t = Instant::now();
        s.flush();
        drop(go_tx);
        assert!(
            t.elapsed() >= Duration::from_millis(250),
            "flush returned mid-write"
        );
    }
}
