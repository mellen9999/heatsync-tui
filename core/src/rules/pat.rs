//! the patterns a rule runs: a keyword's whole-word edges, and a regex as the site's rules write it.
//! a regex reads the first `SCAN` characters of a line. the site's engine (`engine.rs`) decides which
//! patterns run; one it refuses matches nothing until it is fixed, never its own text, so a rule that
//! stopped hiding is not turned into one that hides a different thing. the old all-caps switch's saved
//! text is the one exception: it is answered by a plain function.

use super::engine;
use regex::{Regex, RegexBuilder};

/// how much of a line a regex reads.
pub const SCAN: usize = 512;

/// the first `SCAN` characters of a line, for a regex.
pub fn scan(text: &str) -> &str {
    if text.len() <= SCAN {
        return text;
    }
    text.char_indices()
        .nth(SCAN)
        .map_or(text, |(i, _)| &text[..i])
}

/// what a word is made of, for a keyword's edges: letters, digits, the underscore and combining marks.
fn is_word(c: char) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// a keyword is a whole word: on a side where it is itself a word character it may not run on into
/// another, so "here" is in "(here)" and "here-ish" and not in "there" or "hereby". a keyword that
/// starts or ends with a mark or an emoji needs no edge on that side.
pub fn word_at(text: &str, val: &str) -> bool {
    let (pre, post) = (
        val.chars().next().is_some_and(is_word),
        val.chars().next_back().is_some_and(is_word),
    );
    text.match_indices(val).any(|(i, _)| {
        (!pre || !text[..i].chars().next_back().is_some_and(is_word))
            && (!post || !text[i + val.len()..].chars().next().is_some_and(is_word))
    })
}

fn build(src: &str, ci: bool) -> Option<Regex> {
    RegexBuilder::new(src)
        .case_insensitive(ci)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .nest_limit(40)
        .build()
        .ok()
}

/// the text the old all-caps switch was saved as, and what it always meant (case-sensitive, by its exact text):
/// a line of 11 characters or more with no line break in its first 11, no lower case a-z anywhere, and 8 or
/// more capitals. a lookahead is not a pattern the engine runs, so a plain function answers it.
const OLD_ALL_CAPS: &str = "^(?=.{9}..)[^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-z]*$";

fn all_caps(text: &str) -> bool {
    let (mut len, mut caps) = (0, 0);
    // UTF-16 units, as the site counts a line
    for (i, u) in text.encode_utf16().enumerate() {
        match u {
            0x0a | 0x0d | 0x2028 | 0x2029 if i < 11 => return false,
            0x61..=0x7a => return false,
            0x41..=0x5a => caps += 1,
            _ => {}
        }
        len = i + 1;
    }
    len >= 11 && caps >= 8
}

/// a pattern the rules run.
#[derive(Clone, Debug)]
pub enum Pat {
    Re(Regex),
    /// the old all-caps switch.
    AllCaps,
    /// a pattern the engine refuses: no line matches it.
    Never,
}

impl Pat {
    pub fn is_match(&self, text: &str) -> bool {
        match self {
            Pat::Re(re) => re.is_match(text),
            Pat::AllCaps => all_caps(text),
            Pat::Never => false,
        }
    }
}

/// the pattern as the engine runs it, or `None` when the engine will not (nor will rust's regex build what it
/// reads). a rule whose text is `None` matches nothing.
pub fn safe_regex(p: &str, ci: bool) -> Option<Pat> {
    if !ci && p == OLD_ALL_CAPS {
        return Some(Pat::AllCaps);
    }
    if !engine::runs(p) {
        return None;
    }
    build(p, ci).map(Pat::Re)
}

/// the pattern runs, as a regex or as the old all-caps text.
pub fn reads(p: &str, ci: bool) -> bool {
    safe_regex(p, ci).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyword_ends_where_letters_and_digits_end() {
        for t in [
            "I was here\u{1f979}",
            "(here)",
            "here-ish",
            "here/there",
            "here",
        ] {
            assert!(word_at(t, "here"), "{t}");
        }
        for t in ["there", "hereby", "here2", "here_now", "her\u{e8}", "3here"] {
            assert!(!word_at(t, "here"), "{t}");
        }
        assert!(word_at("hi!drop now", "!drop"), "a mark needs no edge");
    }

    #[test]
    fn a_regex_reads_the_head_and_a_bad_one_matches_nothing() {
        let hits =
            |src: &str, text: &str| safe_regex(src, true).is_some_and(|re| re.is_match(scan(text)));
        assert!(hits("^a+b", "AAAB"));
        assert!(!hits("a(b", "xa(bx"), "does not compile: not its own text");
        assert!(!hits("a(b", "ab"));
        assert!(
            !hits("z", &format!("{}z", "a".repeat(SCAN))),
            "past the window"
        );
        assert!(hits("z", &format!("{}z", "a".repeat(SCAN - 1))));
    }

    #[test]
    fn what_the_engine_refuses_matches_nothing_never_its_own_text() {
        let hits =
            |src: &str, text: &str| safe_regex(src, true).is_some_and(|re| re.is_match(text));
        for (p, text) in [
            (r"(a)\1", r"(a)\1"),
            (r"(a)\1", "aa"),
            ("a(?=b)", "ab"),
            ("a(?=b)", "a(?=b)"),
            ("^(?=.{5})[a-z]+$", "abcdef"),
            ("(?<=a)b", "(?<=a)b"),
            (r"\p{L}+", "abc"),
            ("a{65}", &"a".repeat(70)),
            (&"a".repeat(201), &"a".repeat(201)),
            ("", "anything"),
        ] {
            assert!(!hits(p, text), "{p} on {text}");
        }
        // a repeat of a repeat is a real regex, and so is one the old shape check refused
        assert!(hits("^(ha)+$", "hahaha") && !hits("^(ha)+$", "hahb"));
        assert!(hits("(a+)+$", "aaa"));
    }

    #[test]
    fn the_old_all_caps_text_is_a_function_by_its_exact_text() {
        let caps = |t: &str| safe_regex(OLD_ALL_CAPS, false).is_some_and(|p| p.is_match(t));
        assert!(caps("ABCDEFGH   "), "11 characters, 8 capitals");
        assert!(caps("HELLO CHAT WHAT"));
        assert!(caps("!!! 12 HELLO THERE FRIENDS ???"));
        assert!(!caps("ABCDEFGH  "), "10 characters");
        assert!(!caps("THIS IS VERY LOUD but"), "a lower case letter");
        assert!(!caps("HELLO THEREx FRIENDS"), "a lower case letter");
        assert!(!caps("ABCDEFG 12345"), "7 capitals");
        assert!(!caps("ABCDEFGH\nIJ"), "a line break in the first 11");
        assert!(
            caps("ABCDEFGHIJK\nLOWER"),
            "a break past the 11th is no break"
        );
    }
}
