//! a `#tag` in a chat line, the site's one rule (client/utils/chat-content-pipeline.js, parseLiveHashtags): a
//! `#`, a letter, then 1 to 29 letters, digits or `_`, ending where no letter, digit or `_` follows. only
//! a to z count as letters, so a tag is cut at the first accent. what draws it (plain magenta, no underline,
//! no fill, no bold) is each app's; a tag inside a link or an emote is the caller's to skip.

use std::ops::Range;

/// the byte range of every `#tag` in `text`, in order, none overlapping.
pub fn find(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let word = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = text[i..].find('#') {
        let at = i + k;
        let run = b[at + 1..].iter().take_while(|c| word(c)).count();
        // a run past 30 is no tag at any length: the next letter is a word character, so no word ends there
        if (2..=30).contains(&run) && b[at + 1].is_ascii_alphabetic() {
            out.push(at..at + 1 + run);
            i = at + 1 + run;
        } else {
            i = at + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(s: &str) -> Vec<&str> {
        find(s).into_iter().map(|r| &s[r]).collect()
    }

    // the same cases in every app's own test (the extension, the desktop app and the terminal)
    #[test]
    fn a_tag_is_the_sites_hash_letter_and_up_to_29_more() {
        assert_eq!(tags("go #fo_one and #Rust_2 now"), ["#fo_one", "#Rust_2"]);
        assert_eq!(tags("#ab. #ab, (#ab) #ab!"), ["#ab", "#ab", "#ab", "#ab"]);
        assert_eq!(tags("end#tag mid#tag"), ["#tag", "#tag"]);
        assert_eq!(tags("##tag"), ["#tag"]);
        assert_eq!(tags("#a#bc"), ["#bc"]);
        // too short, a digit or underscore first, a lone hash
        assert!(tags("#a #1abc #_ab # ##").is_empty());
        // 30 in all is a tag, 31 is none
        assert_eq!(tags(&format!("#{}", "x".repeat(30))).len(), 1);
        assert!(tags(&format!("#{}", "x".repeat(31))).is_empty());
        // an accent ends it, as the site's word edge does
        assert_eq!(tags("#tagé #naïve"), ["#tag", "#na"]);
        // no cap on how many
        assert_eq!(tags(&"#tag ".repeat(20)).len(), 20);
    }
}
