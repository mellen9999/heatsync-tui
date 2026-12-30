//! a picture that failed to load is asked for again later, a few times: a network blip at start-up
//! (a laptop waking, wifi coming back) must not leave an emote a word for the whole session. one
//! that keeps failing (gone from its cdn, not a picture at all) costs nothing after the last try.
//!
//! when another picture loads, the network is up: the ones waiting are asked for at once instead of
//! at the end of their wait, each at most once more after its scheduled tries are spent.
//!
//! a heatsync upload is on a faster clock: a new emote is advertised seconds (sometimes a minute) before the cdn
//! mirror has its file, so its first load answers 404. its tries are 2s, 5s, 15s, 45s, then the slow ones, and
//! another picture loading does not hurry them (time is what the mirror needs, not the network).

use std::time::{Duration, Instant};

/// the wait before each new try, after the first, second and third failure.
const WAITS: [Duration; 3] = [
    Duration::from_secs(20),
    Duration::from_secs(120),
    Duration::from_secs(600),
];

/// the same for a heatsync upload: four quick tries for a file the mirror has not synced yet, then slower ones that
/// run to about 15 minutes in all (a failed upload younger than that is never written off).
const OWN_WAITS: [Duration; 7] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(45),
    Duration::from_secs(120),
    Duration::from_secs(240),
    Duration::from_secs(480),
];

/// the starts of an address of a heatsync upload (the site's own and its cdn mirror).
const OWN_UPLOADS: [&str; 2] = [
    "https://cdn.heatsync.org/uploads/",
    "https://heatsync.org/uploads/",
];

/// the original file on our own server behind a heatsync upload's address (the site's or its cdn mirror's, the
/// smaller `-1x`..`-4x` sizes included): `https://heatsync.org/uploads/<id>.<ext>`. the cdn copies arrive minutes
/// after the upload, the original is on our server at once. `None` for any other address.
pub fn origin_of(url: &str) -> Option<String> {
    let name = OWN_UPLOADS.iter().find_map(|p| url.strip_prefix(p))?;
    let name = name.split(['?', '#']).next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    let id = match stem.rsplit_once('-') {
        Some((id, "1x" | "2x" | "3x" | "4x")) => id,
        _ => stem,
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    (ok(id) && ok(ext)).then(|| format!("https://heatsync.org/uploads/{id}.{ext}"))
}

/// the originals our own server answered 404 for: taken down, final. bounded.
static GONE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
const GONE_CAP: usize = 512;

/// our own server has no file at this original: never asked for again this run.
pub fn note_gone(original: &str) {
    if let Ok(mut g) = GONE.lock() {
        if !g.iter().any(|o| o == original) {
            if g.len() >= GONE_CAP {
                g.remove(0);
            }
            g.push(original.to_string());
        }
    }
}

/// does this picture key hold an upload our own server has no file for?
fn holds_gone(key: &str) -> bool {
    let Ok(g) = GONE.lock() else { return false };
    !g.is_empty()
        && key
            .split('\n')
            .filter_map(origin_of)
            .any(|o| g.contains(&o))
}

/// does a picture's cache key hold a heatsync upload? a key is one address per line (a stack's layers, a run of
/// badges), maybe with a tag after; any layer of ours counts.
pub fn holds_own_upload(key: &str) -> bool {
    key.split('\n')
        .any(|l| OWN_UPLOADS.iter().any(|p| l.starts_with(p)))
}

/// a load that failed: when, and how many times it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed {
    at: Instant,
    fails: u8,
    /// another picture loaded since: ask again now, wait or no wait.
    eager: bool,
    /// the waits this picture is on, by how many times it has failed.
    waits: &'static [Duration],
    /// true for a heatsync upload: only its clock hurries it, until its scheduled tries are spent.
    clock_only: bool,
}

impl Failed {
    /// a load that had failed `before` times failed again at `now`.
    pub fn again(before: u8, now: Instant) -> Failed {
        Failed {
            at: now,
            fails: before.saturating_add(1),
            eager: false,
            waits: &WAITS,
            clock_only: false,
        }
    }

