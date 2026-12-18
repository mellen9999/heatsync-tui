//! private notes on people: `platform:login` (lowercase) → up to 2000 characters, kept on this machine in one
//! small file (the desktop's file and line format). a note also remembers the heatsync profile id a card
//! gave and whether the account holds this version, so a signed-in card can sync it: the account's note
//! wins when it has one, a note only kept here goes up once.

use crate::Platform;
use std::collections::BTreeMap;

/// the most characters a note holds (the site's limit, counted in utf-16 units like the site counts).
pub const MAX_CHARS: usize = 2000;
/// notes kept.
const MAX_NOTES: usize = 2000;
/// the most bytes a notes file of this app's own limits can hold: every note a full line (the key up
/// to `youtube:` and 64, a 64 byte id, a flag and the tabs, and 2000 utf-16 units at up to 3 bytes
/// each). a bigger file is not a notes file, and is never read or written over.
pub const MAX_FILE: u64 = (MAX_NOTES * (72 + 64 + MAX_CHARS * 3 + 8)) as u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// the account holds exactly this text.
    pub synced: bool,
    /// the heatsync user id the person's card named (never a `kick_` / `yt_` shadow id).
    pub pid: Option<String>,
}

#[derive(Default, Debug)]
pub struct Notes {
    by: BTreeMap<String, Note>,
    /// the file exists but could not be read as ours (too big, unreadable): what is here is not what
    /// it holds, so nothing may be written over it.
    refused: bool,
}

fn norm(login: &str) -> String {
    login.trim().to_lowercase()
}

/// the one spelling of a person in the file.
pub fn key(p: Platform, login: &str) -> String {
    format!("{}:{}", p.id(), norm(login))
}

/// one line of one note: no control characters (a pasted newline would break the file), cut at the cap.
pub fn clean(s: &str) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut units = 0;
    flat.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_CHARS
        })
        .collect()
}

/// a heatsync id the account keeps notes for: not the ids made up for people without an account, and
/// only the letters, digits, `_`, `-` and `:` an id is made of (it is written raw into the notes file,
/// one line a note, so a tab or a line break in one would forge a line).
pub fn server_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
        && !id.starts_with("kick_")
        && !id.starts_with("yt_")
}

/// `bob`, `kick:bob`, `twitch:bob`, `youtube:bob` / `yt:bob`; a bare name is `bare`'s platform.
pub fn who(w: &str, bare: Platform) -> Option<(Platform, String)> {
    let (p, l) = match w.split_once(':') {
        Some(("kick", l)) => (Platform::Kick, l),
        Some(("youtube" | "yt", l)) => (Platform::Youtube, l),
        Some(("twitch", l)) => (Platform::Twitch, l),
        Some(_) => return None,
        None => (bare, w),
    };
    let l = norm(l.trim_start_matches('@'));
    (!l.is_empty() && l.len() <= 64 && !l.chars().any(|c| c.is_control() || c.is_whitespace()))
        .then_some((p, l))
}

impl Notes {
    /// what stands in for a file that exists and was not taken.
    pub fn refused() -> Notes {
        Notes {
            refused: true,
            ..Notes::default()
        }
    }

    /// the file this was read from was refused: saving would wipe it.
    pub fn is_refused(&self) -> bool {
        self.refused
    }

    /// put `from`'s entry for this person (or its absence) into this set, leaving every other
    /// person as this set has them: how one change is merged into a file just read again.
    /// false = it would pass the cap.
    pub fn take_key(&mut self, from: &Notes, p: Platform, login: &str) -> bool {
        let k = key(p, login);
        match from.by.get(&k) {
            Some(_) if self.by.len() >= MAX_NOTES && !self.by.contains_key(&k) => return false,
            Some(n) => {
                self.by.insert(k, n.clone());
            }
            None => {
                self.by.remove(&k);
            }
        }
        true
    }

    pub fn get(&self, p: Platform, login: &str) -> Option<&Note> {
        self.by.get(&key(p, login))
    }

    pub fn text(&self, p: Platform, login: &str) -> &str {
        self.get(p, login).map_or("", |n| &n.text)
    }

    pub fn len(&self) -> usize {
        self.by.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }

    /// false = refused (the file is full of other people's notes). empty text takes the note away.
    pub fn set(&mut self, p: Platform, login: &str, text: &str, pid: Option<String>) -> bool {
        let (k, text) = (key(p, login), clean(text));
        if text.is_empty() {
            self.by.remove(&k);
            return true;
        }
        if self.by.len() >= MAX_NOTES && !self.by.contains_key(&k) {
            return false;
        }
        let pid = pid
            .filter(|i| server_id(i))
            .or_else(|| self.by.get(&k).and_then(|n| n.pid.clone()));
        self.by.insert(
            k,
            Note {
                text,
                synced: false,
                pid,
            },
        );
        true
    }

