//! a small bounded interner for badge set ids and versions: a `&'static str`
//! per distinct plain id, so a `Badge` stays `Copy`. only `[a-z0-9_-]{1,64}`
//! (lowercased) is ever kept, and only [`CAP`] distinct strings — past that, or
//! for anything else, the answer is "" and the badge stays a letter.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// distinct strings kept for the life of the process.
pub const CAP: usize = 4096;

pub fn intern(s: &str) -> &'static str {
    static SET: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let Ok(mut set) = SET.get_or_init(Default::default).lock() else {
        return "";
    };
    keep(&mut set, s, CAP)
}

/// the rule, over any set: the process keeps one, a test brings its own (a test
/// that filled the shared one to its cap starved every other test of it).
fn keep(set: &mut HashSet<&'static str>, s: &str, cap: usize) -> &'static str {
    if !(1..=64).contains(&s.len())
        || !s
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return "";
    }
    let lower = s.to_ascii_lowercase();
    if let Some(k) = set.get(lower.as_str()) {
        return k;
    }
    if set.len() >= cap {
        return "";
    }
    let k: &'static str = Box::leak(lower.into_boxed_str());
    set.insert(k);
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_id_is_the_same_string() {
        let (a, b) = (intern("raging-wolf-helm"), intern("Raging-Wolf-Helm"));
        assert_eq!(a, "raging-wolf-helm");
        assert!(std::ptr::eq(a, b));
    }

    #[test]
    fn anything_but_a_plain_id_is_nothing() {
        for bad in ["", "a/b", "a b", "x?y", "ü", &"a".repeat(65)] {
            assert_eq!(intern(bad), "", "{bad:?}");
        }
    }

    #[test]
    fn the_cap_holds() {
        // its own set: filling the shared one would leave "" for every other test
        let mut set = HashSet::new();
        for i in 0..8 {
            assert_ne!(keep(&mut set, &format!("capfill-{i}"), 8), "");
        }
        assert_eq!(keep(&mut set, "one-past-the-cap", 8), "");
        // what is already kept still answers
        assert_eq!(keep(&mut set, "capfill-0", 8), "capfill-0");
    }
}
