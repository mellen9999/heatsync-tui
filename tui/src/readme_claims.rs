//! the readme can't fall behind the app: this fails the build when it names a key, command or flag
//! the source doesn't have, holds a number that goes stale (a version, a date, a size), runs a
//! line past 300 chars, or links a file that isn't there. the full key and command lists live in
//! the app (`?`, `/help`), the readme only points at them.

use crate::keyhelp::NORMAL;
use std::path::Path;

fn readme() -> String {
    // the repo's README sits above the crate; the published crate carries it at its own root
    // (Cargo.toml readme = "../README.md"), so the AUR build's check() finds it there
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(dir.join("README.md"))
        .or_else(|_| std::fs::read_to_string(dir.join("../README.md")))
        .expect("README.md next to the crate or one level up")
}

/// lines outside fenced code blocks, with their 1-based number.
fn prose(text: &str) -> Vec<(usize, &str)> {
    let mut fenced = false;
    let mut out = Vec::new();
    for (i, l) in text.lines().enumerate() {
        if l.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            out.push((i + 1, l));
        }
    }
    out
}

/// the lines inside fenced code blocks.
fn fenced(text: &str) -> Vec<&str> {
    let mut on = false;
    let mut out = Vec::new();
    for l in text.lines() {
        if l.trim_start().starts_with("```") {
            on = !on;
        } else if on {
            out.push(l);
        }
    }
    out
}

/// the `code spans` of one line.
fn spans(line: &str) -> Vec<&str> {
    line.split('`').skip(1).step_by(2).collect()
}

/// why a prose line holds a number that goes stale, if it does.
fn volatile(line: &str) -> Option<String> {
    let b = line.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    for i in 0..b.len() {
        if !digit(i) || (i > 0 && digit(i - 1)) {
            continue;
        }
        let mut j = i;
        while digit(j) {
            j += 1;
        }
        // 1.2 or 1.2.3
        if b.get(j) == Some(&b'.') && digit(j + 1) {
            return Some(format!("version-like number in `{line}`"));
        }
        // 2026-12-11
        if j - i == 4
            && b.get(j) == Some(&b'-')
            && digit(j + 1)
            && digit(j + 2)
            && b.get(j + 3) == Some(&b'-')
            && digit(j + 4)
            && digit(j + 5)
        {
            return Some(format!("date in `{line}`"));
        }
        // 25MB, 2 gb
        let rest = line[j..].trim_start_matches(' ').to_ascii_lowercase();
        for unit in ["kb", "mb", "gb", "tb"] {
            if rest.starts_with(unit)
                && !rest[unit.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                return Some(format!("size in `{line}`"));
            }
        }
    }
    None
}

/// the target of every markdown link `](target)` in a line.
fn links(line: &str) -> Vec<&str> {
    line.split("](")
        .skip(1)
        .filter_map(|r| r.split(')').next())
        .collect()
}

/// the readme section under `## name`, as lines.
fn section<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("## {name}");
    text.lines()
        .skip_while(|l| *l != head)
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .collect()
}

/// is `key` (as a readme code span spells it) a key the `?` list names?
fn is_listed_key(key: &str) -> bool {
    if let Some(n) = key.strip_prefix("alt+") {
        return n.len() == 1
            && "123456789".contains(n)
            && NORMAL.iter().any(|(k, _)| *k == "alt+1-9");
    }
    let name = key.strip_prefix("ctrl+").unwrap_or(key);
    NORMAL
        .iter()
        .flat_map(|(k, _)| k.split(' '))
        .map(|p| p.strip_prefix("ctrl+").unwrap_or(p))
        .any(|p| p == name)
}

/// the command a span names (`/timeout <user>` -> `timeout`); a bare `/` is the search key.
fn command_in(span: &str) -> Option<&str> {
    let word = span.strip_prefix('/')?.split(' ').next()?;
    (word.starts_with(|c: char| c.is_ascii_lowercase()) && !word.contains('/')).then_some(word)
}

#[test]
fn every_command_the_readme_names_exists() {
    let text = readme();
    let mut seen = 0;
    for (n, l) in prose(&text) {
        for s in spans(l) {
            if let Some(w) = command_in(s) {
                seen += 1;
                assert!(
                    heatsync_core::cmds::find(w).is_some(),
                    "README.md:{n} names /{w}, which is no command"
                );
            }
        }
    }
    assert!(seen > 0, "the readme names no command: the scan is blind");
}

#[test]
fn every_key_the_readme_names_is_in_the_list() {
    let text = readme();
    let keys = section(&text, "keys");
    let mut seen = 0;
    for l in &keys {
        for s in spans(l) {
            if command_in(s).is_some() {
                continue;
            }
            seen += 1;
            assert!(
                is_listed_key(s),
                "README.md keys name `{s}`, which the ? list does not"
            );
        }
    }
    assert!(seen >= 5, "the readme's keys section names {seen} keys");
    assert!(
        keys.iter().any(|l| l.contains("`?`")),
        "the readme must say where the full list lives (`?`)"
    );
}

