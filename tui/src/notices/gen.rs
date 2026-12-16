//! writes THIRD-PARTY-NOTICES.txt: `HS_NOTICES=write cargo test -p heatsync-tui notices` (tests only,
//! never part of the program). it asks cargo for the package list and reads the licence files from the
//! local cargo registry; nothing is downloaded. the output is sorted and holds no date and no path, so
//! the same lock file gives the same bytes anywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// file names (lowercased start) that hold a licence or a copyright notice at a crate's root
const LICENCE_FILES: [&str; 6] = [
    "license",
    "licence",
    "copying",
    "notice",
    "unlicense",
    "copyright",
];

struct Pkg {
    name: String,
    version: String,
    expr: String,
    repo: String,
    authors: Vec<String>,
    dir: PathBuf,
    license_file: Option<String>,
}

impl Pkg {
    fn id(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

/// one distinct licence body, with who uses it and each package's own copyright lines
#[derive(Default)]
struct Text {
    body: String,
    users: BTreeSet<String>,
    copyrights: BTreeMap<String, BTreeSet<String>>,
}

/// what the generator found, for the report
pub struct Made {
    pub text: String,
    pub packages: usize,
    pub texts: usize,
    pub no_file: Vec<String>,
}

fn packages(root: &Path) -> Vec<Pkg> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .current_dir(root)
        .output()
        .expect("cargo metadata did not start");
    assert!(
        out.status.success(),
        "cargo metadata failed (the registry sources must be on this machine: run cargo build first)"
    );
    let v: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata is not json");
    let s = |p: &Value, k: &str| p[k].as_str().unwrap_or("").to_string();
    let mut all: Vec<Pkg> = v["packages"]
        .as_array()
        .expect("no packages")
        .iter()
        .filter(|p| {
            p["source"]
                .as_str()
                .is_some_and(|s| s.starts_with("registry+"))
        })
        .map(|p| Pkg {
            name: s(p, "name"),
            version: s(p, "version"),
            expr: s(p, "license"),
            repo: s(p, "repository"),
            authors: p["authors"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .map(author_name)
                        .collect()
                })
                .unwrap_or_default(),
            dir: Path::new(&s(p, "manifest_path"))
                .parent()
                .expect("manifest has a folder")
                .to_path_buf(),
            license_file: p["license_file"].as_str().map(str::to_string),
        })
        .collect();
    all.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    all
}

/// `Name <mail>` → `Name`: the notice names people, it does not carry their addresses
fn author_name(a: &str) -> String {
    a.split('<').next().unwrap_or("").trim().to_string()
}

/// the licence files a package ships, in a fixed order, as normalised text
fn files(p: &Pkg) -> Vec<String> {
    let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
    for e in std::fs::read_dir(&p.dir).expect("package folder").flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if e.path().is_file() && LICENCE_FILES.iter().any(|l| name.starts_with(l)) {
            paths.insert(e.path());
        }
    }
    if let Some(f) = &p.license_file {
        let at = p.dir.join(f);
        if at.is_file() {
            paths.insert(at);
        }
    }
    paths
        .iter()
        .map(|f| {
            normalise(&String::from_utf8_lossy(
                &std::fs::read(f).expect("licence file"),
            ))
        })
        .filter(|t| !t.trim().is_empty())
        .collect()
}

/// lf line ends, no trailing spaces, no byte-order mark, no blank lines at the ends
fn normalise(t: &str) -> String {
    let t = t
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<&str> = t.lines().map(str::trim_end).collect();
    lines.join("\n").trim_matches('\n').to_string()
}

/// a line that names a rights holder: `Copyright (c) 2014 Name`, `Copyright The Foo Authors`, `(c) 2014 …`,
/// `© …`. a template line (`Copyright [yyyy] [name of copyright owner]`) is licence text, not a holder, and
/// neither is a clause that happens to start `(c) You must …`.
fn is_copyright(line: &str) -> bool {
    let t = line.trim();
    let year = t
        .as_bytes()
        .windows(4)
        .any(|w| w.iter().all(u8::is_ascii_digit));
    let low = t.to_lowercase();
    if low.contains("[yyyy]") || low.contains("[name") {
        return false;
    }
    t.starts_with("Copyright")
        || t.starts_with("COPYRIGHT")
        || t.starts_with('©')
        || (t.starts_with("(c)") && year)
}

/// (copyright lines, the text without them): two texts that differ only in their holders share a body
fn split(text: &str) -> (Vec<String>, String) {
    let mut holders = Vec::new();
    let mut rest: Vec<&str> = Vec::new();
    for l in text.lines() {
        if is_copyright(l) {
            holders.push(l.trim().to_string());
        } else {
            rest.push(l);
        }
    }
    let mut out: Vec<&str> = Vec::new();
    for l in rest {
        if l.trim().is_empty() && out.last().is_none_or(|p| p.trim().is_empty()) {
            continue;
        }
        out.push(l);
    }
    (holders, out.join("\n").trim_matches('\n').to_string())
}

