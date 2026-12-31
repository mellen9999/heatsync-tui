// favorites that never say "full": past the limit the one used longest ago quietly goes. a port of the site's
// shared/emote-fav-lru.ts, pure (no clock, no storage: the caller passes `now`), run against the same cases
// (favorites-lru.vectors.json). the account carries the MAX most recently used that fit BYTES, in the list's own
// order, with no times; a device holds up to KEEP, each with the time it was added or last used (never sent).
//
// least recently used = the smallest clock. a record with no clock (a list saved before this, or one another app
// wrote) counts as the oldest, and among those the earlier place is the older: the order you pinned in.

// what the account carries: the setting's own rule (the site's shared/emote-list.ts FAV_MAX, FAV_BYTES)
pub const MAX: usize = 32;
pub const BYTES: usize = 9000;
// what a device keeps (FAV_KEEP): nothing of it goes over the wire
pub const KEEP: usize = 300;

pub trait Rec: Clone {
    // when it was added or last used (ms); None = no clock
    fn used(&self) -> Option<u64>;
    fn set_used(&mut self, at: Option<u64>);
    // the bytes of its json as the account carries it: without the clock
    fn wire(&self) -> usize;
}

fn clock<T: Rec>(f: &T) -> u64 {
    f.used().unwrap_or(0)
}

// the places of a list, least recently used first; no clock is the oldest, and the earlier place the older
pub fn oldest_first<T: Rec>(list: &[T]) -> Vec<usize> {
    let mut at: Vec<usize> = (0..list.len()).collect();
    at.sort_by(|&a, &b| clock(&list[a]).cmp(&clock(&list[b])).then(a.cmp(&b)));
    at
}

// the list with its least recently used dropped until at most `max` remain and, when `budget` is given, the records as
// the account would carry them fit in that many bytes of json. `spare` is a place that is never dropped: what was just
// added or used. order is kept; nothing else about a record changes
pub fn fit<T: Rec>(list: &[T], max: usize, budget: Option<usize>, spare: Option<usize>) -> Vec<T> {
    let size: Vec<usize> = list.iter().map(Rec::wire).collect();
    let mut count = list.len();
    let mut sum: usize = size.iter().sum();
    // [ + records + commas + ]
    let wire = |count: usize, sum: usize| if count > 0 { sum + count + 1 } else { 2 };
    let mut gone = vec![false; list.len()];
    for i in oldest_first(list) {
        if count <= max && budget.is_none_or(|b| wire(count, sum) <= b) {
            break;
        }
        if Some(i) == spare {
            continue;
        }
        gone[i] = true;
        count -= 1;
        sum -= size[i];
    }
    list.iter()
        .zip(&gone)
        .filter(|(_, g)| !**g)
        .map(|(f, _)| f.clone())
        .collect()
}

// the account's copy of a device's list: the most recently used that the account carries, in order, no clocks
pub fn sync_copy<T: Rec>(list: &[T]) -> Vec<T> {
    let mut out = fit(list, MAX, Some(BYTES), None);
    out.iter_mut().for_each(|f| f.set_used(None));
    out
}

// a new favorite goes last and counts as used now; past KEEP the least recently used leaves, never the new one
pub fn add<T: Rec>(list: &[T], mut rec: T, now: u64) -> Vec<T> {
    rec.set_used(Some(now));
    let spare = list.len();
    let mut all = list.to_vec();
    all.push(rec);
    fit(&all, KEEP, None, Some(spare))
}

// a favorite was used now (one place, nothing else moves). None = the list already says so
pub fn used<T: Rec>(list: &[T], at: usize, now: u64) -> Option<Vec<T>> {
    if at >= list.len() || list[at].used() == Some(now) {
        return None;
    }
    let mut out = list.to_vec();
    out[at].set_used(Some(now));
    Some(out)
}

// the device's list after the account's copy changed (another device, an app). the account's list is the list, in its
// order, and each record keeps the clock this device had for it. what this device holds that the account does not: a
// record the account carried when we last looked (`base`) was removed elsewhere, so it goes; any other is one only this
// device keeps (it fell out of the copy), so it stays, after the rest. a favorite this device has not met before was
// pinned elsewhere just now: it is used `now`, so it is never the one a full device list lets go. `same` says whether
// two records are one favorite
pub fn reconcile<T: Rec>(
    local: &[T],
    remote: &[T],
    base: &[T],
    same: impl Fn(&T, &T) -> bool,
    now: u64,
) -> Vec<T> {
    let mut out: Vec<T> = remote
        .iter()
        .map(|r| {
            let had = local.iter().find(|l| same(l, r)).and_then(Rec::used);
            let mut rec = r.clone();
            // a clock is only ever this device's: one on the account's record is not read
            rec.set_used(Some(had.unwrap_or(now)));
            rec
        })
        .collect();
    for l in local {
        if remote.iter().any(|r| same(l, r)) || base.iter().any(|b| same(l, b)) {
            continue;
        }
        out.push(l.clone());
    }
    fit(&out, KEEP, None, None)
}