#[test]
fn the_run_forms_use_flags_and_subcommands_main_knows() {
    let text = readme();
    let main = include_str!("./main.rs");
    let mut seen = 0;
    for l in fenced(&text) {
        let mut words = l.split('#').next().unwrap_or("").split_whitespace();
        if words.next() != Some("heatsync-tui") {
            continue;
        }
        let rest: Vec<&str> = words.collect();
        // a lone word is a subcommand (`login`), several are channels
        let named = rest.iter().filter(|w| w.starts_with("--")).chain(
            rest.first()
                .filter(|w| rest.len() == 1 && !w.starts_with("--")),
        );
        for w in named {
            seen += 1;
            // read where the arguments are matched or scanned: the word sitting in some other string of
            // main.rs is not a claim kept
            let read = [format!("a == \"{w}\""), format!("Some(\"{w}\")")]
                .iter()
                .any(|form| main.contains(form.as_str()));
            assert!(
                read,
                "README.md runs `heatsync-tui {w}`, which main.rs does not read"
            );
        }
    }
    assert!(seen >= 2, "no run forms found: the scan is blind");
}

#[test]
fn no_stale_numbers_outside_code_blocks() {
    for (n, l) in prose(&readme()) {
        if let Some(why) = volatile(l) {
            panic!("README.md:{n}: {why}");
        }
    }
}

#[test]
fn no_line_runs_past_300_chars() {
    for (n, l) in readme().lines().enumerate() {
        assert!(
            l.chars().count() <= 300,
            "README.md:{} is {} chars",
            n + 1,
            l.chars().count()
        );
    }
}

#[test]
fn relative_links_point_at_files_that_exist() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = if dir.join("README.md").exists() {
        dir
    } else {
        dir.parent().expect("crate dir has a parent")
    };
    for (n, l) in prose(&readme()) {
        for t in links(l) {
            if t.contains("://") || t.starts_with("mailto:") || t.starts_with('#') {
                continue;
            }
            let file = t.split('#').next().unwrap_or(t);
            assert!(
                base.join(file).exists(),
                "README.md:{n} links {t}, which is not there"
            );
        }
    }
}

/// pictures are linked by their address on github (relative links break on crates.io), so the
/// check that the file is there looks it up in the repo. the published crate carries no `docs/`.
#[test]
fn the_pictures_the_readme_shows_are_in_the_repo() {
    const RAW: &str = "https://raw.githubusercontent.com/mellen9999/heatsync-tui/main/";
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if dir.join("README.md").exists() {
        return;
    }
    let root = dir.parent().expect("crate dir has a parent");
    let mut seen = 0;
    for (n, l) in prose(&readme()) {
        for t in links(l).into_iter().filter(|t| t.starts_with(RAW)) {
            seen += 1;
            let file = &t[RAW.len()..];
            assert!(
                root.join(file).exists(),
                "README.md:{n} shows {t}, which is not in the repo"
            );
        }
    }
    assert!(seen >= 1, "the readme shows no picture: the scan is blind");
}

#[test]
fn the_scanners_see_what_they_should() {
    assert!(volatile("v9.9.9 is out").is_some());
    assert!(volatile("shipped 2026-12-11").is_some());
    assert!(volatile("about 25MB resident").is_some());
    assert!(volatile("uses 2 gb").is_some());
    assert!(volatile("64-bit, mode 0600, SHA256SUMS, 10 or newer").is_none());
    assert_eq!(command_in("/timeout <user>"), Some("timeout"));
    assert_eq!(command_in("/"), None);
    assert_eq!(command_in("~/.config/heatsync"), None);
    assert!(is_listed_key("alt+3") && is_listed_key("ctrl+u") && is_listed_key("?"));
    assert!(!is_listed_key("alt+0") && !is_listed_key("Z"));
    assert_eq!(
        links("[a](b.md) and [c](https://x.y)"),
        ["b.md", "https://x.y"]
    );
}

/// the rust the readme tells a `cargo install` to bring is the one the crate declares: a reader on an older
/// compiler is stopped by cargo with a clean line only when `rust-version` says so.
#[test]
fn the_rust_the_readme_asks_for_is_the_one_the_crate_declares() {
    let text = readme();
    let said = fenced(&text)
        .into_iter()
        .find_map(|l| l.strip_prefix("# rust ")?.strip_suffix(" or newer"))
        .expect("the readme's cargo install block names the rust it needs (`# rust X or newer`)")
        .to_string();
    // core's manifest is read where it is, never compiled in: the crate as published (crates.io, the arch
    // package, whose build runs these tests) holds this crate alone, so a path out of it would not compile there
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core");
    let mut manifests = vec![("tui", include_str!("../Cargo.toml").to_string())];
    if core.is_dir() {
        let toml = std::fs::read_to_string(core.join("Cargo.toml")).expect("core/Cargo.toml");
        manifests.push(("core", toml));
    }
    for (name, toml) in manifests {
        let declared = toml
            .lines()
            .find_map(|l| l.strip_prefix("rust-version = \""))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap_or_else(|| panic!("{name}/Cargo.toml declares no rust-version"));
        assert_eq!(
            declared, said,
            "{name}/Cargo.toml rust-version vs the readme"
        );
    }
}