/// the key two bodies share when only spacing and wrapping differ
fn key(body: &str) -> String {
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// which licence a body is, for the packages that ship none: only the two this lock needs
fn spdx(body: &str) -> Option<&'static str> {
    let low = key(body).to_lowercase();
    if low.contains("apache license version 2.0, january 2004") && !low.contains("llvm") {
        Some("Apache-2.0")
    } else if low.contains("permission is hereby granted, free of charge")
        && !low.contains("unicode")
        && !low.contains("data files")
    {
        Some("MIT")
    } else {
        None
    }
}

/// the ids in a licence expression (`MIT OR Apache-2.0`, `MIT/Apache-2.0`, `(MIT OR …) AND …`)
fn ids(expr: &str) -> Vec<String> {
    expr.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
        .filter(|w| !w.is_empty() && !matches!(*w, "OR" | "AND" | "WITH"))
        .map(str::to_string)
        .collect()
}

fn wrap(label: &str, items: &[String], width: usize) -> String {
    let mut out = String::new();
    let mut line = label.to_string();
    for (i, it) in items.iter().enumerate() {
        let piece = if i + 1 < items.len() {
            format!("{it}, ")
        } else {
            it.clone()
        };
        if line.len() + piece.trim_end().len() > width && line.trim() != label.trim() {
            out.push_str(line.trim_end());
            out.push('\n');
            line = "  ".to_string();
        }
        line.push_str(&piece);
    }
    out.push_str(line.trim_end());
    out
}

pub fn make(root: &Path) -> Made {
    let pkgs = packages(root);
    let mut texts: BTreeMap<String, Text> = BTreeMap::new();
    let mut no_file = Vec::new();
    for p in &pkgs {
        let fs = files(p);
        if fs.is_empty() {
            no_file.push(p.id());
        }
        for f in fs {
            let (holders, body) = split(&f);
            if body.is_empty() {
                continue;
            }
            let t = texts.entry(key(&body)).or_default();
            if t.body.is_empty() {
                t.body = body;
            }
            t.users.insert(p.id());
            for h in holders {
                t.copyrights.entry(h).or_default().insert(p.id());
            }
        }
    }
    // a package with no licence file: its authors' name, and the standard text of each licence it names, taken
    // from the most-shared identical text another package ships
    for p in pkgs.iter().filter(|p| no_file.contains(&p.id())) {
        let holder = if p.authors.is_empty() {
            format!("copyright the {} authors", p.name)
        } else {
            format!("copyright {}", p.authors.join(", "))
        };
        let mut got = 0;
        for id in ids(&p.expr) {
            let best = texts
                .iter()
                .filter(|(_, t)| spdx(&t.body) == Some(id.as_str()))
                .max_by_key(|(k, t)| (t.users.len(), std::cmp::Reverse((*k).clone())))
                .map(|(k, _)| k.clone());
            if let Some(k) = best {
                let t = texts.get_mut(&k).expect("text");
                t.users.insert(p.id());
                t.copyrights
                    .entry(holder.clone())
                    .or_default()
                    .insert(p.id());
                got += 1;
            }
        }
        assert!(
            got > 0,
            "{}: no licence text to stand in for {:?}",
            p.id(),
            p.expr
        );
    }

    let mut out = String::new();
    out.push_str("third-party notices: the open-source packages heatsync-tui is built from, each under its own licence.\n");
    out.push_str("this lists every package in Cargo.lock, so it also names ones used only to build or test it. regenerate: HS_NOTICES=write cargo test -p heatsync-tui notices\n");
    out.push_str("\n== packages ==\n");
    for p in &pkgs {
        out.push_str(&format!(
            "{} {} — {} — {}\n",
            p.name, p.version, p.expr, p.repo
        ));
    }
    out.push_str("\n== licence texts ==\n");
    let mut order: Vec<&Text> = texts.values().collect();
    order.sort_by(|a, b| {
        b.users
            .len()
            .cmp(&a.users.len())
            .then_with(|| key(&a.body).cmp(&key(&b.body)))
    });
    let n = order.len();
    for (i, t) in order.iter().enumerate() {
        out.push_str(&format!("\n---- text {} of {n} ----\n", i + 1));
        let users: Vec<String> = t.users.iter().cloned().collect();
        out.push_str(&wrap("used by: ", &users, 100));
        out.push('\n');
        for (h, who) in &t.copyrights {
            let who: Vec<String> = who.iter().cloned().collect();
            out.push_str(&wrap(&format!("{h} — "), &who, 100));
            out.push('\n');
        }
        out.push('\n');
        out.push_str(&t.body);
        out.push('\n');
    }
    Made {
        text: out,
        packages: pkgs.len(),
        texts: n,
        no_file,
    }
}
