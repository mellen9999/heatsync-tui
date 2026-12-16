use super::*;
use crate::i18n::LOCALES;

fn rows_of(pairs: &[(&str, &str, &str)]) -> Rows {
    pairs
        .iter()
        .map(|(k, e, t)| (k.to_string(), (e.to_string(), t.to_string())))
        .collect()
}

fn keys(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

#[test]
fn the_hash_is_fnv1a_32() {
    assert_eq!(hex(b""), "811c9dc5");
    assert_eq!(hex(b"a"), "e40c292c");
    assert_eq!(hex(b"foobar"), "bf9cf968");
    // the bytes of the utf-8, not the characters
    assert_eq!(hex("é".as_bytes()), hex(&[0xc3, 0xa9]));
}

#[test]
fn a_difference_gets_one_kind() {
    let ledger = rows_of(&[
        ("ok", "11111111", "22222222"),
        ("stale", "11111111", "22222222"),
        ("both", "11111111", "22222222"),
        ("tr", "11111111", "22222222"),
        ("gone", "11111111", "22222222"),
    ]);
    let now = rows_of(&[
        ("ok", "11111111", "22222222"),
        ("stale", "33333333", "22222222"),
        ("both", "33333333", "44444444"),
        ("tr", "11111111", "44444444"),
        ("fresh", "55555555", "66666666"),
    ]);
    let d = classify(&ledger, &now);
    assert_eq!(
        keys(&d.stale),
        ["stale"],
        "english changed, translations did not"
    );
    assert_eq!(keys(&d.both), ["both"]);
    assert_eq!(keys(&d.translation), ["tr"]);
    assert_eq!(keys(&d.new), ["fresh"]);
    assert_eq!(keys(&d.removed), ["gone"]);
    assert!(d.behind());
    assert_eq!(classify(&now, &now), Diff::default());
    assert!(message(&classify(&now, &now)).is_none());
}

#[test]
fn a_stale_key_fails_and_says_how_to_get_out() {
    let ledger = rows_of(&[("k.x", "11111111", "22222222")]);
    let now = rows_of(&[("k.x", "33333333", "22222222")]);
    let m = message(&classify(&ledger, &now)).expect("fails");
    assert!(
        m.contains("the english of `k.x` changed and no translation did"),
        "{m}"
    );
    assert!(m.contains("re-translate it in every language"), "{m}");
    assert!(m.contains("HS_LEDGER_SAME=k.x cargo test"), "{m}");
    assert!(
        !m.contains("behind"),
        "a stale key alone is not a refresh case: {m}"
    );
}

#[test]
fn every_other_difference_says_run_the_refresh() {
    let ledger = rows_of(&[("a", "11111111", "22222222"), ("b", "11111111", "22222222")]);
    let now = rows_of(&[("a", "11111111", "99999999"), ("c", "11111111", "22222222")]);
    let m = message(&classify(&ledger, &now)).expect("fails");
    assert!(
        m.contains(&format!(
            "the ledger is behind the locale files: run `{REFRESH}`"
        )),
        "{m}"
    );
    assert!(
        m.contains("a translation changed: a") && m.contains("new: c") && m.contains("removed: b"),
        "{m}"
    );
}

#[test]
fn a_long_list_is_cut_at_ten_a_kind() {
    let ledger = Rows::new();
    let now: Rows = (0..13)
        .map(|i| (format!("k{i:02}"), ("11111111".into(), "22222222".into())))
        .collect();
    let m = message(&classify(&ledger, &now)).expect("fails");
    assert!(m.contains("k09") && !m.contains("k10"), "{m}");
    assert!(m.contains("+3 more"), "{m}");
}

#[test]
fn the_refresh_refuses_a_stale_key_unless_it_is_named() {
    let ledger = rows_of(&[("s", "11111111", "22222222"), ("t", "11111111", "22222222")]);
    let now = rows_of(&[("s", "33333333", "22222222"), ("t", "11111111", "44444444")]);
    let none = BTreeSet::new();
    let err = refresh(&ledger, &now, &none).expect_err("stale key");
    assert!(err.contains("the english of `s` changed"), "{err}");
    let named: BTreeSet<String> = ["s".to_string()].into();
    let text = refresh(&ledger, &now, &named).expect("same meaning");
    assert_eq!(
        parse(&text).unwrap(),
        now,
        "both keys written, the stale one with its new english"
    );
    // naming a key that is not an english key is a typo, not a pass
    let typo: BTreeSet<String> = ["nope".to_string()].into();
    assert!(refresh(&ledger, &now, &typo).is_err());
    // nothing stale: the refresh just writes
    assert!(refresh(&now, &now, &none).is_ok());
}

#[test]
fn the_file_round_trips_and_a_bad_line_is_refused() {
    let r = rows_of(&[
        ("a.b", "0123abcd", "deadbeef"),
        ("c", "00000000", "ffffffff"),
    ]);
    let text = render(&r);
    assert!(text.starts_with("# "), "plain-words header first");
    assert_eq!(parse(&text).unwrap(), r);
    assert_eq!(text, render(&parse(&text).unwrap()), "byte for byte");
    for bad in [
        "k\t1234\t5678\n",
        "k\t0123abcd\n",
        "k\t0123ABCD\tdeadbeef\n",
        "\t0123abcd\tdeadbeef\n",
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_translation_hash_follows_every_language() {
    let mk = |de: &str, fr: Option<&str>| -> Locales {
        let mut l = Locales::new();
        l.insert("en".into(), [("k".to_string(), "hi".to_string())].into());
        l.insert("de".into(), [("k".to_string(), de.to_string())].into());
        l.insert(
            "fr".into(),
            fr.map(|v| [("k".to_string(), v.to_string())].into())
                .unwrap_or_default(),
        );
        l
    };
    let base = rows(&mk("hallo", Some("salut")));
    assert_ne!(
        base,
        rows(&mk("hallo!", Some("salut"))),
        "one translation moves it"
    );
    assert_ne!(base, rows(&mk("hallo", None)), "a missing line moves it");
    assert_eq!(
        base["k"].0,
        rows(&mk("x", None))["k"].0,
        "the english hash ignores translations"
    );
    // the codes and values cannot blur into each other
    assert_ne!(
        rows(&mk("ab", Some("c")))["k"].1,
        rows(&mk("a", Some("bc")))["k"].1
    );
}

/// the real check. `HS_LEDGER=write` (with `HS_LEDGER_SAME=key1,key2` for english edits that kept their
/// meaning) rewrites the file instead, and refuses while a stale key is not named.
#[test]
fn the_ledger_matches_the_locale_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let locales = read_locales(&root.join("locales"), &LOCALES);
    let now = rows(&locales);
    assert!(now.len() > 200, "{} english keys", now.len());
    let file = root.join(FILE);
    let have = std::fs::read_to_string(&file).unwrap_or_default();
    let ledger = parse(&have).unwrap_or_else(|e| panic!("{e}"));
    if std::env::var("HS_LEDGER").as_deref() == Ok("write") {
        let same: BTreeSet<String> = std::env::var("HS_LEDGER_SAME")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .collect();
        match refresh(&ledger, &now, &same) {
            Ok(text) => std::fs::write(&file, text).expect("write the ledger"),
            Err(why) => panic!("not refreshed:\n{why}"),
        }
    } else if let Some(m) = message(&classify(&ledger, &now)) {
        panic!("{m}");
    }
}
