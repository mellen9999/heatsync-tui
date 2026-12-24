//! the list on this machine and what it keeps beside itself with no login: `/emote undo|redo|removed|restore`
//! and `/sets`, `/sets save|use|rm`. the trail and the sets are `heatsync_core::history` (the site's
//! shared/emote-history.ts, run against its vectors); `liststore` writes them next to the list. every line says
//! what happened in plain words; nothing here asks a network.

use heatsync_core::emotesets as es;
use heatsync_core::history::{self, RestoreWhy, SetWhy};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::list::{ListEntry, LIST_MAX};
use heatsync_core::notice::{self, Id};
use heatsync_core::slash::Trail;

use crate::app::{App, InputMode};
use crate::liststore;
use crate::setlist::SetList;

/// `/emote undo` (or redo) on this machine's list.
pub(crate) fn step(app: &mut App, again: bool) -> String {
    let h = app.device.trail().clone();
    let now = app.device.entries().to_vec();
    let got = if again {
        history::redo(&h, &now)
    } else {
        history::undo(&h, &now)
    };
    let Some(s) = got else {
        return tr("hist.nothing").into();
    };
    if !liststore::commit(app, s.entries, s.h) {
        return notice::line(Id::AddFailed, "");
    }
    tr(if again { "hist.redone" } else { "hist.undone" }).into()
}

/// the words of the pictures that left the list lately.
pub(crate) fn removed(app: &App) -> String {
    let words: Vec<&str> = app
        .device
        .trail()
        .removed
        .iter()
        .take(12)
        .map(ListEntry::word)
        .collect();
    if words.is_empty() {
        return tr("hist.removed_none").into();
    }
    trf("hist.removed", &[("words", &words.join(" "))])
}

/// `/emote restore <word>`: a removed picture back, under its word unless another picture holds it.
pub(crate) fn restore(app: &mut App, word: &str) -> String {
    let want = word.to_lowercase();
    let h = app.device.trail().clone();
    let Some(key) = h
        .removed
        .iter()
        .find(|e| e.word().to_lowercase() == want)
        .map(ListEntry::key)
    else {
        return trf("hist.restore_gone", &[("name", word)]);
    };
    let now = app.device.entries().to_vec();
    match history::restore(&h, &now, &key, Some(LIST_MAX)) {
        Err(RestoreWhy::Gone) => trf("hist.restore_gone", &[("name", word)]),
        Err(RestoreWhy::Have) => notice::line(Id::AddDupe, word),
        Err(RestoreWhy::Full) => notice::line(Id::AddFull, word),
        Ok(r) => {
            if !liststore::commit(app, r.step.entries, r.step.h) {
                return notice::line(Id::AddFailed, word);
            }
            if r.renamed {
                trf("hist.restored_as", &[("name", word), ("word", &r.word)])
            } else {
                trf("hist.restored", &[("name", &r.word)])
            }
        }
    }
}

/// the sets kept here, as the screen shows them (an id is the place in the list; there is no star).
pub(crate) fn sets(app: &App) -> Vec<es::Set> {
    app.device
        .trail()
        .sets
        .iter()
        .enumerate()
        .map(|(i, s)| es::Set {
            id: i as u64 + 1,
            name: s.name.chars().take(60).collect(),
            starred: false,
            emotes: s.entries.len() as u64,
        })
        .collect()
}

/// `/sets` with no login: the sets kept here, in the same screen the account's are.
pub(crate) fn open(app: &mut App) {
    let rows = sets(app);
    if rows.is_empty() {
        app.status = Some(tr("hist.sets_none").into());
        return;
    }
    app.status = None;
    app.special.sets = Some(SetList::new(rows));
    app.mode = InputMode::Sets;
}

/// `/sets save <name>`: the list as it is, kept under a name.
pub(crate) fn save(app: &mut App, name: &str) -> String {
    let h = app.device.trail().clone();
    let now = app.device.entries().to_vec();
    match history::save_set(&h, &now, name) {
        Err(SetWhy::Exists) => trf("hist.set_exists", &[("name", name)]),
        Err(SetWhy::Full) => tr("hist.set_full").into(),
        Err(SetWhy::Empty | SetWhy::Name) => tr("hist.set_bad").into(),
        Ok(next) => {
            let kept = next.sets.last().map(|s| s.name.clone()).unwrap_or_default();
            if !liststore::set_trail(app, next) {
                return notice::line(Id::AddFailed, name);
            }
            trf(
                "hist.set_saved",
                &[("name", &kept), ("n", &now.len().to_string())],
            )
        }
    }
}

/// `/sets use <name>`: a set's pictures added to the list (a union, nothing replaced).
pub(crate) fn apply(app: &mut App, name: &str) -> String {
    let h = app.device.trail().clone();
    let now = app.device.entries().to_vec();
    let Some(a) = history::apply_set(&h, &now, name, Some(LIST_MAX)) else {
        return trf("hist.set_missing", &[("name", name)]);
    };
    let (added, have, left) = (a.added, a.have, a.left);
    if !liststore::commit(app, a.step.entries, a.step.h) {
        return notice::line(Id::AddFailed, name);
    }
    let said = trf(
        "hist.set_applied",
        &[
            ("name", name),
            ("added", &added.to_string()),
            ("have", &have.to_string()),
        ],
    );
    if left > 0 {
        format!("{said} · {}", notice::line(Id::AddFull, name))
    } else {
        said
    }
}

/// `/sets rm <name>` (and `d` twice in the screen): a set forgotten; its pictures stay where they are.
pub(crate) fn forget(app: &mut App, name: &str) -> String {
    let (found, next) = history::delete_set(app.device.trail(), name);
    if !found {
        return trf("hist.set_missing", &[("name", name)]);
    }
    if !liststore::set_trail(app, next) {
        return notice::line(Id::AddFailed, name);
    }
    trf("sets.deleted", &[("name", name)])
}

