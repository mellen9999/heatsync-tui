//! the emotes you pinned and the last ones you sent, for the emote list (`law::browse`).
//!
//! favorites are whole records (name, address, provider, id), in your order, as the account keeps them
//! (`emoteFavorites`). a favorite goes where you go, and where nothing here holds its picture the law offers
//! it as a search answer. the account carries the 32 most recently used (at most 9000 bytes, no times); this
//! machine keeps up to 300 with the time each was added or last used, in one file, and a pin never says
//! "full": past the limit the one used longest ago quietly goes (`fav_lru`, the site's rule). with a heatsync
//! login a pin goes to the account (the list is read, the change is made on it, its copy is written back:
//! `settle`); without one the pins stay here. recents are picture keys (`provider:id`), newest first, the last
//! [`RECENT_MAX`] sent; nothing of them leaves the machine.

use serde_json::{json, Map, Value};

use crate::emote::{msg_ref, Emote};
use crate::fav_lru::{self, Rec};
use crate::law::key_of;

/// the account's setting that holds the list.
pub const KEY: &str = "emoteFavorites";
/// what the account carries: the setting's own cap, one rule for every app.
pub const MAX: usize = fav_lru::MAX;
/// the last emotes sent that the list remembers.
pub const RECENT_MAX: usize = 24;
/// a key longer than this is not a picture key.
const MAX_KEY: usize = 120;
/// a file bigger than this is not ours.
pub const MAX_FILE: usize = 64 * 1024;
/// the favorites file holds up to 300 records with their times: a bigger one is not ours.
pub const MAX_LIST_FILE: usize = 512 * 1024;

/// a record the account or the file handed over, as an emote, or `None` when it is not one: a name that
/// cannot be a chat word, an address that is not a plain https link.
pub fn record(v: &Value) -> Option<Emote> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty());
    let provider = s("provider").unwrap_or("hs");
    if provider.len() > 20 {
        return None;
    }
    let mut e = msg_ref(
        s("name")?,
        s("url")?,
        provider,
        v.get("zeroWidth").and_then(Value::as_bool) == Some(true),
    )?;
    if e.name.chars().count() > 100 || e.url.len() > 400 {
        return None;
    }
    e.id = s("id")
        .or_else(|| s("hash"))
        .filter(|i| i.len() <= 200)
        .unwrap_or_default()
        .to_string();
    e.animated = v.get("animated").and_then(Value::as_bool) == Some(true);
    Some(e)
}

/// what an emote looks like as the account stores it, or `None` when the account would refuse it (an
/// address over 400 chars, a provider over 20): that one stays on this machine.
pub fn account_record(e: &Emote) -> Option<Value> {
    if e.name.is_empty()
        || e.name.chars().count() > 100
        || e.url.len() > 400
        || e.provider.len() > 20
    {
        return None;
    }
    let mut r = json!({"name": e.name, "url": e.url, "provider": e.provider});
    // an id the account would refuse (over 80) is left out: the address names the picture too
    if !e.id.is_empty() && e.id.len() <= 80 {
        // an upload of ours is known by its hash, as every other app writes it
        let key = if e.provider == "hs"
            && e.id.len() == 64
            && e.id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            "hash"
        } else {
            "id"
        };
        r[key] = json!(e.id);
    }
    if e.zero_width {
        r["zeroWidth"] = json!(true);
    }
    if e.animated {
        r["animated"] = json!(true);
    }
    Some(r)
}

/// one favorite: the emote, the record as the account holds it (written back whole, so what another app keeps in
/// it stays), when it was added or last used (this machine's alone, never sent) and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Fav {
    pub emote: Emote,
    raw: Value,
    used: Option<u64>,
    /// pinned (or taken in) while a heatsync login was here: it is that login's, and shown only while it is
    /// here. what was pinned with no login is this machine's and always shown.
    account: bool,
    /// the account would take this record: one it would refuse stays on this machine.
    accountable: bool,
}

