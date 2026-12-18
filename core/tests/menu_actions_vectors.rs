//! runs core/tests/menu-actions.vectors.json: the colour of each action word in a message menu, one
//! map for every heatsync app. the file is the site's (vendored byte for byte, see
//! scripts/sync-emote-vectors.sh). a field, a kind or a slot this runner does not know is a failure,
//! never a skip.

use heatsync_core::menuact::{kind, Kind};
use serde_json::Value;

mod common;
use common::{known, sha256};

const FILE: &str = include_str!("menu-actions.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("menu-actions.vectors.sha256").trim(),
        "the vendored map was edited: refresh it with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn the_map_is_one_this_port_knows() {
    let f: Value = serde_json::from_str(FILE).expect("the map is json");
    known(
        f.as_object().unwrap(),
        &[
            "about", "version", "bold", "extra", "slots", "kinds", "actions",
        ],
        "the file",
    )
    .unwrap();
    assert_eq!(f["version"], 1);
    assert_eq!(
        f["bold"], true,
        "an action word is bold: colour is never the only sign of it"
    );
    assert_eq!(f["extra"], "dim");
}

#[test]
fn every_kind_is_drawn_in_the_slot_the_map_names() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    let kinds = f["kinds"].as_object().expect("kinds");
    assert_eq!(
        kinds.len(),
        Kind::ALL.len(),
        "a kind this port does not know"
    );
    let slots: Vec<&str> = f["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    for k in Kind::ALL {
        let slot = kinds
            .get(k.name())
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("the map has no kind {}", k.name()));
        assert_eq!(k.slot(), slot, "{}", k.name());
        assert!(slots.contains(&slot), "{slot} is not a slot of the map");
    }
}

#[test]
fn every_action_has_the_kind_the_map_says() {
    let f: Value = serde_json::from_str(FILE).unwrap();
    let actions = f["actions"].as_object().expect("actions");
    assert!(actions.len() > 40, "only {} actions", actions.len());
    for (id, k) in actions {
        assert_eq!(kind(id).map(Kind::name), k.as_str(), "{id}");
    }
    assert_eq!(kind("no_such_action"), None);
}
