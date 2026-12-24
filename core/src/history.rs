//! your emotes on a device: what undo, redo, "removed" and named sets do to the list when there is no account.
//! the port of shared/emote-history.ts; core/tests/emote-history.vectors.json is the site's contract for it,
//! run by core/tests/emote_history_vectors.rs.
//!
//!   trail   every change a person makes to the list keeps the list it came from (undo), what an undo set
//!           aside (redo) and the pictures that left it (removed, newest first)
//!   sets    a named copy of the pictures, applied later as a union (nothing is ever replaced or lost)
//!   store   the whole state as one json text on the device, read back cleaned (never trusted)
//!
//! only pictures are kept (no favorites, usage or recents). a snapshot is the list's own plain-text code, so one
//! parser reads the list, a pasted code and this state. pure: no clock, no network, no files.

use crate::list::{
    decode_code, encode_code, fold, js_space, plan_union, utf16_len, DecodeOpts, ListEntry,
    ListState, UnionOpts,
};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const UNDO_MAX: usize = 20;
pub const REMOVED_MAX: usize = 50;
pub const SETS_MAX: usize = 50;
pub const SNAP_BUDGET: usize = 20000;
pub const SET_NAME_MAX: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedSet {
    pub name: String,
    pub entries: Vec<ListEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// the lists before each change, oldest first
    pub undo: Vec<Vec<ListEntry>>,
    /// the lists an undo set aside, the next redo last
    pub redo: Vec<Vec<ListEntry>>,
    /// pictures that left the list, newest first
    pub removed: Vec<ListEntry>,
    pub sets: Vec<NamedSet>,
}

/// the same pictures under the same names, in any order
fn same_list(a: &[ListEntry], b: &[ListEntry]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let sig = |e: &ListEntry| {
        format!(
            "{}\t{}\t{}\t{}",
            e.key(),
            e.n,
            e.a.as_deref().unwrap_or(""),
            e.z as u8
        )
    };
    let m: std::collections::HashMap<String, String> =
        a.iter().map(|e| (e.key(), sig(e))).collect();
    b.iter().all(|e| m.get(&e.key()) == Some(&sig(e)))
}

/// `removed` after the list went `from` -> `to`: what left is first, what came back is no longer removed
fn moved(removed: &[ListEntry], from: &[ListEntry], to: &[ListEntry]) -> Vec<ListEntry> {
    let now: HashSet<String> = to.iter().map(ListEntry::key).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let left = from.iter().filter(|e| !now.contains(&e.key()));
    for e in left.chain(removed.iter()) {
        let k = e.key();
        if now.contains(&k) || !seen.insert(k) {
            continue;
        }
        out.push(e.clone());
        if out.len() >= REMOVED_MAX {
            break;
        }
    }
    out
}

type Snaps = Vec<Vec<ListEntry>>;

/// the snapshots, trimmed: at most UNDO_MAX each, then the oldest undo first until the budget holds
fn trimmed(undo: Snaps, redo: Snaps) -> (Snaps, Snaps) {
    let tail = |mut v: Snaps| {
        let cut = v.len().saturating_sub(UNDO_MAX);
        v.drain(..cut);
        v
    };
    let (mut u, mut r) = (tail(undo), tail(redo));
    let size = |u: &Snaps, r: &Snaps| u.iter().chain(r.iter()).map(Vec::len).sum::<usize>();
    while size(&u, &r) > SNAP_BUDGET && !u.is_empty() {
        u.remove(0);
    }
    while size(&u, &r) > SNAP_BUDGET && !r.is_empty() {
        r.remove(0);
    }
    (u, r)
}

/// a change a person made: the list was `before`, now it is `after`. no change keeps the state as it was.
pub fn record(h: &History, before: &[ListEntry], after: &[ListEntry]) -> History {
    if same_list(before, after) {
        return h.clone();
    }
    let mut undo = h.undo.clone();
    undo.push(before.to_vec());
    let (undo, redo) = trimmed(undo, Vec::new());
    History {
        undo,
        redo,
        removed: moved(&h.removed, before, after),
        sets: h.sets.clone(),
    }
}

pub struct Step {
    pub h: History,
    pub entries: Vec<ListEntry>,
}

