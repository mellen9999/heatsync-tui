//! the words a person reads match the emote design: your emotes are a plain saved list, no inventory, no slots, no
//! visible cap. a fixed list of copy paths (never a code identifier) is scanned for `inventory`, `slot(s)`, `5,000` /
//! `5000` and `bring your emotes`; locale files are read by value, so a key's name never trips it. nothing is
//! allowed to hit today. an exception would be named here by exact path or key with its reason
use regex::Regex;
use std::fs;
use std::path::Path;

// every file a person reads outside the locale files (those are all of locales/*.txt). they sit above the crate:
// the published crate is built alone, so they are only read in the workspace
const COPY: &[&str] = &[
    "../README.md",
    "../CONTRIBUTING.md",
    "../SECURITY.md",
    "../Cargo.toml",
    "../tui/Cargo.toml",
    "Cargo.toml",
    "../packaging/aur/PKGBUILD",
    "../packaging/nfpm.yaml",
    "../packaging/winget/HeatSync.TUI.yaml",
    "../packaging/winget/HeatSync.TUI.installer.yaml",
    "../packaging/winget/HeatSync.TUI.locale.en-US.yaml",
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn words() -> Regex {
    Regex::new(r"(?i)\binvent|\bslot|\b5,?000\b|bring your emotes").unwrap()
}

#[test]
fn locale_values_say_no_inventory_slots_or_cap() {
    let re = words();
    let mut bad = vec![];
    let mut files: Vec<_> = fs::read_dir(root().join("locales"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    assert!(files.len() >= 34, "{} locale files", files.len());
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        for (i, l) in text.lines().enumerate() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            if !l.starts_with('#') && re.is_match(v) {
                bad.push(format!(
                    "{}:{}: {k}: {v}",
                    f.file_name().unwrap().to_string_lossy(),
                    i + 1
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "old emote words in locale values:\n{}",
        bad.join("\n")
    );
}

#[test]
fn copy_paths_say_no_inventory_slots_or_cap() {
    // the published crate is built alone, with nothing above it
    if !root().join("../tui/src").is_dir() {
        return;
    }
    let re = words();
    let mut bad = vec![];
    for rel in COPY {
        let text = fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        for (i, l) in text.lines().enumerate() {
            if re.is_match(l) {
                bad.push(format!(
                    "{rel}:{}: {}",
                    i + 1,
                    l.trim().chars().take(100).collect::<String>()
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "old emote words in copy:\n{}",
        bad.join("\n")
    );
}
