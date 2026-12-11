//! does this line name me: the site's one whole-word rule (`shared/mention-match.vectors.json`, run by
//! `core/tests/mention_match_vectors.rs`). a name is a hit when the character before and after it is not
//! a letter, digit, combining mark or underscore in any script, and every occurrence is tried, so a
//! mid-word hit never hides a later standalone one. han, hiragana and katakana have no spaces, so they
//! never join: a name inside a run of them is a hit. an `@` joins nothing, so `@name` counts.

/// does `c` join the word it touches?
fn joins(c: char) -> bool {
    let c = c as u32;
    crate::mentionjoins::JOINS
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// `name` as a whole word of `text`. both are compared as given: the caller folds case first.
pub fn whole_word(text: &str, name: &str) -> bool {
    let Some(first) = name.chars().next() else {
        return false;
    };
    let mut from = 0;
    while let Some(i) = text[from..].find(name).map(|i| i + from) {
        let before = text[..i].chars().next_back();
        let after = text[i + name.len()..].chars().next();
        if !before.is_some_and(joins) && !after.is_some_and(joins) {
            return true;
        }
        from = i + first.len_utf8();
    }
    false
}

/// the shortest and longest name that pings (code points): one letter would ping on every stray `a`.
const NAME_MIN: usize = 2;
const NAME_MAX: usize = 64;

/// does `text` name any of `me` (your logins, any case, an `@` in front ignored).
pub fn names_any(text: &str, me: &[String]) -> bool {
    if me.is_empty() {
        return false;
    }
    let low = text.to_lowercase();
    me.iter().any(|n| {
        let n = n.trim().trim_start_matches('@').to_lowercase();
        (NAME_MIN..=NAME_MAX).contains(&n.chars().count()) && whole_word(&low, &n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_a_sentence_pings_in_any_case_with_or_without_an_at() {
        let me = ["Mellen".to_string()];
        for t in [
            "hi @Mellen,",
            "MELLEN!",
            "(mellen)",
            "mellen-bot",
            "hey mellen's",
        ] {
            assert!(names_any(t, &me), "{t}");
        }
        for t in ["mellens", "bobmellen", "mellen2", "mellen_x", ""] {
            assert!(!names_any(t, &me), "{t}");
        }
    }

    #[test]
    fn a_one_letter_name_and_an_empty_list_never_ping() {
        assert!(!names_any("a b c", &["a".to_string()]));
        assert!(!names_any("anything", &[]));
        assert!(!names_any("anything", &[String::new(), "@".to_string()]));
    }
}