impl Rec for Fav {
    fn used(&self) -> Option<u64> {
        self.used
    }
    fn set_used(&mut self, at: Option<u64>) {
        self.used = at;
    }
    fn wire(&self) -> usize {
        clean_row(&self.raw).to_string().len()
    }
}

impl Fav {
    /// one record of the account's list: kept as it is. `None` when it is not an emote.
    fn of_row(v: &Value) -> Option<Fav> {
        Some(Fav {
            emote: record(v)?,
            raw: v.clone(),
            used: None,
            account: true,
            accountable: true,
        })
    }

    fn of_emote(e: &Emote, account: bool) -> Fav {
        let row = account_record(e);
        Fav {
            raw: row.clone().unwrap_or_else(
                || json!({"name": e.name, "url": e.url, "provider": e.provider, "id": e.id}),
            ),
            emote: e.clone(),
            used: None,
            account,
            accountable: row.is_some(),
        }
    }

    fn key(&self) -> String {
        key_of(&self.emote)
    }

    fn of_file(v: &Value) -> Option<Fav> {
        let mut f = Fav::of_row(v.get("r")?)?;
        f.used = v.get("u").and_then(Value::as_u64);
        f.account = v.get("a").and_then(Value::as_bool) == Some(true);
        Some(f)
    }

    fn to_file(&self) -> Value {
        let mut o = Map::new();
        o.insert("r".into(), self.raw.clone());
        if let Some(u) = self.used {
            o.insert("u".into(), u.into());
        }
        if self.account {
            o.insert("a".into(), true.into());
        }
        Value::Object(o)
    }
}

/// the providers a record may name.
const PROVIDERS: [&str; 7] = ["7tv", "bttv", "ffz", "twitch", "kick", "youtube", "hs"];

/// a record as the account takes it: its own fields and no others (the account refuses a record with anything else
/// on it, and a write never carries a time).
fn clean_row(raw: &Value) -> Value {
    let mut o = Map::new();
    for k in ["name", "url", "id", "hash"] {
        if let Some(s) = raw.get(k).filter(|v| v.is_string()) {
            o.insert(k.into(), s.clone());
        }
    }
    if let Some(p) = raw
        .get("provider")
        .and_then(Value::as_str)
        .filter(|p| PROVIDERS.contains(p))
    {
        o.insert("provider".into(), p.into());
    }
    if raw.get("zeroWidth") == Some(&Value::Bool(true)) {
        o.insert("zeroWidth".into(), true.into());
    }
    if let Some(a) = raw.get("animated").filter(|a| a.is_boolean()) {
        o.insert("animated".into(), a.clone());
    }
    Value::Object(o)
}

fn rows_of(list: &[Fav]) -> Vec<Value> {
    list.iter().map(|f| clean_row(&f.raw)).collect()
}

/// the account's `emoteFavorites` out of a `GET /api/cli/settings` answer: the records that are emotes, in
/// the account's order, at most [`MAX`], one per picture. every one of them is the account's.
pub fn from_account(answer: &Value) -> Vec<Fav> {
    account_list(answer).unwrap_or_default()
}

/// the same, but `None` when the account has no list at all: a missing key is an account that never set one, not an
/// empty one, and a value that is no list is no answer.
pub fn account_list(answer: &Value) -> Option<Vec<Fav>> {
    let list = answer.get("settings")?.get("emoteFavorites")?.as_array()?;
    let mut out: Vec<Fav> = Vec::new();
    for f in list.iter().filter_map(Fav::of_row) {
        if out.len() < MAX && !out.iter().any(|o| o.key() == f.key()) {
            out.push(f);
        }
    }
    Some(out)
}

/// what a press of the favorite key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggled {
    Added,
    Removed,
}