/// put the last change back; None = nothing to undo. the list that was there is kept for redo.
pub fn undo(h: &History, current: &[ListEntry]) -> Option<Step> {
    let to = h.undo.last()?.clone();
    let mut redo = h.redo.clone();
    redo.push(current.to_vec());
    let (u, r) = trimmed(h.undo[..h.undo.len() - 1].to_vec(), redo);
    let h = History {
        undo: u,
        redo: r,
        removed: moved(&h.removed, current, &to),
        sets: h.sets.clone(),
    };
    Some(Step { h, entries: to })
}

/// do again what an undo put back; None = nothing to redo
pub fn redo(h: &History, current: &[ListEntry]) -> Option<Step> {
    let to = h.redo.last()?.clone();
    let mut undo = h.undo.clone();
    undo.push(current.to_vec());
    let (u, r) = trimmed(undo, h.redo[..h.redo.len() - 1].to_vec());
    let h = History {
        undo: u,
        redo: r,
        removed: moved(&h.removed, current, &to),
        sets: h.sets.clone(),
    };
    Some(Step { h, entries: to })
}

/// the trail is forgotten (undo, redo, removed); sets stay. called when entries leave the device for the account.
pub fn forget_trail(h: &History) -> History {
    History {
        sets: h.sets.clone(),
        ..History::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreWhy {
    Gone,
    Have,
    Full,
}

impl RestoreWhy {
    pub fn name(self) -> &'static str {
        match self {
            RestoreWhy::Gone => "gone",
            RestoreWhy::Have => "have",
            RestoreWhy::Full => "full",
        }
    }
}

pub struct Restored {
    pub word: String,
    pub renamed: bool,
    pub step: Step,
}

/// put a removed picture back (by its key). a word another picture holds is not taken from it: it comes back
/// as `word2`. undoable.
pub fn restore(
    h: &History,
    current: &[ListEntry],
    key: &str,
    max: Option<usize>,
) -> Result<Restored, RestoreWhy> {
    let at = h
        .removed
        .iter()
        .find(|e| e.key() == key)
        .ok_or(RestoreWhy::Gone)?;
    if current.iter().any(|e| e.key() == key) {
        return Err(RestoreWhy::Have);
    }
    let plan = union(current, std::slice::from_ref(at), max);
    let got = plan.post.first().ok_or(RestoreWhy::Full)?;
    Ok(Restored {
        word: got.word().to_string(),
        renamed: plan.counts.renamed > 0,
        step: Step {
            h: record(h, current, &plan.entries),
            entries: plan.entries,
        },
    })
}

fn union(held: &[ListEntry], other: &[ListEntry], max: Option<usize>) -> crate::list::Plan {
    let mut o = UnionOpts::default();
    if let Some(m) = max {
        o.max = m;
    }
    plan_union(
        &ListState {
            entries: held.to_vec(),
            favs: Vec::new(),
        },
        &ListState {
            entries: other.to_vec(),
            favs: Vec::new(),
        },
        &o,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetWhy {
    Empty,
    Name,
    Exists,
    Full,
}

impl SetWhy {
    pub fn name(self) -> &'static str {
        match self {
            SetWhy::Empty => "empty",
            SetWhy::Name => "name",
            SetWhy::Exists => "exists",
            SetWhy::Full => "full",
        }
    }
}

/// the name as kept: one line, trimmed, at most SET_NAME_MAX; None when it is nothing
pub fn set_name(raw: &str) -> Option<String> {
    let spaced: String = {
        let mut out = String::new();
        let mut in_run = false;
        for c in raw.chars() {
            if c <= '\u{1f}' || c == '\u{7f}' {
                if !in_run {
                    out.push(' ');
                }
                in_run = true;
            } else {
                in_run = false;
                out.push(c);
            }
        }
        out
    };
    let s = spaced.trim_matches(js_space);
    (!s.is_empty() && utf16_len(s) <= SET_NAME_MAX).then(|| s.to_string())
}

/// keep the list as a named set. the same name in any case is the same set; an empty list is no set.
pub fn save_set(h: &History, current: &[ListEntry], name: &str) -> Result<History, SetWhy> {
    let n = set_name(name).ok_or(SetWhy::Name)?;
    if current.is_empty() {
        return Err(SetWhy::Empty);
    }
    if h.sets.iter().any(|s| fold(&s.name) == fold(&n)) {
        return Err(SetWhy::Exists);
    }
    if h.sets.len() >= SETS_MAX {
        return Err(SetWhy::Full);
    }
    let mut out = h.clone();
    out.sets.push(NamedSet {
        name: n,
        entries: current.to_vec(),
    });
    Ok(out)
}

pub struct Applied {
    pub added: usize,
    pub have: usize,
    pub renamed: usize,
    pub left: usize,
    pub step: Step,
}

/// add a set's pictures to the list: a union, so nothing in the list is replaced; a held word keeps it and the
/// newcomer takes `word2`. undoable. None = no set by that name.
pub fn apply_set(
    h: &History,
    current: &[ListEntry],
    name: &str,
    max: Option<usize>,
) -> Option<Applied> {
    let want = fold(name);
    let set = h.sets.iter().find(|s| fold(&s.name) == want)?;
    let plan = union(current, &set.entries, max);
    let c = &plan.counts;
    Some(Applied {
        added: c.add,
        have: c.have,
        renamed: c.renamed,
        left: c.left,
        step: Step {
            h: record(h, current, &plan.entries),
            entries: plan.entries,
        },
    })
}

/// forget a set (the pictures it named stay wherever they are)
pub fn delete_set(h: &History, name: &str) -> (bool, History) {
    let want = fold(name);
    let sets: Vec<NamedSet> = h
        .sets
        .iter()
        .filter(|s| fold(&s.name) != want)
        .cloned()
        .collect();
    if sets.len() == h.sets.len() {
        return (false, h.clone());
    }
    (true, History { sets, ..h.clone() })
}

// ── store ────────────────────────────────────────────────────────────────────

fn code(entries: &[ListEntry]) -> String {
    encode_code(&ListState {
        entries: entries.to_vec(),
        favs: Vec::new(),
    })
}

/// the state as the text a device keeps: json, every list as the list's own code
pub fn encode_history(h: &History) -> String {
    json!({
        "v": 1,
        "undo": h.undo.iter().map(|l| code(l)).collect::<Vec<_>>(),
        "redo": h.redo.iter().map(|l| code(l)).collect::<Vec<_>>(),
        "removed": h.removed.iter().map(|e| code(std::slice::from_ref(e))).collect::<Vec<_>>(),
        "sets": h.sets.iter().map(|s| json!({"name": s.name, "code": code(&s.entries)})).collect::<Vec<_>>(),
    })
    .to_string()
}

/// one stored code, cleaned: its pictures, or None when it does not read
fn entries_of(raw: &Value) -> Option<Vec<ListEntry>> {
    decode_code(raw.as_str()?, &DecodeOpts::own())
        .ok()
        .map(|s| s.entries)
}

fn lists(v: &Value) -> Snaps {
    v.as_array()
        .map(|a| a.iter().filter_map(entries_of).collect())
        .unwrap_or_default()
}

/// the state from stored text. never trusted: anything that does not read is dropped (a list that will not
/// read is no step, a set with a bad name or code is no set), caps hold, and text that is not json at all is an
/// empty trail (`bad`, so the caller can keep the text it could not read instead of writing over it).
pub fn decode_history(text: &str) -> (History, bool) {
    if text.is_empty() {
        return (History::default(), false);
    }
    let raw: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return (History::default(), true),
    };
    if !raw.is_object() || raw["v"].as_f64() != Some(1.0) {
        return (History::default(), true);
    }
    let (undo, redo) = trimmed(lists(&raw["undo"]), lists(&raw["redo"]));
    let mut seen = HashSet::new();
    let mut removed = Vec::new();
    for one in lists(&raw["removed"]) {
        let Some(e) = one.into_iter().next() else {
            continue;
        };
        if !seen.insert(e.key()) {
            continue;
        }
        removed.push(e);
        if removed.len() >= REMOVED_MAX {
            break;
        }
    }
    let mut names = HashSet::new();
    let mut sets = Vec::new();
    for s in raw["sets"].as_array().into_iter().flatten() {
        let name = s["name"].as_str().and_then(set_name);
        let entries = entries_of(&s["code"]);
        let (Some(name), Some(entries)) = (name, entries) else {
            continue;
        };
        if sets.len() >= SETS_MAX || !names.insert(fold(&name)) {
            continue;
        }
        sets.push(NamedSet { name, entries });
    }
    (
        History {
            undo,
            redo,
            removed,
            sets,
        },
        false,
    )
}