    /// the account said this is the note.
    pub fn adopt(&mut self, p: Platform, login: &str, text: &str, pid: &str) {
        let (k, text) = (key(p, login), clean(text));
        if !text.is_empty() && (self.by.len() < MAX_NOTES || self.by.contains_key(&k)) {
            self.by.insert(
                k,
                Note {
                    text,
                    synced: true,
                    pid: server_id(pid).then(|| pid.to_string()),
                },
            );
        }
    }

    /// an upload of `text` landed: synced, unless the note was edited meanwhile.
    pub fn acked(&mut self, p: Platform, login: &str, text: &str) -> bool {
        match self.by.get_mut(&key(p, login)) {
            Some(n) if n.text == text && !n.synced => {
                n.synced = true;
                true
            }
            _ => false,
        }
    }

    pub fn delete(&mut self, p: Platform, login: &str) -> Option<Note> {
        self.by.remove(&key(p, login))
    }

    /// `key \t synced(0|1) \t pid \t text`, one a line.
    pub fn render(&self) -> String {
        let mut s = String::new();
        for (k, n) in &self.by {
            s.push_str(&format!(
                "{k}\t{}\t{}\t{}\n",
                u8::from(n.synced),
                n.pid.as_deref().unwrap_or(""),
                n.text
            ));
        }
        s
    }