/// this machine's favorites: up to 300, in the order pinned, and the account's copy as this machine last saw it
/// (`base`): a record gone from it was unpinned elsewhere, told from one that only fell out of the copy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Favorites {
    list: Vec<Fav>,
    base: Vec<Fav>,
}

impl Favorites {
    fn shown(&self, signed: bool) -> impl Iterator<Item = &Fav> {
        self.list.iter().filter(move |f| signed || !f.account)
    }

    /// the favorites to show: all of them with a login here, only this machine's own without one.
    pub fn emotes(&self, signed: bool) -> Vec<Emote> {
        self.shown(signed).map(|f| f.emote.clone()).collect()
    }

    /// what the account carries of them (a list code holds no more): the most recently used that fit, in order.
    pub fn account_emotes(&self, signed: bool) -> Vec<Emote> {
        let shown: Vec<Fav> = self
            .shown(signed)
            .filter(|f| f.accountable)
            .cloned()
            .collect();
        fav_lru::sync_copy(&shown)
            .into_iter()
            .map(|f| f.emote)
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn has(&self, key: &str, signed: bool) -> bool {
        self.shown(signed).any(|f| f.key() == key)
    }

    /// the copy the account should hold: its 32 most recently used that fit, nothing it would refuse. the rows
    /// to write.
    pub fn copy_rows(&self) -> Vec<Value> {
        let all: Vec<Fav> = self
            .list
            .iter()
            .filter(|f| f.accountable)
            .cloned()
            .collect();
        rows_of(&fav_lru::sync_copy(&all))
    }

    /// this machine holds a list and has no copy of the account's yet: the meeting that sends what only it holds
    pub fn never_met(&self) -> bool {
        self.base.is_empty() && !self.list.is_empty()
    }

    /// does the account hold something other than its copy of this list
    pub fn owes(&self) -> bool {
        self.copy_rows() != rows_of(&self.base)
    }

    /// pin `e` (last, used now), or take it off when it is already pinned. never full: past 300 the one used
    /// longest ago goes. a pin made with a login is that login's.
    pub fn toggle(&mut self, e: &Emote, now: u64, signed: bool) -> Toggled {
        let k = key_of(e);
        let at = self.list.iter().position(|f| f.key() == k);
        match at {
            // pinned (and shown): off
            Some(i) if signed || !self.list[i].account => {
                self.list.remove(i);
                Toggled::Removed
            }
            // pinned for a login that is not here: this machine takes it over, used now
            Some(i) => {
                self.list[i].account = false;
                if let Some(next) = fav_lru::used(&self.list, i, now) {
                    self.list = next;
                }
                Toggled::Added
            }
            None => {
                self.list = fav_lru::add(&self.list, Fav::of_emote(e, signed), now);
                Toggled::Added
            }
        }
    }

    /// a picture of yours got a new word: its favorite follows, in its place and with its time. only a favorite that
    /// carries the word it had (`old`) follows: one pinned under another word of that picture keeps its own. true = a
    /// favorite was renamed.
    pub fn rename(&mut self, key: &str, old: &str, new: &str) -> bool {
        if new.is_empty() || new.chars().count() > 100 || old == new {
            return false;
        }
        let mut any = false;
        for f in self
            .list
            .iter_mut()
            .filter(|f| f.key() == key && f.emote.name == old)
        {
            f.emote.name = new.to_string();
            if let Some(o) = f.raw.as_object_mut() {
                o.insert("name".into(), json!(new));
            }
            any = true;
        }
        any
    }

    /// the account's list was read: its records are the list in its order, each with the time this machine had
    /// for it (new to this machine: used now); one the account carried when we last looked and no longer does
    /// was unpinned elsewhere, so it goes; what only this machine keeps stays after them. true = what is shown changed.
    pub fn pulled(&mut self, remote: Vec<Fav>, now: u64) -> bool {
        let before = rows_of(&self.list);
        self.list = fav_lru::reconcile(
            &self.list,
            &remote,
            &self.base,
            |a: &Fav, b: &Fav| a.key() == b.key(),
            now,
        );
        self.base = remote;
        rows_of(&self.list) != before
    }

    /// a sent line used these pictures (keys): each favorite among them is used now, so it is the last to go.
    /// true = a favorite was in the line.
    pub fn note_used(&mut self, keys: &[String], now: u64) -> bool {
        let mut any = false;
        for k in keys {
            let Some(at) = self.list.iter().position(|f| f.key() == *k) else {
                continue;
            };
            any = true;
            if let Some(next) = fav_lru::used(&self.list, at, now) {
                self.list = next;
            }
        }
        any
    }

    /// does the list hold a login's records.
    pub fn owes_login(&self) -> bool {
        self.list.iter().any(|f| f.account)
    }

    /// the account's records leave this machine with its login (`logout`): what was pinned with no login stays.
    pub fn forget_account(&mut self) {
        self.list.retain(|f| !f.account);
        self.base.clear();
    }

    /// the file: the whole list with its times, the account's copy as last seen, and which records are a
    /// login's. "" = nothing to keep.
    pub fn render(&self) -> String {
        if self.list.is_empty() {
            return String::new();
        }
        let rows = |l: &[Fav]| Value::Array(l.iter().map(Fav::to_file).collect());
        json!({"v": 1, "list": rows(&self.list), "base": rows(&self.base)}).to_string()
    }

    /// the file back. a file from before there were times (an array of records) comes back whole, every one of
    /// them this machine's own. one that is not ours is an empty list, and is left where it is.
    pub fn parse(text: &str) -> Favorites {
        if text.len() > MAX_LIST_FILE {
            return Favorites::default();
        }
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return Favorites::default();
        };
        let mut out = Favorites::default();
        if let Some(old) = v.as_array() {
            for f in old.iter().filter_map(Fav::of_row) {
                if !out.list.iter().any(|o| o.key() == f.key()) && out.list.len() < fav_lru::KEEP {
                    out.list.push(Fav {
                        account: false,
                        ..f
                    });
                }
            }
            return out;
        }
        let recs = |k: &str, cap: usize| -> Vec<Fav> {
            let mut seen: Vec<String> = Vec::new();
            let mut got = Vec::new();
            for f in v
                .get(k)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Fav::of_file)
            {
                if got.len() < cap && !seen.contains(&f.key()) {
                    seen.push(f.key());
                    got.push(f);
                }
            }
            got
        };
        out.list = recs("list", fav_lru::KEEP);
        out.base = recs("base", MAX)
            .into_iter()
            .map(|f| Fav { used: None, ..f })
            .collect();
        out
    }
}

