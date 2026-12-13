//! channels whose event lines (went live, switched game, went offline) are hidden on this machine, for
//! someone with no heatsync login: `~/.config/heatsync/hidden-events`, one `platform<TAB>channel` a line. with a
//! login the account holds the list and the server applies it (`eventhide.rs`); here the terminal applies it
//! itself, to what arrives and to what is already drawn.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use heatsync_core::Platform;

/// the most channels one machine hides (the follow list's own cap: nobody hides more than they follow).
pub const CAP: usize = heatsync_core::localfollows::CAP;
/// a file bigger than this is not ours; it reads as empty.
const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hidden {
    // (platform id, lowercase channel): ordered, so the file is the same every time
    set: BTreeSet<(&'static str, String)>,
}

/// a channel name as one clean lowercase word, or nothing for what could not be a name.
fn clean(channel: &str) -> Option<String> {
    let c = channel.trim().trim_start_matches('@').to_lowercase();
    (!c.is_empty() && c.len() <= 100 && !c.chars().any(|ch| ch.is_control() || ch.is_whitespace()))
        .then_some(c)
}

impl Hidden {
    pub fn has(&self, platform: Platform, channel: &str) -> bool {
        clean(channel).is_some_and(|c| self.set.contains(&(platform.id(), c)))
    }

    /// true = it is hidden now and was not before (false: already hidden, full, or not a channel).
    pub fn add(&mut self, platform: Platform, channel: &str) -> bool {
        match clean(channel) {
            Some(c) if self.set.len() < CAP => self.set.insert((platform.id(), c)),
            _ => false,
        }
    }

    /// true = it was hidden and is not now.
    pub fn remove(&mut self, platform: Platform, channel: &str) -> bool {
        clean(channel).is_some_and(|c| self.set.remove(&(platform.id(), c)))
    }

    /// every hidden channel, in the file's order.
    pub fn list(&self) -> Vec<(Platform, String)> {
        self.set
            .iter()
            .filter_map(|(p, c)| Platform::from_id(p).map(|p| (p, c.clone())))
            .collect()
    }

    pub fn parse(text: &str) -> Hidden {
        let mut h = Hidden::default();
        for line in text.lines() {
            if let Some((p, c)) = line.split_once('\t') {
                if let Some(p) = Platform::from_id(p.trim()) {
                    h.add(p, c);
                }
            }
        }
        h
    }

    pub fn render(&self) -> String {
        self.set
            .iter()
            .map(|(p, c)| format!("{p}\t{c}\n"))
            .collect()
    }
}

/// tests never reach the real file: they give a path of their own to the `_at` functions.
fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join("hidden-events"))
}

pub fn read_at(p: &Path) -> Hidden {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Hidden::default();
    }
    std::fs::read(p).map_or_else(
        |_| Hidden::default(),
        |b| Hidden::parse(&String::from_utf8_lossy(&b)),
    )
}

pub fn load() -> Hidden {
    path().map_or_else(Hidden::default, |p| read_at(&p))
}

pub fn write_at(p: &Path, h: &Hidden) -> std::io::Result<()> {
    crate::usagestore::write_atomic(p, &h.render())
}

/// the list, kept (the real file only on a live run; the caller says which). an empty list removes the
/// file, so a person who hides nothing leaves nothing behind.
pub fn save(h: &Hidden) {
    if let Some(p) = path() {
        keep_at(&p, h);
    }
}

/// the list at `p`: an empty one removes the file; a write that fails is told to the person (the choice is
/// only on this run's list until it is kept).
fn keep_at(p: &Path, h: &Hidden) {
    if h.set.is_empty() {
        let _ = std::fs::remove_file(p);
    } else if let Err(e) = write_at(p, h) {
        crate::config::save_failed("hidden-events", &e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_hidden_in_any_case_on_its_own_platform_only() {
        let mut h = Hidden::default();
        assert!(h.add(Platform::Twitch, "@Amy "));
        assert!(!h.add(Platform::Twitch, "amy"), "already hidden");
        assert!(h.has(Platform::Twitch, "AMY"));
        assert!(
            !h.has(Platform::Kick, "amy"),
            "kick's amy is another channel"
        );
        assert!(h.add(Platform::Kick, "amy"));
        assert!(!h.add(Platform::Twitch, "has space"));
        assert!(!h.add(Platform::Twitch, ""));
        assert!(!h.has(Platform::Twitch, ""));
    }

    #[test]
    fn a_channel_can_be_taken_back_and_the_list_names_what_is_left() {
        let mut h = Hidden::default();
        h.add(Platform::Twitch, "amy");
        h.add(Platform::Kick, "bob");
        assert!(
            !h.remove(Platform::Kick, "amy"),
            "kick's amy was never hidden"
        );
        assert!(h.remove(Platform::Twitch, "AMY"));
        assert!(!h.remove(Platform::Twitch, "amy"));
        assert_eq!(h.list(), vec![(Platform::Kick, "bob".to_string())]);
    }

    #[test]
    fn the_file_round_trips_and_drops_what_is_not_ours() {
        let mut h = Hidden::default();
        h.add(Platform::Twitch, "amy");
        h.add(Platform::Kick, "bob");
        assert_eq!(Hidden::parse(&h.render()), h);
        let g = Hidden::parse(
            "twitch\tamy\n\nnonsense\nmyspace\tx\nkick\tbob\ntwitch\tamy\ntwitch\ta b\n",
        );
        assert_eq!(g, h);
        assert_eq!(h.render(), "kick\tbob\ntwitch\tamy\n", "in a fixed order");
    }

    #[test]
    fn the_list_stops_at_the_cap() {
        let mut h = Hidden::default();
        for i in 0..CAP {
            assert!(h.add(Platform::Twitch, &format!("c{i}")));
        }
        assert!(!h.add(Platform::Twitch, "one-too-many"));
        let text: String = (0..CAP + 40).map(|i| format!("twitch\tc{i}\n")).collect();
        assert_eq!(Hidden::parse(&text).set.len(), CAP);
    }

    #[test]
    fn a_missing_oversized_or_hostile_file_is_an_empty_list_and_a_write_is_private() {
        let d = std::env::temp_dir().join(format!("hs-lh-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(read_at(&d.join("nope")), Hidden::default());
        let big = d.join("big");
        std::fs::write(&big, "twitch\tx\n".repeat(20_000)).unwrap();
        assert_eq!(read_at(&big), Hidden::default());
        let odd = d.join("odd");
        std::fs::write(&odd, [0xff, 0xfe, b'\n', b't', b'w']).unwrap();
        assert_eq!(read_at(&odd), Hidden::default());
        let mut h = Hidden::default();
        h.add(Platform::Twitch, "amy");
        let out = d.join("hidden-events");
        write_at(&out, &h).unwrap();
        assert_eq!(read_at(&out), h);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&out).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }
    /// a path that cannot be written: its folder is a file.
    fn unwritable(tag: &str) -> std::path::PathBuf {
        let f = std::env::temp_dir().join(format!("hs-unwritable-{tag}-{}", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        f.join("list")
    }

    #[test]
    fn a_hidden_channel_that_could_not_be_kept_is_told() {
        let mut h = Hidden::default();
        h.add(Platform::Twitch, "amy");
        let _ = crate::config::take_note();
        keep_at(&unwritable("hidden"), &h);
        let said = crate::config::take_note().expect("the failed write is said");
        assert!(said.contains("hidden-events"), "{said}");
    }
}