    /// tolerant: a line that is not a note is skipped, never an error.
    pub fn parse(s: &str) -> Self {
        let mut by = BTreeMap::new();
        for line in s.lines() {
            let mut f = line.splitn(4, '\t');
            let (Some(k), Some(sync), Some(pid), Some(text)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let Some((plat, login)) = k.split_once(':') else {
                continue;
            };
            let ok = Platform::from_id(plat).is_some()
                && !login.is_empty()
                && login.len() <= 64
                && norm(login) == login
                && login.chars().all(|c| !c.is_control());
            let text = clean(text);
            if !ok || text.is_empty() || by.len() >= MAX_NOTES {
                continue;
            }
            let pid = server_id(pid).then(|| pid.to_string());
            by.insert(
                k.to_owned(),
                Note {
                    text,
                    synced: sync == "1" && pid.is_some(),
                    pid,
                },
            );
        }
        Notes { by, refused: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_their_platform_and_a_lowercase_name() {
        assert_eq!(key(Platform::Twitch, " Bob "), "twitch:bob");
        let mut n = Notes::default();
        n.set(Platform::Twitch, "Bob", "hi", None);
        assert_eq!(n.text(Platform::Twitch, "bOB"), "hi");
        assert_eq!(
            n.text(Platform::Kick, "bob"),
            "",
            "a kick bob is someone else"
        );
    }

    #[test]
    fn take_key_moves_one_person_and_leaves_the_rest_and_a_refused_set_says_so() {
        let mut disk = Notes::default();
        disk.set(Platform::Twitch, "ann", "theirs", None);
        disk.set(Platform::Twitch, "cat", "kept", None);
        let mut mine = Notes::default();
        mine.set(Platform::Twitch, "ann", "mine", None);
        mine.set(Platform::Twitch, "bob", "new", None);
        assert!(disk.take_key(&mine, Platform::Twitch, "bob"));
        assert_eq!(disk.text(Platform::Twitch, "bob"), "new");
        assert_eq!(
            disk.text(Platform::Twitch, "ann"),
            "theirs",
            "only bob moved"
        );
        assert_eq!(disk.text(Platform::Twitch, "cat"), "kept");
        // a person i no longer hold is taken out of the file too
        assert!(disk.take_key(&mine, Platform::Twitch, "cat"));
        assert!(disk.get(Platform::Twitch, "cat").is_none());
        assert!(Notes::refused().is_refused() && !Notes::default().is_refused());
        // the biggest file the limits allow is under the cap
        let line = format!(
            "youtube:{}\t1\t{}\t{}\n",
            "a".repeat(64),
            "p".repeat(64),
            "€".repeat(MAX_CHARS)
        );
        assert!((line.len() * MAX_NOTES) as u64 <= MAX_FILE);
    }

    #[test]
    fn text_is_flat_and_capped_the_way_the_site_counts() {
        assert_eq!(clean("a\nb\tc "), "a b c");
        assert_eq!(clean(&"a".repeat(MAX_CHARS + 5)).len(), MAX_CHARS);
        assert_eq!(
            clean(&"😀".repeat(MAX_CHARS)).chars().count(),
            MAX_CHARS / 2
        );
    }

    #[test]
    fn empty_text_takes_a_note_away_and_a_full_file_still_edits() {
        let mut n = Notes::default();
        n.set(Platform::Kick, "bob", "hi", None);
        n.set(Platform::Kick, "bob", "  ", None);
        assert!(n.is_empty());
        for i in 0..MAX_NOTES {
            assert!(n.set(Platform::Twitch, &format!("u{i}"), "x", None));
        }
        assert!(!n.set(Platform::Twitch, "newbie", "x", None));
        assert!(n.set(Platform::Twitch, "u1", "y", None));
    }

    #[test]
    fn a_save_and_reload_keeps_everything_and_junk_is_skipped() {
        let mut n = Notes::default();
        n.set(Platform::Twitch, "bob", "likes cats", None);
        n.adopt(Platform::Kick, "al", "from the account", "u123");
        n.set(Platform::Youtube, "Émile", "hi", None);
        let back = Notes::parse(&n.render());
        assert_eq!(
            back.get(Platform::Twitch, "bob"),
            n.get(Platform::Twitch, "bob")
        );
        let al = back.get(Platform::Kick, "al").unwrap();
        assert!(al.synced && al.pid.as_deref() == Some("u123"));
        assert_eq!(back.text(Platform::Youtube, "ÉMILE"), "hi");
        let junk = "\n\tx\nnoplat\t1\t\tt\nfoo:bar\t0\t\tt\ntwitch:Up\t0\t\tt\ntwitch:ok\t0\t\t\ntwitch:fine\t1\t\tkept\n";
        let g = Notes::parse(junk);
        assert_eq!(g.len(), 1);
        assert!(
            !g.get(Platform::Twitch, "fine").unwrap().synced,
            "synced without an id is not trusted"
        );
    }

    #[test]
    fn an_id_is_letters_digits_and_a_few_marks_so_none_can_forge_a_line_in_the_file() {
        for ok in ["u123", "ab-C_9", "twitch:12", &"a".repeat(64)] {
            assert!(server_id(ok), "{ok}");
        }
        for bad in ["a\tb", "a\nb", "a b", "é", "a/b", "a%09", &"a".repeat(65)] {
            assert!(!server_id(bad), "{bad:?}");
        }
        let mut n = Notes::default();
        n.adopt(
            Platform::Twitch,
            "bob",
            "mine",
            "u1\t1\tu2\nkick:eve\t1\tu3\tfake",
        );
        n.set(
            Platform::Twitch,
            "al",
            "x",
            Some("u1\nkick:eve\t1\tu3\tfake".into()),
        );
        let back = Notes::parse(&n.render());
        assert_eq!(back.len(), 2, "no line was made up");
        assert!(back.get(Platform::Kick, "eve").is_none());
        assert_eq!(back.get(Platform::Twitch, "al").unwrap().pid, None);
    }

    #[test]
    fn an_ack_counts_only_for_the_text_that_went_up_and_shadow_ids_never_sync() {
        let mut n = Notes::default();
        n.set(Platform::Twitch, "bob", "a", Some("u1".into()));
        n.set(Platform::Twitch, "bob", "b", None);
        assert_eq!(
            n.get(Platform::Twitch, "bob").unwrap().pid.as_deref(),
            Some("u1")
        );
        assert!(!n.acked(Platform::Twitch, "bob", "a"));
        assert!(n.acked(Platform::Twitch, "bob", "b"));
        assert!(!server_id("kick_5") && !server_id("yt_UC1") && !server_id(""));
        n.adopt(Platform::Kick, "al", "t", "kick_5");
        assert_eq!(n.get(Platform::Kick, "al").unwrap().pid, None);
    }

    #[test]
    fn a_name_is_bare_or_names_its_platform() {
        let t = Platform::Twitch;
        assert_eq!(who("Bob", t), Some((t, "bob".into())));
        assert_eq!(
            who("@bob", Platform::Kick),
            Some((Platform::Kick, "bob".into()))
        );
        assert_eq!(who("yt:bob", t), Some((Platform::Youtube, "bob".into())));
        assert_eq!(who("kick:bob", t), Some((Platform::Kick, "bob".into())));
        assert_eq!(who("nope:bob", t), None);
        assert_eq!(who("kick:", t), None);
    }
}
