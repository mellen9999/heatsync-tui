//! your emotes, kept on this machine (`emotes` next to the config). the list lives on the device for
//! everyone, signed out first: a saved picture, an optional name of your own. the file is the list's own
//! plain-text code (`heatsync_core::list`), so one parser reads the file, a pasted code and an import.
//! nothing here asks a network and nothing is posted: a signed-out list never touches a server. signed in,
//! the account's list is the source and this one holds what the person chose to keep here (`listsync`).
//!
//! only a live run writes (the demo and the tests never touch the real files). a file that is there and
//! will not read is never written over unseen: its text is kept whole as `emotes-bad` first, and the list
//! reads as empty.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::app::{App, Feed};
use crate::usagestore::{read_capped, write_atomic, Read};
use heatsync_core::emote::Emote;
use heatsync_core::history::{self, History};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::law::key_of;
use heatsync_core::list::{self, fold, DecodeOpts, ListEntry, ListState, Renamed, Saved};
use heatsync_core::notice::{self, Id};

const FILE: &str = "emotes";
const BAD: &str = "emotes-bad";
/// what undo, redo, removed and the named sets keep (`heatsync_core::history`): a second file, so the list's own
/// stays a plain code. a trail that will not read is kept whole as `emotes-history-bad` first.
const TRAIL: &str = "emotes-history";
const TRAIL_BAD: &str = "emotes-history-bad";
/// a trail holds up to 20 snapshots and 50 sets of a full list; a file past this is not ours.
const MAX_TRAIL: u64 = 64 * 1024 * 1024;
/// a full list (5,000) is ~400 KB; a file past this is not ours.
const MAX_FILE: u64 = 2 * 1024 * 1024;

/// this machine's list, and what it has met of heatsync's own pictures.
#[derive(Default)]
pub(crate) struct Device {
    entries: Vec<ListEntry>,
    /// the address a heatsync picture was met at this run (its hash is all the list keeps): an entry no
    /// one here has seen stays in the list, in the code and in the account, and draws once it is met.
    seen: HashMap<String, String>,
    /// the file is there and could not be taken: nothing is ever written over it.
    locked: bool,
    /// said once, at start: the file would not read.
    pub(crate) note: Option<String>,
    /// the question "bring them into your account?" while it is on the status line: the account it is
    /// asked for, and the line itself (it stands only while that line does).
    pub(crate) ask: Option<(String, String)>,
    /// the changes the list went through, the pictures that left it and the named sets
    trail: History,
    /// the trail file is there and could not be taken: nothing is ever written over it.
    trail_locked: bool,
}

fn path(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join(name))
}

/// where the list is kept.
pub(crate) fn file() -> Option<PathBuf> {
    path(FILE)
}

impl Device {
    pub(crate) fn load() -> Device {
        let mut d = path(FILE).map_or_else(Device::default, |p| Device::read_at(&p));
        if let Some(p) = path(TRAIL) {
            d.read_trail_at(&p);
        }
        d
    }

    /// the trail, read. never trusted: what does not read is dropped, and text that is no state at all is kept
    /// whole beside it, once, before anything can write over it.
    pub(crate) fn read_trail_at(&mut self, p: &Path) {
        match read_capped(p, MAX_TRAIL) {
            Read::Missing => {}
            Read::Refused => self.trail_locked = true,
            Read::Text(t) => {
                let (h, bad) = history::decode_history(t.trim());
                if bad {
                    let kept = p.with_file_name(TRAIL_BAD);
                    self.trail_locked = !(kept.exists() || write_atomic(&kept, &t).is_ok());
                }
                self.trail = h;
            }
        }
    }

    pub(crate) fn trail(&self) -> &History {
        &self.trail
    }

