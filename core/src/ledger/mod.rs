//! the translation ledger: `i18n-ledger.txt` ties each english line to the translations made from it.
//! without it an english edit looked finished while 33 languages kept saying the old thing. one line per
//! english key, sorted, tab-separated: `key`, `en` (a hash of the english value), `tr` (a hash of every
//! other language's value for the key). the test in `tests.rs` recomputes both from `locales/` and fails when
//! they differ; `HS_LEDGER=write cargo test -p heatsync-core --lib ledger` rewrites the file. tests only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// the file, next to Cargo.toml and out of `locales/` (the app loads everything in there)
pub const FILE: &str = "i18n-ledger.txt";
pub const REFRESH: &str = "HS_LEDGER=write cargo test -p heatsync-core --lib ledger";
const SAME_PREFIX: &str = "HS_LEDGER=write HS_LEDGER_SAME=";
const SAME_SUFFIX: &str = " cargo test -p heatsync-core --lib ledger";

/// the command that marks keys as "same meaning" (a typo, a capital in the english)
pub fn same_command(keys: &str) -> String {
    format!("{SAME_PREFIX}{keys}{SAME_SUFFIX}")
}

const HEAD: &str = "\
# translation ledger. one line per english key: key, a hash of the english, a hash of every translation of it.
# the tests fail when an english line changed and no translation did, or when this file is behind the locales.
# refresh it with: HS_LEDGER=write cargo test -p heatsync-core --lib ledger
# an english edit that kept its meaning (a typo, a capital): HS_LEDGER=write HS_LEDGER_SAME=key1,key2 cargo test -p heatsync-core --lib ledger
";

/// FNV-1a, 32 bit
pub fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
    })
}

fn hex(bytes: &[u8]) -> String {
    format!("{:08x}", fnv1a(bytes))
}

/// language code → key → raw value, as written in the files (no unescaping)
pub type Locales = BTreeMap<String, BTreeMap<String, String>>;

/// `key` → (en hash, tr hash)
pub type Rows = BTreeMap<String, (String, String)>;

/// read `<dir>/<code>.txt` for each code: `key=value` lines, `#` lines skipped, the last of a repeated key wins
pub fn read_locales(dir: &Path, codes: &[&str]) -> Locales {
    codes
        .iter()
        .map(|c| {
            let src = std::fs::read_to_string(dir.join(format!("{c}.txt")))
                .unwrap_or_else(|e| panic!("locales/{c}.txt: {e}"));
            let map = src
                .lines()
                .filter(|l| !l.starts_with('#'))
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.trim().to_string(), v.to_string()))
                .collect();
            (c.to_string(), map)
        })
        .collect()
}

/// both hashes for every english key. `tr` covers every other language in sorted code order, each as
/// `<code> 0 <value, empty when it lacks the key> 0`, so adding or dropping a language changes every `tr`.
pub fn rows(locales: &Locales) -> Rows {
    let en = &locales["en"];
    en.iter()
        .map(|(k, v)| {
            let mut all = Vec::new();
            for (code, map) in locales.iter().filter(|(c, _)| c.as_str() != "en") {
                all.extend_from_slice(code.as_bytes());
                all.push(0);
                all.extend_from_slice(map.get(k).map(String::as_bytes).unwrap_or_default());
                all.push(0);
            }
            (k.clone(), (hex(v.as_bytes()), hex(&all)))
        })
        .collect()
}

pub fn render(rows: &Rows) -> String {
    let mut out = String::from(HEAD);
    for (k, (en, tr)) in rows {
        out.push_str(&format!("{k}\t{en}\t{tr}\n"));
    }
    out
}

pub fn parse(text: &str) -> Result<Rows, String> {
    let mut rows = Rows::new();
    for (i, l) in text.lines().enumerate() {
        if l.starts_with('#') || l.trim().is_empty() {
            continue;
        }
        let p: Vec<&str> = l.split('\t').collect();
        let ok = |h: &str| {
            h.len() == 8
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        if p.len() != 3 || p[0].is_empty() || !ok(p[1]) || !ok(p[2]) {
            return Err(format!(
                "{FILE} line {}: not `key<TAB>en<TAB>tr`. regenerate it: {REFRESH}",
                i + 1
            ));
        }
        rows.insert(p[0].to_string(), (p[1].to_string(), p[2].to_string()));
    }
    Ok(rows)
}

/// every difference between the ledger and the files, by kind
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// the english changed and no translation did
    pub stale: Vec<String>,
    /// the english and the translations both changed
    pub both: Vec<String>,
    /// a translation changed, the english did not
    pub translation: Vec<String>,
    /// a key the ledger has never seen
    pub new: Vec<String>,
    /// a key the ledger has and the english no longer does
    pub removed: Vec<String>,
}

impl Diff {
    pub fn behind(&self) -> bool {
        !(self.both.is_empty()
            && self.translation.is_empty()
            && self.new.is_empty()
            && self.removed.is_empty())
    }
}

/// the one place a difference gets its kind
pub fn classify(ledger: &Rows, now: &Rows) -> Diff {
    let mut d = Diff::default();
    for (k, (en, tr)) in now {
        match ledger.get(k) {
            None => d.new.push(k.clone()),
            Some((oe, ot)) => match (oe != en, ot != tr) {
                (true, false) => d.stale.push(k.clone()),
                (true, true) => d.both.push(k.clone()),
                (false, true) => d.translation.push(k.clone()),
                (false, false) => {}
            },
        }
    }
    d.removed = ledger
        .keys()
        .filter(|k| !now.contains_key(*k))
        .cloned()
        .collect();
    d
}

fn few(keys: &[String]) -> String {
    let shown = keys.iter().take(10).cloned().collect::<Vec<_>>().join(", ");
    match keys.len().saturating_sub(10) {
        0 => shown,
        n => format!("{shown} +{n} more"),
    }
}

/// what a failing check says; None when the ledger is current
pub fn message(d: &Diff) -> Option<String> {
    let mut lines: Vec<String> = d
        .stale
        .iter()
        .take(10)
        .map(|k| {
            format!(
                "the english of `{k}` changed and no translation did. re-translate it in every language, or if the meaning did not change (a typo, a capital) run `{}`",
                same_command(k)
            )
        })
        .collect();
    if d.stale.len() > 10 {
        lines.push(format!("+{} more stale", d.stale.len() - 10));
    }
    if d.behind() {
        lines.push(format!(
            "the ledger is behind the locale files: run `{REFRESH}`"
        ));
        for (what, keys) in [
            ("english and translations changed", &d.both),
            ("a translation changed", &d.translation),
            ("new", &d.new),
            ("removed", &d.removed),
        ] {
            if !keys.is_empty() {
                lines.push(format!("  {what}: {}", few(keys)));
            }
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// the new ledger, or why not: a stale key is never carried over unless it is named as same-meaning
pub fn refresh(ledger: &Rows, now: &Rows, same: &BTreeSet<String>) -> Result<String, String> {
    if let Some(k) = same.iter().find(|k| !now.contains_key(*k)) {
        return Err(format!("`{k}` named as same-meaning is not an english key"));
    }
    let d = classify(ledger, now);
    let open: Vec<String> = d
        .stale
        .iter()
        .filter(|k| !same.contains(*k))
        .cloned()
        .collect();
    if open.is_empty() {
        Ok(render(now))
    } else {
        Err(message(&Diff {
            stale: open,
            ..Diff::default()
        })
        .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests;