    /// as [`Failed::again`], for the picture under `key`: a heatsync upload is on the quick clock.
    pub fn again_for(key: &str, before: u8, now: Instant) -> Failed {
        if holds_gone(key) {
            return Failed::for_good(now);
        }
        let mut f = Failed::again(before, now);
        if holds_own_upload(key) {
            f.waits = &OWN_WAITS;
            f.clock_only = true;
        }
        f
    }

    /// never asked again (the loader is gone).
    pub fn for_good(now: Instant) -> Failed {
        Failed {
            at: now,
            fails: u8::MAX,
            eager: false,
            waits: &WAITS,
            clock_only: false,
        }
    }

    /// a picture loaded, so the network is up: this one is due now. one that has already had that extra
    /// try past its schedule, or is gone for good, stays as it is.
    pub fn wake(&mut self) {
        let spent = self.waits.len() as u8 + 1;
        let on_the_clock = self.clock_only && usize::from(self.fails) <= self.waits.len();
        self.eager = self.fails <= spent && !on_the_clock;
    }

    /// `Some(failures so far)` once a new try is due at `now`; `None` while it waits, or for good.
    pub fn due(&self, now: Instant) -> Option<u8> {
        if self.eager {
            return Some(self.fails);
        }
        let wait = self.waits.get(usize::from(self.fails).checked_sub(1)?)?;
        (now.saturating_duration_since(self.at) >= *wait).then_some(self.fails)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_load_is_tried_again_later_and_then_left_alone() {
        let t0 = Instant::now();
        let f = Failed::again(0, t0);
        assert_eq!(f.due(t0), None, "not at once");
        assert_eq!(f.due(t0 + WAITS[0]), Some(1));
        let f = Failed::again(1, t0);
        assert_eq!(f.due(t0 + WAITS[0]), None, "each wait is longer");
        assert_eq!(f.due(t0 + WAITS[1]), Some(2));
        assert_eq!(Failed::again(2, t0).due(t0 + WAITS[2]), Some(3));
        // the last try failed: never again
        let f = Failed::again(3, t0);
        assert_eq!(f.due(t0 + Duration::from_secs(86_400)), None);
        assert_eq!(Failed::for_good(t0).due(t0 + WAITS[2]), None);
    }

    #[test]
    fn a_loaded_picture_wakes_the_failed_ones_once_past_their_schedule() {
        let t0 = Instant::now();
        // mid-schedule: due at once, and the count carries on
        let mut f = Failed::again(0, t0);
        f.wake();
        assert_eq!(f.due(t0), Some(1));
        let mut f = Failed::again(2, t0);
        f.wake();
        assert_eq!(f.due(t0), Some(3));
        // schedule spent (3 tries failed): one more try on a wake, and then no more
        let mut f = Failed::again(3, t0);
        assert_eq!(f.due(t0 + Duration::from_secs(86_400)), None);
        f.wake();
        assert_eq!(f.due(t0), Some(4));
        let mut f = Failed::again(4, t0);
        f.wake();
        assert_eq!(
            f.due(t0 + Duration::from_secs(86_400)),
            None,
            "already had it"
        );
        // gone for good stays gone
        let mut f = Failed::for_good(t0);
        f.wake();
        assert_eq!(f.due(t0), None);
    }

    const UP: &str = "https://cdn.heatsync.org/uploads/abc.webp";

    #[test]
    fn a_heatsync_upload_is_asked_at_2s_5s_15s_45s_then_slowly_then_left_alone() {
        let t0 = Instant::now();
        let secs = |s| Duration::from_secs(s);
        for (before, wait) in [
            (0, 2),
            (1, 5),
            (2, 15),
            (3, 45),
            (4, 120),
            (5, 240),
            (6, 480),
        ] {
            let f = Failed::again_for(UP, before, t0);
            assert_eq!(f.due(t0 + secs(wait) - Duration::from_millis(1)), None);
            assert_eq!(f.due(t0 + secs(wait)), Some(before + 1), "after {wait}s");
        }
        assert_eq!(
            Failed::again_for(UP, 7, t0).due(t0 + Duration::from_secs(86_400)),
            None
        );
    }

    #[test]
    fn only_our_own_addresses_are_on_the_quick_clock() {
        let t0 = Instant::now();
        for key in [
            UP,
            "https://heatsync.org/uploads/a.webp",
            "https://cdn.7tv.app/emote/x/1x.webp\nhttps://cdn.heatsync.org/uploads/o.webp\n#w",
        ] {
            assert!(holds_own_upload(key), "{key}");
            assert_eq!(
                Failed::again_for(key, 0, t0).due(t0 + WAITS[0] / 10),
                Some(1)
            );
        }
        for key in [
            "https://cdn.7tv.app/emote/x/1x.webp",
            "https://cdn.heatsync.org/emotes/a.webp",
            "https://cdn.heatsync.org.evil.test/uploads/a.webp",
            "u/Blip",
        ] {
            assert!(!holds_own_upload(key), "{key}");
            assert_eq!(Failed::again_for(key, 0, t0).due(t0 + WAITS[0] / 10), None);
            assert_eq!(Failed::again_for(key, 0, t0), Failed::again(0, t0));
        }
    }

    #[test]
    fn another_picture_loading_does_not_spend_an_uploads_quick_tries() {
        let t0 = Instant::now();
        for before in 0..7 {
            let mut f = Failed::again_for(UP, before, t0);
            f.wake();
            assert_eq!(
                f.due(t0),
                None,
                "failure {}: time is what it needs",
                before + 1
            );
        }
        // the schedule spent: one more try on a wake, as for any picture, and no more
        let mut f = Failed::again_for(UP, 7, t0);
        f.wake();
        assert_eq!(f.due(t0), Some(8));
        let mut f = Failed::again_for(UP, 8, t0);
        f.wake();
        assert_eq!(f.due(t0 + Duration::from_secs(86_400)), None);
    }

    #[test]
    fn the_original_on_our_server_stands_behind_every_copy_of_an_upload() {
        let o = Some("https://heatsync.org/uploads/abc_1-Z.webp".to_string());
        for u in [
            "https://cdn.heatsync.org/uploads/abc_1-Z.webp",
            "https://cdn.heatsync.org/uploads/abc_1-Z-2x.webp",
            "https://heatsync.org/uploads/abc_1-Z-1x.webp",
            "https://cdn.heatsync.org/uploads/abc_1-Z-4x.webp?v=2",
            "https://heatsync.org/uploads/abc_1-Z.webp",
        ] {
            assert_eq!(origin_of(u), o, "{u}");
        }
        for u in [
            "https://cdn.7tv.app/emote/x/1x.webp",
            "https://cdn.heatsync.org/emotes/a.webp",
            "https://cdn.heatsync.org.evil.test/uploads/a.webp",
            "https://cdn.heatsync.org/uploads/a/b.webp",
            "https://cdn.heatsync.org/uploads/.webp",
        ] {
            assert_eq!(origin_of(u), None, "{u}");
        }
    }

    #[test]
    fn an_upload_our_own_server_has_no_file_for_is_never_asked_again() {
        let t0 = Instant::now();
        let gone = "https://cdn.heatsync.org/uploads/taken_down_1230-2x.webp";
        let other = "https://cdn.heatsync.org/uploads/still_here_1230.webp";
        assert_eq!(
            Failed::again_for(gone, 0, t0).due(t0 + Duration::from_secs(1)),
            None
        );
        note_gone("https://heatsync.org/uploads/taken_down_1230.webp");
        assert_eq!(
            Failed::again_for(gone, 0, t0).due(t0 + Duration::from_secs(86_400)),
            None,
            "final"
        );
        let mut f = Failed::again_for(gone, 0, t0);
        f.wake();
        assert_eq!(f.due(t0 + Duration::from_secs(86_400)), None);
        assert_eq!(
            Failed::again_for(other, 0, t0).due(t0 + Duration::from_secs(2)),
            Some(1),
            "another upload keeps its clock"
        );
    }
}