    pub(crate) fn read_at(p: &Path) -> Device {
        let unreadable = |locked| Device {
            locked,
            note: Some(tr("list.unreadable").into()),
            ..Device::default()
        };
        match read_capped(p, MAX_FILE) {
            Read::Missing => Device::default(),
            Read::Refused => unreadable(true),
            Read::Text(t) if t.trim().is_empty() => Device::default(),
            Read::Text(t) => match list::decode_code(&t, &DecodeOpts::own()) {
                Ok(l) => Device {
                    entries: l.entries,
                    ..Device::default()
                },
                Err(_) => {
                    // the text is kept whole, once, before anything can replace it
                    let bad = p.with_file_name(BAD);
                    let kept = bad.exists() || write_atomic(&bad, &t).is_ok();
                    unreadable(!kept)
                }
            },
        }
    }

    pub(crate) fn entries(&self) -> &[ListEntry] {
        &self.entries
    }

    /// the list, replaced (the command line's `emotes import`; the app goes through [`replace`]).
    pub(crate) fn set(&mut self, entries: Vec<ListEntry>) {
        self.entries = entries;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// the list, written; an empty one removes the file, so a person who saved nothing leaves nothing behind.
    pub(crate) fn write_at(&self, p: &Path) -> std::io::Result<()> {
        if self.locked {
            return Err(std::io::Error::other(tr("list.unreadable")));
        }
        if self.entries.is_empty() {
            return match std::fs::remove_file(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let code = list::encode_code(&ListState {
            entries: self.entries.clone(),
            favs: Vec::new(),
        });
        write_atomic(p, &format!("{code}\n"))
    }

    /// the address a picture was met at this run, for an entry that needs one.
    fn met(&self, e: &ListEntry) -> Option<&str> {
        self.seen.get(&e.id).map(String::as_str)
    }

    /// the pictures met so far (a sign-in's thread reads addresses from this copy).
    pub(crate) fn met_all(&self) -> HashMap<String, String> {
        self.seen.clone()
    }

    /// the app's emote for an entry, or `None` while its picture has not been met here.
    pub(crate) fn emote_of(&self, e: &ListEntry) -> Option<Emote> {
        list::address(e, self.met(e)).map(|url| list::emote_of(e, url))
    }

    /// remember where heatsync's own pictures were met: only an address `catalog::address` takes for it.
    pub(crate) fn learn(&mut self, emotes: &[Emote]) {
        for e in emotes {
            let Some(en) = list::entry_of_emote(e) else {
                continue;
            };
            if en.p == list::Prov::Hs && list::address(&en, Some(&e.url)).is_some() {
                self.seen.insert(en.id, e.url.clone());
            }
        }
    }
}

/// the entry whose word is `word`: the exact word first, then any case.
fn find<'a>(entries: &'a [ListEntry], word: &str) -> Option<&'a ListEntry> {
    entries
        .iter()
        .find(|e| e.word() == word)
        .or_else(|| entries.iter().find(|e| fold(e.word()) == fold(word)))
}

/// does this machine's list hold a picture under `word`.
/// logout: what this person typed and sent is theirs to take away, so the counts and the last sends go with
/// the login. the saved list and the pins are kept: they are the person's choices, not a record of them.
pub(crate) fn forget_use_at(dir: &Path) {
    for name in ["usage", "recent"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

pub(crate) fn forget_use() {
    if let Some(d) = crate::config::dir() {
        forget_use_at(&d);
    }
}

pub(crate) fn has_word(app: &App, word: &str) -> bool {
    find(app.device.entries(), word).is_some()
}

/// the list, kept (a live run only). false = it could not be written, and the person is told.
fn keep(app: &mut App) -> bool {
    if !matches!(app.feed, Feed::Live { .. }) {
        return true;
    }
    let Some(p) = path(FILE) else { return true };
    match app.device.write_at(&p) {
        Ok(()) => {
            keep_trail(app);
            true
        }
        Err(e) => {
            crate::config::save_failed(FILE, &e);
            false
        }
    }
}

/// the trail, kept (a live run only). the list is the one that matters: a trail the disk refused is a missed
/// undo, said once, never a lost picture.
fn keep_trail(app: &mut App) -> bool {
    if !matches!(app.feed, Feed::Live { .. }) || app.device.trail_locked {
        return true;
    }
    let Some(p) = path(TRAIL) else { return true };
    let text = history::encode_history(&app.device.trail);
    match write_atomic(&p, &text) {
        Ok(()) => true,
        Err(e) => {
            crate::config::save_failed(TRAIL, &e);
            false
        }
    }
}

/// the trail alone changed (a set made or dropped): false = it could not be kept, and it is as it was.
pub(crate) fn set_trail(app: &mut App, next: History) -> bool {
    let before = std::mem::replace(&mut app.device.trail, next);
    if keep_trail(app) {
        return true;
    }
    app.device.trail = before;
    false
}

/// the list and its trail together, the list first (a live run keeps both): what undo, redo, a restore and a set
/// do. false = the list could not be kept, and nothing changed.
pub(crate) fn commit(app: &mut App, entries: Vec<ListEntry>, trail: History) -> bool {
    let before = std::mem::replace(&mut app.device.entries, entries);
    let was = std::mem::replace(&mut app.device.trail, trail);
    if !keep(app) {
        app.device.entries = before;
        app.device.trail = was;
        return false;
    }
    rebuild(app);
    true
}

/// what Tab, the picker and a send read as "yours": the account's list, then what only this machine holds
/// (a picture the account has waits behind it, and so does a word it holds).
pub(crate) fn rebuild(app: &mut App) {
    let have: HashSet<String> = app
        .inv_account
        .iter()
        .filter_map(list::entry_of_emote)
        .map(|e| e.key())
        .collect();
    let words: HashSet<String> = app.inv_account.iter().map(|e| fold(&e.name)).collect();
    let mut all = app.inv_account.clone();
    for en in app.device.entries() {
        if have.contains(&en.key()) || words.contains(&fold(en.word())) {
            continue;
        }
        if let Some(e) = app.device.emote_of(en) {
            all.push(e);
        }
    }
    app.inventory = all;
}

/// the account's list came in (or went away): the pictures it shows are met, and the tier is rebuilt.
pub(crate) fn account_is(app: &mut App, list: Vec<Emote>) {
    app.device.learn(&list);
    // a picture of yours that came back under another word was renamed (here or in another app): its favorite follows
    let renamed: Vec<(String, String, String)> = list
        .iter()
        .filter_map(|e| {
            let key = key_of(e);
            let was = app.inv_account.iter().find(|w| key_of(*w) == key)?;
            (was.name != e.name).then(|| (key, was.name.clone(), e.name.clone()))
        })
        .collect();
    app.inv_account = list;
    for (key, old, new) in renamed {
        crate::shelf::renamed(app, &key, &old, &new);
    }
    rebuild(app);
}

/// the account's list is gone (logged out, or another account): nothing of it is kept.
pub(crate) fn account_gone(app: &mut App) {
    app.special.inv_ver = None;
    app.inv_account.clear();
    rebuild(app);
}

/// what saving a picture did.
enum Got {
    /// it is on the list now, under this word
    Saved(String),
    /// it was there already, under this word
    Have(String),
    Full,
    /// a platform's own emote: nothing a ref can carry
    Platform,
    /// the list could not be written: it is as it was
    Failed,
}

fn put(app: &mut App, e: &Emote, take_word: bool) -> Got {
    let Some(entry) = list::entry_of_emote(e) else {
        return Got::Platform;
    };
    app.device.learn(std::slice::from_ref(e));
    let mut entries = app.device.entries.clone();
    match list::save(&mut entries, entry, take_word) {
        Saved::Have(have) => Got::Have(have.word().to_string()),
        Saved::Full => Got::Full,
        Saved::Saved(s) => {
            if !changed(app, entries) {
                return Got::Failed;
            }
            Got::Saved(s.word().to_string())
        }
    }
}

/// save the emote on this machine's list. `take_word`: a pick you sent takes its word over a picture that
/// held it. the words for the status line.
pub(crate) fn save(app: &mut App, e: &Emote, take_word: bool) -> String {
    match put(app, e, take_word) {
        Got::Saved(w) => notice::line(Id::AddOk, &w),
        Got::Have(w) => notice::line(Id::AddDupe, &w),
        Got::Full => notice::line(Id::AddFull, &e.name),
        Got::Platform => trf("list.platform", &[("name", &e.name)]),
        Got::Failed => notice::line(Id::AddFailed, &e.name),
    }
}

/// give a saved picture a word of your own: `old` is the word it has now.
pub(crate) fn rename(app: &mut App, old: &str, new: &str) -> String {
    let Some(key) = find(app.device.entries(), old).map(ListEntry::key) else {
        return trf("inventory.not_yours", &[("name", old)]);
    };
    let mut entries = app.device.entries.clone();
    match list::rename(&mut entries, &key, new) {
        Renamed::Bad => trf("inventory.bad_name", &[("name", new)]),
        Renamed::Taken => notice::line(Id::AddDupe, new.trim()),
        Renamed::Missing => notice::line(Id::RenameFailed, new),
        Renamed::Same => notice::line(Id::RenameOk, new.trim()),
        Renamed::Ok => {
            let old_word = find(app.device.entries(), old).map(|e| e.word().to_string());
            let now = entries
                .iter()
                .find(|e| e.key() == key)
                .map(|e| e.word().to_string());
            if !changed(app, entries) {
                return notice::line(Id::RenameFailed, new);
            }
            // its favorite follows the word
            if let (Some(old_word), Some(now)) = (old_word, now) {
                crate::shelf::renamed(app, &key, &old_word, &now);
            }
            notice::line(Id::RenameOk, new.trim())
        }
    }
}

/// take the picture called `word` off this machine's list.
pub(crate) fn remove(app: &mut App, word: &str) -> String {
    let Some(key) = find(app.device.entries(), word).map(ListEntry::key) else {
        return trf("inventory.not_yours", &[("name", word)]);
    };
    let mut entries = app.device.entries.clone();
    list::remove(&mut entries, &key);
    if !changed(app, entries) {
        return notice::line(Id::RemoveFailed, word);
    }
    notice::line(Id::RemoveOk, word)
}

/// replace the list (a sign-in's remainder, a code's result); false = it could not be kept.
pub(crate) fn replace(app: &mut App, entries: Vec<ListEntry>) -> bool {
    changed(app, entries)
}

/// entries left for the account (a sign-in's remainder): they are not this device's to bring back, so what the
/// trail kept of them goes too. the sets stay.
pub(crate) fn leave(app: &mut App, rest: Vec<ListEntry>) -> bool {
    let left = rest.len() != app.device.entries.len();
    let trail = if left {
        history::forget_trail(&app.device.trail)
    } else {
        app.device.trail.clone()
    };
    commit(app, rest, trail)
}

/// a change a person made: the list goes to `entries`, and the list it came from is kept for undo.
fn changed(app: &mut App, entries: Vec<ListEntry>) -> bool {
    let trail = history::record(&app.device.trail, &app.device.entries, &entries);
    commit(app, entries, trail)
}

/// many pictures at once (a room's set, a code): one plan, one write. what the list holds is kept as it is,
/// a word another holds comes in numbered, and a full list stops taking more. (new, held, left out).
pub(crate) fn save_many(app: &mut App, emotes: &[Emote]) -> (usize, usize, usize) {
    app.device.learn(emotes);
    let incoming: Vec<ListEntry> = emotes.iter().filter_map(list::entry_of_emote).collect();
    let held = ListState {
        entries: app.device.entries.clone(),
        favs: Vec::new(),
    };
    let other = ListState {
        entries: incoming,
        favs: Vec::new(),
    };
    let plan = list::plan_union(&held, &other, &list::UnionOpts::default());
    let (have, left) = (plan.counts.have, plan.counts.left);
    if plan.post.is_empty() || !replace(app, plan.entries) {
        return (0, have, left);
    }
    (plan.post.len(), have, left)
}

/// the pictures a line sent are on this machine's list now: the ones it did not hold join it, a pick taking
/// its word. the words for the status line, none when nothing was new.
pub(crate) fn keep_picks(app: &mut App, sent: &[Emote]) -> Option<String> {
    let held = |app: &App, e: &Emote| {
        let Some(want) = list::entry_of_emote(e).map(|x| x.key()) else {
            return true;
        };
        app.device.entries().iter().any(|h| h.key() == want)
            || app
                .inv_account
                .iter()
                .any(|a| list::entry_of_emote(a).is_some_and(|x| x.key() == want))
    };
    let mut saved: Vec<String> = Vec::new();
    for e in sent {
        if held(app, e) {
            continue;
        }
        if let Got::Saved(w) = put(app, e, true) {
            saved.push(w);
        }
    }
    (!saved.is_empty()).then(|| trf("list.picks_saved", &[("names", &saved.join(" "))]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const K1: &str = "60a1b2c3d4e5f60718293a4b";
    const K2: &str = "5f1a2b3c4d5e6f708192a3b4";

    fn pic(name: &str, id: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            provider: "7tv".into(),
            id: id.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn app() -> App {
        crate::special::tests::app()
    }

    #[test]
    fn a_saved_emote_is_yours_at_once_and_a_platform_emote_is_not_saved() {
        let mut a = app();
        assert_eq!(save(&mut a, &pic("KEKW", K1), false), "saved KEKW");
        assert_eq!(a.inventory.len(), 1);
        assert_eq!(a.inventory[0].name, "KEKW");
        let mut twitch = pic("Kappa", "25");
        twitch.provider = "twitch".into();
        twitch.url = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into();
        assert!(save(&mut a, &twitch, false).contains("Kappa"));
        assert_eq!(a.device.entries().len(), 1);
    }

    #[test]
    fn a_favorite_follows_the_word_you_give_its_picture() {
        let mut a = app();
        save(&mut a, &pic("KEKW", K1), false);
        save(&mut a, &pic("Pog", K2), false);
        crate::shelf::toggle(&mut a, &pic("KEKW", K1));
        crate::shelf::toggle(&mut a, &pic("Pog", K2));
        rename(&mut a, "KEKW", "kek");
        let names: Vec<_> = crate::shelf::favorites(&a)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            ["kek", "Pog"],
            "the same favorite, in its place, under the new word"
        );
        assert!(crate::shelf::pinned(&a, &pic("kek", K1)));
        // the picture's own name again: it follows back
        rename(&mut a, "kek", "KEKW");
        assert_eq!(crate::shelf::favorites(&a)[0].name, "KEKW");
    }

    #[test]
    fn a_rename_on_the_account_takes_its_favorite_along_whoever_made_it() {
        let mut a = app();
        account_is(&mut a, vec![pic("KEKW", K1), pic("Pog", K2)]);
        crate::shelf::toggle(&mut a, &pic("KEKW", K1));
        // the account's list comes back with the picture under another word (renamed here or in another app)
        account_is(&mut a, vec![pic("kek", K1), pic("Pog", K2)]);
        assert_eq!(crate::shelf::favorites(&a)[0].name, "kek");
        // a list that did not rename it changes nothing
        account_is(&mut a, vec![pic("kek", K1)]);
        assert_eq!(crate::shelf::favorites(&a).len(), 1);
    }

    #[test]
    fn a_rename_is_an_alias_and_the_line_ships_the_real_name() {
        let mut a = app();
        save(&mut a, &pic("KEKW", K1), false);
        assert_eq!(rename(&mut a, "KEKW", "kek"), "renamed to kek");
        // the word you type is yours; the picture keeps its own name for the line
        assert_eq!(a.inventory[0].name, "kek");
        assert_eq!(a.inventory[0].real.as_deref(), Some("KEKW"));
        let set = heatsync_core::emote::EmoteSet::new();
        let line = set.ship("kek hi", &a.inventory, &[]);
        assert_eq!(line.sent, "KEKW hi");
        assert_eq!(line.refs.len(), 1);
        assert_eq!(line.refs[0].0, "KEKW");
        assert_eq!(remove(&mut a, "kek"), "removed kek");
        assert!(a.inventory.is_empty());
    }

    #[test]
    fn a_word_taken_in_any_case_comes_in_numbered_and_a_sent_pick_takes_the_word() {
        let mut a = app();
        save(&mut a, &pic("KEKW", K1), false);
        save(&mut a, &pic("kekw", K2), false);
        assert_eq!(a.inventory[1].name, "kekw2");
        let mut b = app();
        save(&mut b, &pic("KEKW", K1), false);
        let said = keep_picks(&mut b, &[pic("kekw", K2)]);
        assert_eq!(said.as_deref(), Some("saved kekw"));
        assert_eq!(b.inventory[0].name, "KEKW2");
        assert_eq!(b.inventory[1].name, "kekw");
        // the same pick again is nothing new
        assert_eq!(keep_picks(&mut b, &[pic("kekw", K2)]), None);
    }

    #[test]
    fn the_account_keeps_its_word_and_its_pictures() {
        let mut a = app();
        save(&mut a, &pic("KEKW", K1), false);
        save(&mut a, &pic("Pog", K2), false);
        // the account holds the first picture, and another picture under the second's word
        let mut theirs = pic("KEKW", K1);
        theirs.provider = "7tv".into();
        let other = pic("pog", "5f1a2b3c4d5e6f708192a3b5");
        account_is(&mut a, vec![theirs, other]);
        let names: Vec<&str> = a.inventory.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["KEKW", "pog"]);
        account_gone(&mut a);
        assert_eq!(
            a.inventory.len(),
            2,
            "the device list stays when the account goes"
        );
    }

    #[test]
    fn the_file_is_the_code_and_a_file_that_will_not_read_is_kept_whole() {
        let d = crate::config::own_test_dir();
        let p = d.join("emotes");
        let mut dev = Device::default();
        let (e, _) = ListEntry::make(list::Prov::Stv, K1, "KEKW", Some("kek"), false).unwrap();
        dev.entries.push(e);
        dev.write_at(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("hsl1."), "{text}");
        assert_eq!(Device::read_at(&p).entries(), dev.entries());
        // a hand-edited file: kept as it was, the list reads empty, and the next save does not lose it
        std::fs::write(&p, "hsl1.00000000.s=junk").unwrap();
        let broken = Device::read_at(&p);
        assert!(broken.is_empty() && broken.note.is_some());
        assert_eq!(
            std::fs::read_to_string(d.join("emotes-bad")).unwrap(),
            "hsl1.00000000.s=junk"
        );
        // an empty list leaves no file
        Device::default().write_at(&p).unwrap();
        assert!(!p.exists());
    }

    #[test]
    fn logout_takes_the_counts_and_last_sends_and_keeps_the_list() {
        let d = crate::config::own_test_dir();
        for f in ["usage", "recent", "emotes", "favorites"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        forget_use_at(&d);
        assert!(!d.join("usage").exists() && !d.join("recent").exists());
        assert!(d.join("emotes").exists() && d.join("favorites").exists());
    }

    #[test]
    fn a_picture_met_nowhere_yet_stays_in_the_list_and_does_not_draw() {
        let mut a = app();
        let hash = "ab".repeat(32);
        let (e, _) = ListEntry::make(list::Prov::Hs, &hash, "mine", None, false).unwrap();
        a.device.entries.push(e);
        rebuild(&mut a);
        assert!(a.inventory.is_empty());
        let mut up = pic("mine", &hash);
        up.provider = "hs".into();
        up.url = format!("https://heatsync.org/uploads/{hash}.webp");
        a.device.learn(&[up]);
        rebuild(&mut a);
        assert_eq!(a.inventory.len(), 1);
    }
}
