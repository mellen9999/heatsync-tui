//! a small bounded interner for badge set ids and versions: a `&'static str`
//! per distinct plain id, so a `Badge` stays `Copy`. only `[a-z0-9_-]{1,64}`
//! (lowercased) is ever kept, and only [`CAP`] distinct strings — past that, or
//! for anything else, the answer is "" and the badge stays a letter.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// distinct strings kept for the life of the process.
pub const CAP: usize = 4096;

pub fn intern(s: &str) -> &'static str {
    if !(1..=64).contains(&s.len())
        || !s
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return "";
    }
    static SET: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let Ok(mut set) = SET.get_or_init(Default::default).lock() else {
        return "";
    };
    let lower = s.to_ascii_lowercase();
    if let Some(k) = set.get(lower.as_str()) {
        return k;
    }
    if set.len() >= CAP {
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
        for i in 0..CAP + 50 {
            intern(&format!("capfill-{i}"));
        }
        assert_eq!(intern("one-past-the-cap-xyz"), "");
        // what is already kept still answers
        assert_eq!(intern("capfill-0"), "capfill-0");
    }
}
