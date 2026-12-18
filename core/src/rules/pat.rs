//! the patterns a rule runs: a keyword's whole-word edges, and a regex as the site's rules write it.
//! a regex reads the first `SCAN` characters of a line; one that is too long or does not compile is read
//! as plain text, so a bad pattern never loses the rule (the extension does the same).

use regex::{Regex, RegexBuilder};

/// how much of a line a regex reads.
pub const SCAN: usize = 512;
/// what is too long to trust as a regex.
const MAX_REGEX: usize = 512;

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

/// a pattern the rules run: one regex, or two that must both match. rust's regex has no lookahead, so the
/// one shape the extension's own rules use, `^(?=A)B` (a single lookahead at the very start, the old
/// all-caps switch), runs as `^(?:A)` and `^(?:B)` both matching at the start of the line, which is the
/// same thing. any other lookaround is not a regex here, and is read as plain text.
#[derive(Clone, Debug)]
pub struct Pat {
    re: Regex,
    and: Option<Regex>,
}

impl Pat {
    pub fn is_match(&self, text: &str) -> bool {
        self.re.is_match(text) && self.and.as_ref().is_none_or(|r| r.is_match(text))
    }
}

/// where the lookahead at the start of `^(?=A)B` closes: A and B. `None` = not that shape (or a
/// lookaround is nested in A). escapes and character classes are stepped over so a paren inside them
/// does not count.
fn split_lookahead(p: &str) -> Option<(&str, &str)> {
    let body = p.strip_prefix("^(?=")?;
    let b = body.as_bytes();
    let (mut i, mut depth, mut class) = (0, 0u32, false);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b']' if class => class = false,
            _ if class => {}
            b'[' => {
                class = true;
                // a leading ^ and a leading ] belong to the class
                if b.get(i + 1) == Some(&b'^') {
                    i += 1;
                }
                if b.get(i + 1) == Some(&b']') {
                    i += 1;
                }
            }
            b'(' => {
                depth += 1;
                let rest = &body[i + 1..];
                if ["?=", "?!", "?<=", "?<!"]
                    .iter()
                    .any(|l| rest.starts_with(l))
                {
                    return None;
                }
            }
            b')' if depth == 0 => return Some((&body[..i], &body[i + 1..])),
            b')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

fn lookahead(p: &str, ci: bool) -> Option<Pat> {
    let (a, rest) = split_lookahead(p)?;
    Some(Pat {
        re: build(&format!("^(?:{a})"), ci)?,
        and: Some(build(&format!("^(?:{rest})"), ci)?),
    })
}

/// the pattern runs as the regex it is, not as plain text.
pub fn reads(p: &str, ci: bool) -> bool {
    p.chars().count() <= MAX_REGEX && (build(p, ci).is_some() || lookahead(p, ci).is_some())
}

/// a user pattern as a regex, or as plain text when it is too long or not valid. `None` only if even
/// the plain text won't compile (cannot happen inside the size limits).
pub fn safe_regex(p: &str, ci: bool) -> Option<Pat> {
    let plain = |re| Pat { re, and: None };
    if p.chars().count() <= MAX_REGEX {
        if let Some(re) = build(p, ci) {
            return Some(plain(re));
        }
        if let Some(pat) = lookahead(p, ci) {
            return Some(pat);
        }
    }
    build(&regex::escape(p), ci).map(plain)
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
    fn a_regex_reads_the_head_and_a_bad_one_is_plain_text() {
        let hits =
            |src: &str, text: &str| safe_regex(src, true).is_some_and(|re| re.is_match(scan(text)));
        assert!(hits("^a+b", "AAAB"));
        assert!(hits("a(b", "xa(bx"), "does not compile: the text itself");
        assert!(!hits("a(b", "ab"));
        assert!(
            !hits("z", &format!("{}z", "a".repeat(SCAN))),
            "past the window"
        );
        assert!(hits("z", &format!("{}z", "a".repeat(SCAN - 1))));
    }

    #[test]
    fn the_one_lookahead_the_extension_writes_still_runs() {
        let caps = "^(?=.{9}..)[^a-zA-Z]*[A-Z][^a-zA-Z]*[A-Z][^a-z]*$";
        let p = safe_regex(caps, false).expect("splits into two");
        assert!(p.is_match("HELLO CHAT WHAT"));
        assert!(!p.is_match("hello chat what"));
        assert!(!p.is_match("HI"), "too short for the lookahead half");
    }
}