/// what changing the account's list came to: this machine's list after it, and the rows to write (none when the
/// account already says so).
#[derive(Debug, PartialEq)]
pub struct Settled {
    pub favs: Favorites,
    pub write: Option<Vec<Value>>,
}

/// the account's list was just read (`answer`, a `GET /api/cli/settings` body) and this machine's list (`mine`,
/// with the change already made on it) is to meet it: what changed on the account since we last looked is taken
/// in first (removed there goes, new there counts as used now), `op` (an emote and whether it is pinned, none for
/// a use) is made again on the result, and the copy to write is the 32 most recently used. a pin made in another
/// app since the last look is never lost.
pub fn settle(
    mut mine: Favorites,
    answer: &Value,
    op: Option<(&Emote, bool)>,
    now: u64,
) -> Settled {
    let known = account_list(answer);
    let remote = known.clone().unwrap_or_default();
    // an account that never set a list takes nothing from this machine's, and what it holds goes up
    if known.is_some() && rows_of(&remote) != rows_of(&mine.base) {
        mine.pulled(remote.clone(), now);
    }
    if let Some((e, add)) = op {
        let k = key_of(e);
        let at = mine.list.iter().position(|f| f.key() == k);
        match (at, add) {
            (Some(i), false) => {
                mine.list.remove(i);
            }
            (None, true) => mine.list = fav_lru::add(&mine.list, Fav::of_emote(e, true), now),
            // a pin is a use: it is newer than what was just taken in from elsewhere
            (Some(i), true) => {
                if let Some(next) = fav_lru::used(&mine.list, i, now) {
                    mine.list = next;
                }
            }
            _ => {}
        }
    }
    let rows = mine.copy_rows();
    let write = (rows != rows_of(&remote)).then(|| rows.clone());
    let all: Vec<Fav> = mine
        .list
        .iter()
        .filter(|f| f.accountable)
        .cloned()
        .collect();
    mine.base = fav_lru::sync_copy(&all);
    Settled { favs: mine, write }
}

