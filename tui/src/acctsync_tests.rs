//! every account key the terminal reads (acctset::MAP, the stream-event map, the filter rules) is checked
//! against the site's catalog of what rides the account (core/tests/settings-sync.vectors.json, vendored
//! byte for byte; its pin is held by core/tests/settings_sync_vectors.rs): the key is one the account
//! carries, the type is the one the terminal reads it as, a word key's options are its words, and what
//! the terminal starts as is what the account says a new login starts as. a key the account does not carry
//! or has retired fails here, not on someone's machine.

use super::*;
use serde_json::Value;

const FILE: &str = heatsync_core::vectors::SETTINGS_SYNC;

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

/// the catalog keys settings by the extension's storage key; `bridged` names the site's key where the two
/// differ (`timestamps` is the site's `chatTimestamps`). the terminal reads the site's names.
fn catalog_key(f: &Value, site: &str) -> String {
    f["bridged"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["site"] == site)
        .map_or(site, |b| b["ext"].as_str().unwrap())
        .to_string()
}

fn has(f: &Value, list: &str, key: &str) -> bool {
    f[list].as_array().unwrap().iter().any(|k| k == key)
}

/// the account's spelling of a word the file spells otherwise (`emoji_only` is `emojiOnly`).
fn account_word(w: &str) -> &str {
    if w == "emoji_only" {
        "emojiOnly"
    } else {
        w
    }
}

#[test]
fn every_key_of_the_map_is_one_the_account_carries_in_the_shape_the_terminal_reads() {
    let f = file();
    for (key, site) in MAP {
        let ext = catalog_key(&f, site);
        let at = format!("{key} <- {site} (catalog key {ext})");
        let e = f["synced"]
            .get(&ext)
            .unwrap_or_else(|| panic!("{at}: the account does not carry this key"));
        assert_eq!(e["scope"], "sync", "{at}");
        for list in ["retired", "local", "deviceLocal"] {
            assert!(!has(&f, list, &ext), "{at}: the catalog lists it as {list}");
        }
        match words_of(key) {
            // `textBadges` is a bool on the account: on is letters, the terminal's second word
            Some(w) if *key == "badges" => {
                assert_eq!(e["type"], "bool", "{at}");
                assert_eq!(w, ["pictures", "letters"], "{at}");
                assert_eq!(e["default"], false, "{at}: the terminal starts on pictures");
            }
            Some(w) => {
                assert_eq!(e["type"], "enum", "{at}");
                let theirs: Vec<&str> = e["options"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|o| o.as_str().unwrap())
                    .collect();
                let mine: Vec<&str> = w.iter().map(|x| account_word(x)).collect();
                assert_eq!(mine, theirs, "{at}: the words");
                assert_eq!(
                    e["default"],
                    account_word(w[usize::from(default_of(key))]),
                    "{at}: what a new login starts as"
                );
            }
            None => {
                assert_eq!(e["type"], "bool", "{at}");
                assert_eq!(
                    e["default"],
                    default_of(key) == 1,
                    "{at}: what a new login starts as"
                );
            }
        }
    }
}

#[test]
fn the_stream_event_switches_are_the_accounts_own_map_with_its_defaults() {
    let f = file();
    let e = &f["synced"][EVENTS];
    assert_eq!(e["type"], "boolmap");
    assert_eq!(e["scope"], "sync");
    let options: Vec<&str> = e["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_str().unwrap())
        .collect();
    let mut read = Vec::new();
    for sw in heatsync_core::events::ALL {
        let Some(o) = sw.option() else { continue };
        assert!(
            options.contains(&o),
            "{o}: not an option of the account's map"
        );
        assert_eq!(
            e["default"][o],
            sw.default_on(),
            "{o}: what a new login starts as"
        );
        read.push(o);
    }
    // an option the account has and the terminal does not read is the terminal's gap, named here so a
    // new switch on the account is seen, not skipped
    let unread: Vec<&&str> = options.iter().filter(|o| !read.contains(o)).collect();
    assert!(
        unread.is_empty(),
        "the account has switches the terminal does not read: {unread:?}"
    );
}

#[test]
fn the_filter_rules_are_the_accounts_large_text_key() {
    let f = file();
    let e = &f["synced"][RULES];
    assert_eq!(e["type"], "text");
    assert_eq!(e["scope"], "local-mirror");
    assert!(has(&f, "largeKeys", RULES));
}

#[test]
fn the_inline_rows_are_the_accounts_own_map_with_its_defaults() {
    let f = file();
    let e = &f["synced"][INLINE];
    assert_eq!(e["type"], "boolmap");
    assert_eq!(e["scope"], "sync");
    let options: Vec<&str> = e["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_str().unwrap())
        .collect();
    let base = crate::inline::Inline::default();
    for (key, option) in crate::inline::KEYS {
        assert!(
            options.contains(&option),
            "{option}: not an option of the account's map"
        );
        assert_eq!(
            e["default"][option],
            base.get(key).unwrap(),
            "{option}: what a new login starts as"
        );
        assert_eq!(default_of(key) == 1, base.get(key).unwrap(), "{key}");
        assert_eq!(synced_key(key), Some(key));
    }
    // `moment` is the one option the terminal keeps for its own spike switch
    let read: Vec<&str> = crate::inline::KEYS.iter().map(|k| k.1).collect();
    let unread: Vec<&&str> = options.iter().filter(|o| !read.contains(o)).collect();
    assert_eq!(
        unread,
        [&"moment"],
        "the account has options the terminal does not read"
    );
}
