//! runs core/tests/send-limits.vectors.json: how long a line is against each platform's cap. the file
//! is the site's contract (vendored byte for byte, see scripts/sync-emote-vectors.sh). a field or a
//! platform this runner does not know is a failure, never a skip.

use heatsync_core::sendto::{cost, too_long};
use heatsync_core::Platform;
use serde_json::Value;

mod common;
use common::{known, obj, sha256};

const FILE: &str = include_str!("send-limits.vectors.json");

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("send-limits.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

#[test]
fn every_line_costs_what_the_site_says() {
    let f: Value = serde_json::from_str(FILE).expect("the vector file is json");
    known(f.as_object().unwrap(), &["about", "cases"], "the file").unwrap();
    let cases = f["cases"].as_array().expect("cases");
    assert!(cases.len() >= 16, "only {} cases", cases.len());
    let mut fails = Vec::new();
    for c in cases {
        let o = obj(c, "case").unwrap();
        let name = o["name"].as_str().expect("name");
        known(o, &["name", "platform", "parts", "cost", "tooLong"], name).unwrap();
        let platform = match o["platform"].as_str().expect("platform") {
            "twitch" => Platform::Twitch,
            "kick" => Platform::Kick,
            "youtube" => Platform::Youtube,
            p => panic!("{name}: a platform this runner does not know: {p}"),
        };
        let mut text = String::new();
        for part in o["parts"].as_array().expect("parts") {
            let p = obj(part, name).unwrap();
            known(p, &["s", "n"], name).unwrap();
            text.push_str(
                &p["s"]
                    .as_str()
                    .expect("s")
                    .repeat(p["n"].as_u64().expect("n") as usize),
            );
        }
        let (got, long) = (cost(platform, &text), too_long(platform, &text));
        if got != o["cost"].as_u64().expect("cost") as usize || long != (o["tooLong"] == true) {
            fails.push(format!("{name}: cost {got} / tooLong {long}"));
        }
    }
    assert!(
        fails.is_empty(),
        "{} cases differ from the site:\n{}",
        fails.len(),
        fails.join("\n")
    );
}
