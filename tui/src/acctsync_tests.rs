//! every account key the terminal reads (acctset::MAP, the stream-event map, the filter rules) is checked
//! against the site's catalog of what rides the account (core/tests/settings-sync.vectors.json, vendored
//! byte for byte; its pin is held by core/tests/settings_sync_vectors.rs): the key is one the account
//! carries, the type is the one the terminal reads it as, a word key's options are its words, and what
//! the terminal starts as is what the account says a new login starts as. a key the account does not carry
//! or has retired fails here, not on someone's machine.

use super::*;
use serde_json::{json, Value};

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
                // emoji first moved here before the site's catalog: see
                // `the_colon_list_exception_ends_when_the_sites_catalog_moves`
                if *key == "colon_list" && e["default"] == "emotes" {
                    continue;
                }
                assert_eq!(
                    e["default"],
                    account_word(w[usize::from(default_of(key))]),
                    "{at}: what a new login starts as"
                );
            }
            // the account's three words for an emote's motion: the terminal plays or holds still (hover plays)
            None if *key == "animate_emotes" => {
                assert_eq!(e["type"], "enum", "{at}");
                assert_eq!(e["options"], json!(["always", "hover", "never"]), "{at}");
                assert_eq!(e["default"], "always", "{at}");
                assert_eq!(
                    default_of(key),
                    1,
                    "{at}: plays by default, like a new login"
                );
            }
            // a switch where the terminal starts the other way on purpose: a ban from a key asks
            // first. the account's word still moves it once it has one.
            None if DELIBERATE.contains(key) => {
                assert_eq!(e["type"], "bool", "{at}");
                assert_ne!(
                    e["default"],
                    default_of(key) == 1,
                    "{at}: listed as a deliberate difference, so it must differ"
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

/// the keys whose terminal default is on purpose not the account's.
const DELIBERATE: [&str; 1] = ["confirm_ban"];

/// the extension-side keys a terminal login may change on the account besides the site's own settings
/// (`CLI_UI_WRITABLE` of the site's `server/lib/cli-settings.ts`): the rest are the extension's layout and
/// tab state and the account refuses them from a terminal.
const UI_WRITABLE: [&str; 7] = [
    "hermesEvents",
    "inlineNotifs",
    "linkPreviewsEnabled",
    "mediaEmbedsEnabled",
    "hs_show_pronouns",
    "animateEmotes",
    "animatePaints",
];

/// does `v` have the shape the catalog gives `spec` (the account checks the same).
fn shape_ok(spec: &Value, v: &Value) -> bool {
    let opts = spec["options"].as_array().cloned().unwrap_or_default();
    match spec["type"].as_str().unwrap() {
        "bool" => v.is_boolean(),
        "enum" => opts.contains(v),
        "text" => v
            .as_str()
            .is_some_and(|t| t.len() <= spec["maxLen"].as_u64().unwrap_or(10240) as usize),
        "boolmap" => v.as_object().is_some_and(|m| {
            !m.is_empty()
                && m.iter()
                    .all(|(k, x)| opts.contains(&json!(k)) && x.is_boolean())
        }),
        t => panic!("a type the pin does not know: {t}"),
    }
}

#[test]
fn every_write_the_terminal_makes_is_a_key_the_account_lets_a_terminal_change_in_a_shape_it_takes()
{
    let f = file();
    let mut keys: Vec<&str> = MAP.iter().map(|m| m.0).collect();
    keys.extend(heatsync_core::events::ALL.into_iter().map(|sw| sw.key()));
    keys.extend(crate::inline::KEYS.iter().map(|k| k.0));
    let mut wrote = 0;
    for key in keys {
        for pick in [0, 1, 2, 3] {
            // a pick the key has no word for is not one the screen can make
            let Some((site, value)) = crate::acctwrite::patch(key, pick) else {
                continue;
            };
            let at = format!("{key}={pick} -> {site}: {value}");
            let ext = catalog_key(&f, site);
            let spec = f["synced"]
                .get(&ext)
                .unwrap_or_else(|| panic!("{at}: the account does not carry this key"));
            assert!(
                UI_WRITABLE.contains(&site) || f["bridged"].as_array().unwrap().iter().any(|b| b["site"] == site),
                "{at}: the account takes this from a terminal only for its own settings and the extension's listed keys"
            );
            assert!(
                shape_ok(spec, &value),
                "{at}: not a value the catalog takes"
            );
            for list in ["retired", "local", "deviceLocal"] {
                assert!(!has(&f, list, &ext), "{at}: the catalog lists it as {list}");
            }
            wrote += 1;
        }
    }
    assert!(wrote > 80, "the scan saw the writes: {wrote}");
    // the tab bar's side is the extension's own layout: read, never written
    assert!(crate::acctwrite::patch("tab_pos", 1).is_none());
    assert!(f["extOnly"].to_string().contains("tabPosition"));
}

#[test]
fn the_account_keys_read_late_are_read_and_each_has_a_thing_to_do_here() {
    let f = file();
    // (the account's key, the config key that acts on it)
    for (site, key) in [
        ("confirmBan", "confirm_ban"),
        ("linkPreviewsEnabled", "link_previews"),
        ("animateEmotes", "animate_emotes"),
        ("hs_show_pronouns", "pronouns"),
        ("sevenTvPaints", "seventv_paints"),
        ("pickerRoomOnly", "picker_here"),
    ] {
        assert!(MAP.contains(&(key, site)), "{key} reads {site}");
        assert!(reads_site_key(site), "{site}: a patch naming it is read");
        assert!(f["synced"].get(catalog_key(&f, site)).is_some());
    }
    // the ban reasons are a list, not a switch: the account's text, one reason a line
    let e = &f["synced"]["modBanReasons"];
    assert_eq!(e["type"], "text");
    assert_eq!(e["maxLen"], REASONS_MAX);
    assert!(f["bridged"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["ext"] == "modBanReasons" && b["site"] == REASONS));
    assert!(reads_site_key(REASONS));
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
    // the site's bridge carries every option as its own site key: op, mop and re too
    let flags = &f["bridgedMaps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["ext"] == INLINE)
        .expect("the bridge names the map")["flags"];
    for (key, option) in crate::inline::KEYS {
        assert!(
            flags[option].is_string(),
            "{key}: the bridge carries {option} as a site key"
        );
    }
    // `moment` is the spike row's switch
    let mut read: Vec<&str> = crate::inline::KEYS.iter().map(|k| k.1).collect();
    read.extend(
        heatsync_core::events::ALL
            .iter()
            .filter_map(|sw| sw.inline_option()),
    );
    let unread: Vec<&&str> = options.iter().filter(|o| !read.contains(o)).collect();
    assert!(
        unread.is_empty(),
        "the account has options the terminal does not read: {unread:?}"
    );
    assert_eq!(
        e["default"]["moment"],
        heatsync_core::events::Switch::Spike.default_on(),
        "moment: what a new login starts as"
    );
}

/// the one-key exception above is for a site that has not moved yet. red as soon as the vendored
/// catalog, or the site's main beside this checkout, says emoji: then delete the exception and this.
#[test]
fn the_colon_list_exception_ends_when_the_sites_catalog_moves() {
    let default = |text: &str| {
        serde_json::from_str::<Value>(text).unwrap()["synced"]["colonListOrder"]["default"].clone()
    };
    assert_eq!(
        default(FILE),
        "emotes",
        "delete the colon_list exception and this test"
    );
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let site = std::process::Command::new("git")
        .arg("-C")
        .arg(std::path::Path::new(&home).join("projects/heatsync"))
        .args(["show", "origin/main:shared/settings-sync.vectors.json"])
        .env_remove("GIT_DIR")
        .output();
    let Some(out) = site.ok().filter(|o| o.status.success()) else {
        return;
    };
    assert_eq!(
        default(&String::from_utf8_lossy(&out.stdout)),
        "emotes",
        "the site moved: run scripts/sync-emote-vectors.sh, delete the colon_list exception and this test"
    );
}