/// the trail commands that need no login.
pub(crate) fn trail(app: &mut App, t: Trail) {
    let said = match t {
        Trail::Redo => step(app, true),
        Trail::Removed => removed(app),
        Trail::Restore(w) => restore(app, &w),
        Trail::SetUse(n) => apply(app, &n),
        Trail::SetRm(n) => forget(app, &n),
    };
    app.status = Some(said);
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::emote::Emote;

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

    fn words(a: &App) -> Vec<String> {
        a.device
            .entries()
            .iter()
            .map(|e| e.word().to_string())
            .collect()
    }

    #[test]
    fn undo_and_redo_walk_the_list_and_say_when_there_is_nothing() {
        let mut a = app();
        assert_eq!(step(&mut a, false), tr("hist.nothing"));
        liststore::save(&mut a, &pic("KEKW", K1), false);
        liststore::save(&mut a, &pic("Pog", K2), false);
        assert_eq!(words(&a), ["KEKW", "Pog"]);
        assert_eq!(step(&mut a, false), tr("hist.undone"));
        assert_eq!(words(&a), ["KEKW"]);
        assert_eq!(a.inventory.len(), 1, "what tab and the picker read follows");
        assert_eq!(step(&mut a, true), tr("hist.redone"));
        assert_eq!(words(&a), ["KEKW", "Pog"]);
        assert_eq!(step(&mut a, true), tr("hist.nothing"));
    }

    #[test]
    fn a_removed_picture_comes_back_by_its_word_and_a_taken_word_is_not_stolen() {
        let mut a = app();
        liststore::save(&mut a, &pic("KEKW", K1), false);
        liststore::remove(&mut a, "KEKW");
        assert!(words(&a).is_empty());
        assert_eq!(removed(&a), trf("hist.removed", &[("words", "KEKW")]));
        liststore::save(&mut a, &pic("KEKW", K2), false);
        assert_eq!(
            restore(&mut a, "kekw"),
            trf("hist.restored_as", &[("name", "kekw"), ("word", "KEKW2")])
        );
        assert_eq!(words(&a), ["KEKW", "KEKW2"]);
        assert_eq!(removed(&a), tr("hist.removed_none"));
        assert_eq!(
            restore(&mut a, "nope"),
            trf("hist.restore_gone", &[("name", "nope")])
        );
    }

    #[test]
    fn a_set_is_a_named_copy_applied_as_a_union_and_forgotten_alone() {
        let mut a = app();
        assert_eq!(save(&mut a, "mix"), tr("hist.set_bad"), "nothing to keep");
        liststore::save(&mut a, &pic("KEKW", K1), false);
        assert_eq!(
            save(&mut a, "mix"),
            trf("hist.set_saved", &[("name", "mix"), ("n", "1")])
        );
        assert_eq!(
            save(&mut a, "MIX"),
            trf("hist.set_exists", &[("name", "MIX")])
        );
        liststore::remove(&mut a, "KEKW");
        liststore::save(&mut a, &pic("Pog", K2), false);
        assert_eq!(
            apply(&mut a, "mix"),
            trf(
                "hist.set_applied",
                &[("name", "mix"), ("added", "1"), ("have", "0")]
            )
        );
        assert_eq!(words(&a), ["Pog", "KEKW"], "added after what was there");
        assert_eq!(
            apply(&mut a, "gone"),
            trf("hist.set_missing", &[("name", "gone")])
        );
        assert_eq!(sets(&a).len(), 1);
        assert_eq!(
            forget(&mut a, "mix"),
            trf("sets.deleted", &[("name", "mix")])
        );
        assert!(sets(&a).is_empty());
        assert_eq!(words(&a).len(), 2, "its pictures stay");
    }

    #[test]
    fn what_left_for_the_account_cannot_be_undone_back_and_the_sets_stay() {
        let mut a = app();
        liststore::save(&mut a, &pic("KEKW", K1), false);
        liststore::save(&mut a, &pic("Pog", K2), false);
        save(&mut a, "mix");
        let rest = vec![a.device.entries()[1].clone()];
        assert!(liststore::leave(&mut a, rest));
        assert_eq!(words(&a), ["Pog"]);
        assert_eq!(step(&mut a, false), tr("hist.nothing"));
        assert_eq!(removed(&a), tr("hist.removed_none"));
        assert_eq!(sets(&a).len(), 1);
    }

    #[test]
    fn the_sets_screen_opens_on_the_device_sets_or_says_there_are_none() {
        let mut a = app();
        open(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("hist.sets_none")));
        assert!(a.special.sets.is_none());
        liststore::save(&mut a, &pic("KEKW", K1), false);
        save(&mut a, "mix");
        open(&mut a);
        assert!(a.special.sets.is_some());
        assert!(matches!(a.mode, InputMode::Sets));
    }

    #[test]
    fn a_trail_reads_back_from_its_file_and_a_bad_file_is_kept_whole() {
        let dir = std::env::temp_dir().join(format!("hs-trail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("emotes-history");
        let mut a = app();
        liststore::save(&mut a, &pic("KEKW", K1), false);
        liststore::remove(&mut a, "KEKW");
        std::fs::write(&p, history::encode_history(a.device.trail())).unwrap();
        let mut d = liststore::Device::default();
        d.read_trail_at(&p);
        assert_eq!(d.trail().removed.len(), 1);
        std::fs::write(&p, "not json").unwrap();
        let mut d = liststore::Device::default();
        d.read_trail_at(&p);
        assert!(d.trail().removed.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("emotes-history-bad")).unwrap(),
            "not json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
