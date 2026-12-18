//! the emotes you pinned and the last ones you sent, for the emote list (`law::browse`).
//!
//! favorites are whole records (name, address, provider, id), in your order, as the account keeps them
//! (`emoteFavorites`, at most 32): a favorite goes where you go, and where nothing here holds its picture
//! the law offers it as a search answer. a terminal login can read the account's list but never write it
//! (`GET /api/cli/settings` has no write twin), so the terminal keeps its own on the device and shows
//! both: the account's first, then the device's. recents are picture keys (`provider:id`), newest first,
//! the last [`RECENT_MAX`] sent; nothing of them leaves the machine.

use serde_json::{json, Value};

use crate::emote::{msg_ref, Emote};
use crate::law::key_of;

/// the account's own cap, one rule for every app.
pub const MAX: usize = 32;
/// the last emotes sent that the list remembers.
pub const RECENT_MAX: usize = 24;
/// a key longer than this is not a picture key.
const MAX_KEY: usize = 120;
/// a file bigger than this is not ours.
pub const MAX_FILE: usize = 64 * 1024;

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

/// the account's `emoteFavorites` out of a `GET /api/cli/settings` answer: the records that are emotes, in
/// the account's order, at most [`MAX`], one per picture.
pub fn from_account(answer: &Value) -> Vec<Emote> {
    let list = answer
        .get("settings")
        .and_then(|s| s.get("emoteFavorites"))
        .and_then(Value::as_array);
    let mut out: Vec<Emote> = Vec::new();
    for e in list.into_iter().flatten().filter_map(record) {
        if out.len() < MAX && !out.iter().any(|o| key_of(o) == key_of(&e)) {
            out.push(e);
        }
    }
    out
}

/// what a press of the favorite key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggled {
    Added,
    Removed,
    /// the list is at its cap: nothing changed.
    Full,
}

/// this device's favorites.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Favorites(Vec<Emote>);

impl Favorites {
    pub fn list(&self) -> &[Emote] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.iter().any(|e| key_of(e) == key)
    }

    /// pin `e`, or take it off when it is already pinned.
    pub fn toggle(&mut self, e: &Emote) -> Toggled {
        let key = key_of(e);
        if let Some(at) = self.0.iter().position(|o| key_of(o) == key) {
            self.0.remove(at);
            return Toggled::Removed;
        }
        if self.0.len() >= MAX {
            return Toggled::Full;
        }
        self.0.push(e.clone());
        Toggled::Added
    }

    /// the file: a json array of records, the account's own shape. a bad file is an empty list.
    pub fn render(&self) -> String {
        let rows: Vec<Value> = self
            .0
            .iter()
            .map(|e| {
                let mut r = json!({"name": e.name, "url": e.url, "provider": e.provider});
                if !e.id.is_empty() {
                    r["id"] = json!(e.id);
                }
                if e.zero_width {
                    r["zeroWidth"] = json!(true);
                }
                if e.animated {
                    r["animated"] = json!(true);
                }
                r
            })
            .collect();
        Value::Array(rows).to_string()
    }

    pub fn parse(text: &str) -> Favorites {
        if text.len() > MAX_FILE {
            return Favorites::default();
        }
        let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(text) else {
            return Favorites::default();
        };
        let mut out = Favorites::default();
        for e in rows.iter().filter_map(record) {
            if !out.has(&key_of(&e)) && out.0.len() < MAX {
                out.0.push(e);
            }
        }
        out
    }
}

/// the account's favorites then the device's, one per picture, at most [`MAX`] shown.
pub fn merged(account: &[Emote], device: &Favorites) -> Vec<Emote> {
    let mut out: Vec<Emote> = Vec::new();
    for e in account.iter().chain(device.list()) {
        if out.len() < MAX && !out.iter().any(|o| key_of(o) == key_of(e)) {
            out.push(e.clone());
        }
    }
    out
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
                .map(|e| e.name.as_str())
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
    fn a_press_pins_then_unpins_and_a_full_list_says_so() {
        let mut f = Favorites::default();
        assert_eq!(f.toggle(&em("A")), Toggled::Added);
        assert!(f.has("7tv:A"));
        assert_eq!(f.toggle(&em("A")), Toggled::Removed);
        assert!(f.is_empty());
        for i in 0..MAX {
            assert_eq!(f.toggle(&em(&format!("E{i}"))), Toggled::Added);
        }
        assert_eq!(f.toggle(&em("One")), Toggled::Full);
        assert_eq!(f.list().len(), MAX);
    }

    #[test]
    fn the_file_round_trips_and_a_bad_one_is_an_empty_list() {
        let mut f = Favorites::default();
        f.toggle(&em("A"));
        let mut z = em("B");
        z.zero_width = true;
        z.animated = true;
        f.toggle(&z);
        assert_eq!(Favorites::parse(&f.render()), f);
        for bad in ["", "{", "{}", "[1,2]", "null"] {
            assert!(Favorites::parse(bad).is_empty(), "{bad}");
        }
        assert!(Favorites::parse(&" ".repeat(MAX_FILE + 1)).is_empty());
    }

    #[test]
    fn the_account_leads_and_the_device_adds_what_it_does_not_have() {
        let mut dev = Favorites::default();
        dev.toggle(&em("B"));
        dev.toggle(&em("A"));
        let got = merged(&[em("A")], &dev);
        assert_eq!(
            got.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["A", "B"]
        );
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
}
