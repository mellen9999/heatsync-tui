use super::*;
use std::path::Path;

const REGEN: &str = "HS_NOTICES=write cargo test -p heatsync-tui notices";

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
}

/// the packaged crate (the AUR build runs its tests from the unpacked .crate) has no workspace around it
fn in_workspace() -> bool {
    root().join("core/Cargo.toml").is_file() && root().join("Cargo.lock").is_file()
}

#[test]
fn the_list_is_every_registry_package_in_the_lock_file() {
    if !in_workspace() {
        return;
    }
    let lock = locked(&std::fs::read_to_string(root().join("Cargo.lock")).expect("Cargo.lock"));
    let shown = listed(TEXT);
    assert!(
        lock.len() > 100,
        "the lock file read as {} packages",
        lock.len()
    );
    let few = |d: std::collections::btree_set::Difference<'_, String>| {
        let all: Vec<_> = d.collect();
        let more = all.len().saturating_sub(10);
        format!(
            "{:?}{}",
            &all[..all.len() - more],
            if more > 0 {
                format!(" +{more} more")
            } else {
                String::new()
            }
        )
    };
    let (new, gone) = (few(lock.difference(&shown)), few(shown.difference(&lock)));
    assert!(
        lock == shown,
        "THIRD-PARTY-NOTICES.txt is out of date: not in it {new}, no longer used {gone}. regenerate it: {REGEN}"
    );
}

#[test]
fn the_two_copies_are_one_file() {
    if !in_workspace() {
        return;
    }
    let top = std::fs::read_to_string(root().join("THIRD-PARTY-NOTICES.txt")).expect("root copy");
    assert!(
        top == TEXT,
        "the copy at the repo root differs from tui/'s. regenerate both: {REGEN}"
    );
}

#[test]
fn the_file_carries_texts_and_no_machine_or_version() {
    assert!(TEXT.contains("== licence texts =="));
    assert!(TEXT.contains("Permission is hereby granted, free of charge"));
    assert!(TEXT.contains("Apache License"));
    for bad in ["/home/", "/Users/", "C:\\", "\r"] {
        assert!(!TEXT.contains(bad), "{bad:?} in the notices");
    }
}

#[test]
fn the_parsers_read_the_lists() {
    let lock =
        "[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"registry+https://x\"\n\n\
                [[package]]\nname = \"mine\"\nversion = \"0.1.0\"\n\n\
                [[package]]\nname = \"b\"\nversion = \"2.0.0\"\nsource = \"git+https://y\"\n\n\
                [[package]]\nname = \"c\"\nversion = \"3.1.0\"\nsource = \"registry+https://x\"\n";
    let want: std::collections::BTreeSet<String> = ["a 1.0.0", "c 3.1.0"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(locked(lock), want);
    let file = "top\n\n== packages ==\na 1.0.0 — MIT — https://x\nc 3.1.0 — MIT — https://y\n\n== licence texts ==\nz 9 — no\n";
    assert_eq!(listed(file), want);
}

/// `HS_NOTICES=write cargo test -p heatsync-tui notices` rewrites both copies; `HS_NOTICES=check` only
/// compares what it would write (to prove the output is the same every time). plain runs do nothing here.
#[test]
fn regenerate_the_file_on_request() {
    let mode = std::env::var("HS_NOTICES").unwrap_or_default();
    if mode.is_empty() {
        return;
    }
    let made = gen::make(root());
    if mode == "write" {
        std::fs::write(root().join("THIRD-PARTY-NOTICES.txt"), &made.text)
            .expect("write root copy");
        std::fs::write(root().join("tui/THIRD-PARTY-NOTICES.txt"), &made.text)
            .expect("write tui copy");
        eprintln!(
            "notices: {} bytes, {} packages, {} texts, {} with no licence file: {:?}",
            made.text.len(),
            made.packages,
            made.texts,
            made.no_file.len(),
            made.no_file
        );
    } else {
        assert!(made.text == TEXT, "the file would change: {REGEN}");
    }
}
