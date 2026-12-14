//! `HEATSYNC_FB_METER=<file>`: a thread looks at the painted emotes' check pixels
//! ~2000 times a second and appends one line per second —
//! `watched=<placements> samples=<looks> missing=<looks with an emote's pixels
//! gone> longest_us=<longest gap> repairs=<placements repainted>` — so "no
//! flash" is a number read off the real screen, not an impression. off (and
//! free, no thread) when the variable is unset.

use std::fs::File;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::fbdev::Dev;

/// one pixel to look at: where, and the bytes it should hold.
pub type Check = (u64, [u8; 4]);

struct Shared {
    watch: Mutex<Vec<Vec<Check>>>,
    repairs: AtomicU64,
}

pub struct Meter {
    shared: Arc<Shared>,
}

impl Meter {
    pub fn from_env(dev: Arc<dyn Dev>, bpp: usize) -> Option<Meter> {
        let file = File::create(std::env::var_os("HEATSYNC_FB_METER")?).ok()?;
        let shared = Arc::new(Shared {
            watch: Mutex::new(Vec::new()),
            repairs: AtomicU64::new(0),
        });
        let theirs = Arc::clone(&shared);
        thread::spawn(move || run(theirs, dev, bpp, file));
        Some(Meter { shared })
    }

    /// what is on screen now: one list of check pixels per placement.
    pub fn watch(&self, groups: Vec<Vec<Check>>) {
        if let Ok(mut w) = self.shared.watch.lock() {
            *w = groups;
        }
    }

    pub fn repaired(&self, n: usize) {
        self.shared.repairs.fetch_add(n as u64, Ordering::Relaxed);
    }
}

/// does any watched placement have pixels other than the ones it was painted with?
pub fn any_missing(dev: &dyn Dev, bpp: usize, groups: &[Vec<Check>]) -> bool {
    groups.iter().any(|g| {
        g.iter().any(|(off, want)| {
            let mut got = [0u8; 4];
            // a read that fails says nothing about the pixels
            dev.read_at(&mut got[..bpp], *off).is_ok() && got[..bpp] != want[..bpp]
        })
    })
}

#[derive(Default)]
struct Window {
    watched: usize,
    samples: u64,
    missing: u64,
    longest_us: u64,
}

impl Window {
    fn line(&self, repairs: u64) -> String {
        format!(
            "watched={} samples={} missing={} longest_us={} repairs={}",
            self.watched, self.samples, self.missing, self.longest_us, repairs
        )
    }
}

fn run(shared: Arc<Shared>, dev: Arc<dyn Dev>, bpp: usize, mut file: File) {
    let mut win = Window::default();
    let mut since = Instant::now();
    let mut gap: Option<Instant> = None;
    // the painter dropped its handle: stop looking
    while Arc::strong_count(&shared) > 1 {
        thread::sleep(Duration::from_micros(500));
        let missing = {
            let Ok(w) = shared.watch.lock() else { return };
            win.watched = win.watched.max(w.len());
            any_missing(dev.as_ref(), bpp, &w)
        };
        win.samples += 1;
        match (missing, gap) {
            (true, None) => gap = Some(Instant::now()),
            (false, Some(t)) => {
                win.longest_us = win.longest_us.max(t.elapsed().as_micros() as u64);
                gap = None;
            }
            _ => {}
        }
        win.missing += u64::from(missing);
        if since.elapsed() >= Duration::from_secs(1) {
            if let Some(t) = gap {
                win.longest_us = win.longest_us.max(t.elapsed().as_micros() as u64);
            }
            let repairs = shared.repairs.swap(0, Ordering::Relaxed);
            let _ = writeln!(file, "{}", win.line(repairs));
            win = Window::default();
            since = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::fbdev::MemDev;

    #[test]
    fn missing_pixels_are_seen_and_intact_ones_are_not() {
        let dev = MemDev::new(64);
        dev.write_at(&[9, 9, 9, 0], 8).unwrap();
        let groups = vec![vec![(8u64, [9u8, 9, 9, 0])]];
        assert!(!any_missing(&dev, 4, &groups));
        dev.write_at(&[0, 0, 0, 0], 8).unwrap();
        assert!(any_missing(&dev, 4, &groups));
        // only the bytes a pixel really has are compared
        dev.write_at(&[9, 9, 9, 7], 8).unwrap();
        assert!(!any_missing(&dev, 3, &groups));
    }

    #[test]
    fn a_window_reads_as_one_line_of_numbers() {
        let w = Window {
            watched: 4,
            samples: 2000,
            missing: 3,
            longest_us: 1500,
        };
        assert_eq!(
            w.line(2),
            "watched=4 samples=2000 missing=3 longest_us=1500 repairs=2"
        );
    }
}
