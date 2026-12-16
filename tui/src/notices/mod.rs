//! the open-source licences inside the program. `heatsync-tui --licenses` prints
//! THIRD-PARTY-NOTICES.txt, which is built into the binary (licences ask that their text travel with every
//! copy) and shipped beside LICENSE in each package. a test keeps the file's package list equal to the
//! registry packages in Cargo.lock; `HS_NOTICES=write cargo test -p heatsync-tui notices` rewrites it.

#[cfg(test)]
mod gen;

/// the file as shipped: the one copy, in this crate's folder so `cargo package` (the arch build) carries it
pub const TEXT: &str = include_str!("../../THIRD-PARTY-NOTICES.txt");

/// print the file for `--licenses`. a reader that stops early (`| head -1`, a pager quit) is a normal end,
/// not a panic; any other write error says so on one line and exits 1. std ignores SIGPIPE, so a closed pipe
/// reaches us as `BrokenPipe` on every platform (windows has no signal and reports the same kind).
pub fn print() {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    match out.write_all(TEXT.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            let _ = writeln!(std::io::stderr(), "heatsync-tui: write error: {e}");
            std::process::exit(1);
        }
        _ => {}
    }
}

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