/// the last pictures sent, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recents(Vec<String>);

impl Recents {
    pub fn keys(&self) -> &[String] {
        &self.0
    }

    /// a send used these pictures, in line order: they lead the list, the most recently sent first.
    pub fn note(&mut self, keys: &[String]) {
        for k in keys.iter().rev().filter(|k| good(k)) {
            self.0.retain(|o| o != k);
            self.0.insert(0, k.clone());
        }
        self.0.truncate(RECENT_MAX);
    }

    /// one key per line.
    pub fn render(&self) -> String {
        self.0.iter().map(|k| format!("{k}\n")).collect()
    }

    pub fn parse(text: &str) -> Recents {
        let mut out = Recents::default();
        if text.len() <= MAX_FILE {
            for k in text.lines().filter(|k| good(k)) {
                if !out.0.iter().any(|o| o == k) && out.0.len() < RECENT_MAX {
                    out.0.push(k.to_string());
                }
            }
        }
        out
    }
}

fn good(k: &str) -> bool {
    !k.is_empty() && k.len() <= MAX_KEY && !k.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn em(name: &str) -> Emote {
        let mut e = msg_ref(
            name,
            &format!("https://cdn.7tv.app/emote/{name}/2x.webp"),
            "7tv",
            false,
        )
        .unwrap();
        e.id = name.into();
        e
    }

    fn answer(rows: Vec<Value>) -> Value {
        json!({"settings": {"emoteFavorites": rows}})
    }

    fn names(f: &Favorites, signed: bool) -> Vec<String> {
        f.emotes(signed).into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn a_pin_is_added_to_the_list_the_account_just_gave_and_nothing_else_in_it_changes() {
        // a record another app wrote, with a field the account does not take, and one it cannot read
        let held = vec![
            json!({"name": "Away", "url": "https://cdn.example/a.webp", "provider": "7tv", "hash": "h1", "other": 1}),
            json!({"weird": true}),
        ];
        let mut mine = Favorites::default();
        mine.toggle(&em("New"), 10, true);
        let s = settle(mine, &answer(held.clone()), Some((&em("New"), true)), 20);
        let rows = s.write.expect("a write");
        assert_eq!(
            rows[0],
            json!({"name": "Away", "url": "https://cdn.example/a.webp", "provider": "7tv", "hash": "h1"}),
            "what the account held is kept, as the account takes a record (its own fields only)"
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["name"], "New");
        assert_eq!(rows[1]["id"], "New");
        assert_eq!(names(&s.favs, true), ["Away", "New"]);
        // pinned elsewhere since and the account already says so: nothing to write
        let again = settle(s.favs.clone(), &answer(rows), Some((&em("New"), true)), 30);
        assert_eq!(again.write, None);
        // no list at all is an empty list
        let none = settle(
            Favorites::default(),
            &json!({"settings": {}}),
            Some((&em("New"), true)),
            1,
        );
        assert_eq!(none.write.map(|r| r.len()), Some(1));
    }

    #[test]
    fn an_unpin_takes_out_only_that_picture_and_one_gone_elsewhere_stays_gone() {
        let a = account_record(&em("A")).unwrap();
        let b = account_record(&em("B")).unwrap();
        let mut mine = Favorites::default();
        mine.pulled(from_account(&answer(vec![a.clone(), b.clone()])), 5);
        assert_eq!(mine.toggle(&em("A"), 6, true), Toggled::Removed);
        let s = settle(
            mine,
            &answer(vec![a.clone(), b.clone()]),
            Some((&em("A"), false)),
            7,
        );
        assert_eq!(s.write, Some(vec![b.clone()]));
        // already gone on the account: nothing to write
        let mut gone = Favorites::default();
        gone.pulled(from_account(&answer(vec![a.clone(), b.clone()])), 5);
        gone.toggle(&em("A"), 6, true);
        assert_eq!(
            settle(gone, &answer(vec![b.clone()]), Some((&em("A"), false)), 8).write,
            None
        );
        // unpinned on another device since we last looked: it is gone here too
        let mut other = Favorites::default();
        other.pulled(from_account(&answer(vec![a, b.clone()])), 5);
        other.pulled(from_account(&answer(vec![b])), 9);
        assert_eq!(names(&other, true), ["B"]);
    }

    #[test]
    fn a_pin_is_never_refused_the_one_used_longest_ago_goes_and_the_account_gets_32() {
        let mut f = Favorites::default();
        for i in 0..40 {
            assert_eq!(
                f.toggle(&em(&format!("E{i}")), 100 + i as u64, true),
                Toggled::Added
            );
        }
        assert_eq!(f.emotes(true).len(), 40, "this machine keeps them all");
        let rows = f.copy_rows();
        assert_eq!(rows.len(), MAX);
        assert_eq!(
            rows[0]["name"], "E8",
            "the 8 used longest ago are not in the copy"
        );
        assert_eq!(rows[31]["name"], "E39");
        assert!(
            rows.iter().all(|r| r.get("u").is_none()),
            "no times to the account"
        );
        // a past 300 pin never says full either
        for i in 40..310 {
            f.toggle(&em(&format!("E{i}")), 100 + i as u64, true);
        }
        assert_eq!(f.emotes(true).len(), fav_lru::KEEP);
        assert_eq!(f.emotes(true)[0].name, "E10");
    }

    #[test]
    fn a_sent_line_is_a_use_and_the_one_used_last_outlives_the_rest() {
        let mut f = Favorites::default();
        for i in 0..300 {
            f.toggle(&em(&format!("E{i}")), 1000 + i as u64, false);
        }
        assert!(f.note_used(&["7tv:E0".into()], 9000));
        assert!(
            !f.note_used(&["7tv:Nope".into()], 9001),
            "no favorite in the line"
        );
        f.toggle(&em("New"), 9500, false);
        assert!(f.has("7tv:E0", false) && !f.has("7tv:E1", false));
    }

    #[test]
    fn the_account_write_never_exceeds_32_records_or_9000_bytes() {
        let mut f = Favorites::default();
        for i in 0..40 {
            let mut e = em(&format!("{i:x<90}"));
            e.url = format!(
                "https://cdn.heatsync.org/uploads/{}{i:02}.webp",
                "a".repeat(300)
            );
            e.id = "i".repeat(80);
            e.zero_width = true;
            f.toggle(&e, 10 + i as u64, true);
            let rows = f.copy_rows();
            assert!(rows.len() <= MAX && Value::Array(rows).to_string().len() <= fav_lru::BYTES);
        }
    }

    #[test]
    fn a_record_the_account_would_refuse_stays_here_and_is_never_written() {
        let mut long = em("Long");
        long.url = format!("https://x.example/{}", "a".repeat(400));
        let mut odd = em("Odd");
        odd.provider = "p".repeat(21);
        assert_eq!(account_record(&long), None);
        assert_eq!(account_record(&odd), None);
        let mut f = Favorites::default();
        f.toggle(&long, 1, true);
        f.toggle(&em("Fine"), 2, true);
        assert_eq!(f.emotes(true).len(), 2);
        assert_eq!(f.copy_rows().len(), 1);
        // an id the account would refuse is left out, the record still goes
        let mut wide = em("Wide");
        wide.id = "i".repeat(81);
        assert!(account_record(&wide).unwrap().get("id").is_none());
    }

    #[test]
    fn what_is_pinned_with_no_login_stays_and_the_accounts_are_shown_only_with_one() {
        let mut f = Favorites::default();
        f.toggle(&em("Mine"), 1, false);
        f.pulled(
            from_account(&answer(vec![account_record(&em("Acct")).unwrap()])),
            2,
        );
        assert_eq!(
            names(&f, true),
            ["Acct", "Mine"],
            "the account's first, then this machine's"
        );
        assert_eq!(
            names(&f, false),
            ["Mine"],
            "no login: the account's are not shown"
        );
        // pinning what the account holds, with no login here, takes it over for this machine
        assert_eq!(f.toggle(&em("Acct"), 3, false), Toggled::Added);
        assert_eq!(names(&f, false), ["Acct", "Mine"]);
        f.forget_account();
        assert_eq!(names(&f, true).len(), 2, "pinned here, so it stays");
        let mut g = Favorites::default();
        g.pulled(
            from_account(&answer(vec![account_record(&em("Acct")).unwrap()])),
            2,
        );
        g.forget_account();
        assert!(g.is_empty());
    }

    #[test]
    fn the_file_round_trips_and_an_old_one_stays_exactly_as_it_was() {
        let mut f = Favorites::default();
        f.pulled(
            from_account(&answer(vec![account_record(&em("A")).unwrap()])),
            5,
        );
        let mut z = em("B");
        z.zero_width = true;
        z.animated = true;
        f.toggle(&z, 6, false);
        assert_eq!(Favorites::parse(&f.render()), f);
        // before there were times: an array of the account's own shape, every one this machine's, none lost
        let old: Vec<Value> = (0..32)
            .map(|i| account_record(&em(&format!("E{i}"))).unwrap())
            .collect();
        let g = Favorites::parse(&Value::Array(old.clone()).to_string());
        assert_eq!(g.emotes(false).len(), 32);
        assert_eq!(rows_of(&g.list), old);
        // junk is no list, ignored
        for bad in ["", "{", "{}", "[1,2]", "null", "\"x\"", "{\"list\": 5}"] {
            assert!(Favorites::parse(bad).is_empty(), "{bad}");
        }
        assert!(Favorites::parse(&" ".repeat(MAX_LIST_FILE + 1)).is_empty());
    }

    #[test]
    fn the_accounts_list_is_read_in_its_order_one_per_picture_and_cut_at_the_cap() {
        let mut rows: Vec<Value> = (0..40)
            .map(|i| json!({"name": format!("E{i}"), "url": format!("https://x.example/{i}.webp"), "provider": "7tv", "id": format!("i{i}")}))
            .collect();
        rows.insert(1, rows[0].clone());
        rows.insert(2, json!({"name": "Bad", "url": "javascript:1"}));
        rows.insert(3, json!({"url": "https://x.example/n.webp"}));
        rows.insert(4, json!("nope"));
        let got = from_account(&json!({"settings": {"emoteFavorites": rows}}));
        assert_eq!(got.len(), MAX);
        assert_eq!(
            got.iter()
                .take(3)
                .map(|f| f.emote.name.as_str())
                .collect::<Vec<_>>(),
            ["E0", "E1", "E2"]
        );
        assert!(from_account(&json!({"settings": {}})).is_empty());
        assert!(from_account(&json!({"settings": {"emoteFavorites": "x"}})).is_empty());
        assert!(from_account(&json!(null)).is_empty());
    }

    #[test]
    fn a_hash_names_the_picture_when_there_is_no_id() {
        let e =
            record(&json!({"name": "A", "url": "https://x.example/a.png", "hash": "abc"})).unwrap();
        assert_eq!((e.id.as_str(), e.provider.as_str()), ("abc", "hs"));
        assert!(record(&json!({"name": "a b", "url": "https://x.example/a.png"})).is_none());
        assert!(record(&json!({"name": "A", "url": "http://x.example/a.png"})).is_none());
        assert!(record(
            &json!({"name": "A", "url": "https://x.example/a.png", "provider": "x".repeat(21)})
        )
        .is_none());
    }

    #[test]
    fn recents_lead_with_the_last_sent_and_keep_24() {
        let mut r = Recents::default();
        r.note(&["7tv:A".into(), "7tv:B".into()]);
        assert_eq!(r.keys(), ["7tv:A", "7tv:B"]);
        r.note(&["7tv:C".into()]);
        r.note(&["7tv:B".into()]);
        assert_eq!(r.keys(), ["7tv:B", "7tv:C", "7tv:A"]);
        for i in 0..40 {
            r.note(&[format!("7tv:{i}")]);
        }
        assert_eq!(r.keys().len(), RECENT_MAX);
        assert_eq!(r.keys()[0], "7tv:39");
        assert_eq!(Recents::parse(&r.render()), r);
        r.note(&["bad\u{7}key".into(), String::new()]);
        assert_eq!(r.keys()[0], "7tv:39");
    }

    // the account refuses a record with a field it does not know: what goes up is the record's own fields, no time
    #[test]
    fn a_record_goes_up_with_its_own_fields_and_no_others() {
        let dirty = json!({
            "name": "Pog", "url": "https://cdn.7tv.app/emote/X/2x.webp", "provider": "7tv", "id": "X",
            "zeroWidth": true, "animated": false, "cw": ["gore"], "u": 5, "later": 1
        });
        assert_eq!(
            clean_row(&dirty),
            json!({
                "name": "Pog", "url": "https://cdn.7tv.app/emote/X/2x.webp", "provider": "7tv", "id": "X",
                "zeroWidth": true, "animated": false
            })
        );
        assert_eq!(
            clean_row(
                &json!({"name": "a", "url": "https://x/y", "provider": "nope", "zeroWidth": false, "animated": "y"})
            ),
            json!({"name": "a", "url": "https://x/y"})
        );
    }

    // a missing key is an account that never set a list, not an empty one
    #[test]
    fn a_missing_key_is_not_an_empty_list() {
        assert!(account_list(&json!({"settings": {}})).is_none());
        assert!(account_list(&json!({"settings": {"emoteFavorites": "x"}})).is_none());
        assert!(account_list(&json!({})).is_none());
        assert_eq!(
            account_list(&json!({"settings": {"emoteFavorites": []}})),
            Some(Vec::new())
        );
        // a machine that had synced is not emptied by an answer with no key, and what it holds goes up
        let mut mine = Favorites::default();
        mine.toggle(&em("Mine"), 1, true);
        mine.pulled(
            from_account(&answer(vec![account_record(&em("Acct")).unwrap()])),
            2,
        );
        let settled = settle(mine, &json!({"settings": {}}), None, 3);
        assert_eq!(settled.favs.emotes(true).len(), 2, "nothing removed");
        assert_eq!(settled.write.unwrap().len(), 2, "all of it goes up");
    }

    // an upload of ours is written by its hash, as every other app writes it
    #[test]
    fn an_upload_is_written_by_its_hash() {
        let mut e = em("Up");
        e.provider = "hs".into();
        e.id = "f".repeat(64);
        let r = account_record(&e).unwrap();
        assert_eq!(r["hash"], "f".repeat(64));
        assert!(r.get("id").is_none());
        assert_eq!(record(&r).unwrap().id, "f".repeat(64));
    }
}
