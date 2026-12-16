//! the open-source licences inside the program. `heatsync-tui --licenses` prints
//! THIRD-PARTY-NOTICES.txt, which is built into the binary (licences ask that their text travel with every
//! copy) and shipped beside LICENSE in each package. a test keeps the file's package list equal to the
//! registry packages in Cargo.lock; `HS_NOTICES=write cargo test -p heatsync-tui notices` rewrites it.

#[cfg(test)]
mod gen;

/// the file as shipped (the copy in this crate's folder, so `cargo package` carries it too)
pub const TEXT: &str = include_str!("../../THIRD-PARTY-NOTICES.txt");

/// `name version` of every line of the package list in a notices file
#[cfg(test)]
fn listed(text: &str) -> std::collections::BTreeSet<String> {
    text.lines()
        .skip_while(|l| *l != "== packages ==")
        .skip(1)
        .take_while(|l| !l.starts_with("== "))
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let mut w = l.split(' ');
            Some(format!("{} {}", w.next()?, w.next()?))
        })
        .collect()
}

/// `name version` of every registry package in a Cargo.lock
#[cfg(test)]
fn locked(lock: &str) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    for block in lock.split("[[package]]").skip(1) {
        let field = |k: &str| {
            block
                .lines()
                .find_map(|l| l.strip_prefix(k)?.strip_prefix(" = \"")?.strip_suffix('"'))
        };
        if let (Some(n), Some(v), Some(s)) = (field("name"), field("version"), field("source")) {
            if s.starts_with("registry+") {
                out.insert(format!("{n} {v}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
