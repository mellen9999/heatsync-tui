//! runs core/tests/send-targets.vectors.json: where a line typed in a tab goes, which leg a switch
//! turns on, which leg the target key steps to. the file is the site's contract (vendored byte for
//! byte, see scripts/sync-emote-vectors.sh). a field or section this runner does not know is a failure,
//! never a skip.

use heatsync_core::sendto::Targets;
use serde_json::{Map, Value};

mod common;
use common::{known, obj, sha256, strs, Res};

const FILE: &str = include_str!("send-targets.vectors.json");

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    assert_eq!(
        sha256(FILE.as_bytes()),
        include_str!("send-targets.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-emote-vectors.sh"
    );
}

fn refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn targets(c: &Map<String, Value>) -> Targets {
    Targets::from_value(c.get("targets"))
}

fn section<'a>(f: &'a Value, name: &str) -> Res<&'a Vec<Value>> {
    f.get(name)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("no {name} section"))
}

fn resolve(f: &Value, fails: &mut Vec<String>) -> Res<usize> {
    let cases = section(f, "resolve")?;
    for c in cases {
        let o = obj(c, "resolve case")?;
        let name = o["name"].as_str().ok_or("a case has no name")?;
        known(
            o,
            &[
                "name", "targets", "linked", "want", "skip", "replyTo", "live",
            ],
            name,
        )?;
        let (linked, skip, live) = (
            strs(o.get("linked")),
            strs(o.get("skip")),
            strs(o.get("live")),
        );
        let got = targets(o).resolve(
            &refs(&linked),
            &refs(&skip),
            &refs(&live),
            o.get("replyTo").and_then(Value::as_str),
        );
        let want = strs(o.get("want"));
        if got != want {
            fails.push(format!("resolve: {name}: got {got:?}, want {want:?}"));
        }
    }
    Ok(cases.len())
}

fn toggle(f: &Value, fails: &mut Vec<String>) -> Res<usize> {
    let cases = section(f, "toggle")?;
    for c in cases {
        let o = obj(c, "toggle case")?;
        let name = o["name"].as_str().ok_or("a case has no name")?;
        known(
            o,
            &[
                "name", "targets", "linked", "platform", "on", "want", "skip", "live",
            ],
            name,
        )?;
        let (linked, skip, live) = (
            strs(o.get("linked")),
            strs(o.get("skip")),
            strs(o.get("live")),
        );
        let leg = o["platform"].as_str().ok_or("platform")?;
        let on = o["on"].as_bool().ok_or("on")?;
        let got = targets(o).toggled(&refs(&linked), &refs(&skip), &refs(&live), leg, on);
        // the choice every joined leg is written out as: {leg: bool}, or null
        let mut written = Map::new();
        if let Some(t) = &got {
            let mut e = Map::new();
            t.write(&mut e);
            written = e
                .get("sendTargets")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
        }
        let got_v = got.map(|_| Value::Object(written));
        let want = &o["want"];
        let same = match (&got_v, want) {
            (None, Value::Null) => true,
            // the same legs with the same switches, in whatever key order
            (Some(Value::Object(g)), Value::Object(w)) => g == w,
            _ => false,
        };
        if !same {
            fails.push(format!("toggle: {name}: got {got_v:?}, want {want}"));
        }
    }
    Ok(cases.len())
}

fn cycle(f: &Value, fails: &mut Vec<String>) -> Res<usize> {
    let cases = section(f, "cycle")?;
    for c in cases {
        let o = obj(c, "cycle case")?;
        let name = o["name"].as_str().ok_or("a case has no name")?;
        known(
            o,
            &["name", "targets", "linked", "want", "skip", "live"],
            name,
        )?;
        let (linked, skip, live) = (
            strs(o.get("linked")),
            strs(o.get("skip")),
            strs(o.get("live")),
        );
        let got = targets(o).next_leg(&refs(&linked), &refs(&skip), &refs(&live));
        let want = o["want"].as_str().map(String::from);
        if got != want {
            fails.push(format!("cycle: {name}: got {got:?}, want {want:?}"));
        }
    }
    Ok(cases.len())
}

#[test]
fn every_case_goes_where_the_site_sends_it() {
    let f = file();
    known(
        f.as_object().expect("an object"),
        &["about", "resolve", "toggle", "cycle"],
        "the file",
    )
    .unwrap();
    let mut fails = Vec::new();
    let n = resolve(&f, &mut fails).unwrap()
        + toggle(&f, &mut fails).unwrap()
        + cycle(&f, &mut fails).unwrap();
    assert!(n >= 70, "only {n} cases");
    assert!(
        fails.is_empty(),
        "{} of {n} cases differ from the site:\n{}",
        fails.len(),
        fails.join("\n")
    );
}
