//! terminal-injection defense. chat text is UNTRUSTED — a raw escape sequence
//! in a message could retitle the terminal, poke the clipboard, or worse on some
//! emulators. we render into a terminal, so we strip every control byte before a
//! message is ever handed to the tui. this is the one risk chatterino never has.
//!
//! policy: keep printable text + emoji + normal whitespace; drop ALL C0/C1
//! control chars and everything an escape sequence is built from. our own
//! styling is applied structurally by the renderer, never smuggled in text.

/// the most stacking accents one letter keeps. real text needs two (a vietnamese letter), a phonetic
/// one three; a "zalgo" line piles dozens on one cell, and a terminal paints them up over the rows above.
pub const STACK_MAX: usize = 4;

/// the combining blocks that stack up and down on a latin letter, which is all zalgo is made of. the
/// marks of arabic, hebrew, thai, devanagari and the rest sit in their own blocks and are not counted.
fn stacks(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// characters that never reach the screen: controls, and the invisible and direction-bending ones.
/// the joiners (U+200C, U+200D) stay: emoji sequences and several scripts need them.
fn dropped(c: char) -> bool {
    let n = c as u32;
    // C0 controls (incl. ESC 0x1B, BEL, backspace) and DEL, then C1 (0x80-0x9F): the 8-bit CSI/OSC
    // introducers.
    n < 0x20 && c != '\t'
        || (0x7f..=0x9f).contains(&n)
        || matches!(c,
        // zero-width / bidi-override troublemakers used to spoof text, the unicode line and
        // paragraph breaks (a line is one line), and the other invisible format characters.
        '\u{061c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}'
        | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// strip control characters, returning render-safe text. tabs → space, newlines
/// dropped (chat is one line per message; layout owns line breaks). a pile of stacking accents on
/// one letter is cut to STACK_MAX.
pub fn clean(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    // accents already on the last letter. a dropped character between them does not reset it
    let mut stacked = 0;
    for ch in input.chars() {
        if dropped(ch) {
            continue;
        }
        if stacks(ch) {
            stacked += 1;
            if stacked > STACK_MAX {
                continue;
            }
        } else {
            stacked = 0;
        }
        out.push(if ch == '\t' { ' ' } else { ch });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_escape_sequences() {
        // an OSC that would retitle the terminal, plus a raw CSI color.
        let evil = "hi\u{1b}]0;pwned\u{7}\u{1b}[31mred\u{1b}[0m";
        assert_eq!(clean(evil), "hi]0;pwned[31mred[0m");
        // no ESC/BEL bytes survive.
        assert!(!clean(evil).contains('\u{1b}'));
        assert!(!clean(evil).contains('\u{7}'));
    }

    #[test]
    fn keeps_text_and_emoji() {
        assert_eq!(clean("gigachad 🔥 KEKW"), "gigachad 🔥 KEKW");
    }

    #[test]
    fn drops_bidi_and_zero_width() {
        assert_eq!(clean("a\u{202e}b\u{200b}c"), "abc");
        // the arabic letter mark, line and paragraph breaks, the word joiner, the mongolian
        // vowel separator, the deprecated format controls and the annotation marks
        assert_eq!(
            clean("a\u{61c}b\u{2028}c\u{2029}d\u{2060}e\u{180e}f\u{206a}g\u{fff9}h"),
            "abcdefgh"
        );
        // the joiners stay: a family emoji is one picture, not three
        assert_eq!(clean("👨\u{200d}👩\u{200d}👧"), "👨\u{200d}👩\u{200d}👧");
    }

    #[test]
    fn a_pile_of_accents_is_cut_to_what_a_letter_can_wear() {
        let zalgo: String = "a".to_string() + &"\u{0300}\u{0301}\u{0302}\u{0303}".repeat(25) + "b";
        let out = clean(&zalgo);
        assert_eq!(out.chars().count(), 1 + STACK_MAX + 1, "{out:?}");
        // each letter wears its own: a long line of lightly accented letters is untouched
        let lines = "e\u{0301}e\u{0302}\u{0323} h\u{0331}\u{0301}\u{0308} ".repeat(30);
        assert_eq!(clean(&lines), lines);
        // an accent the sender hid between others does not reset the count
        let sneaky = "a".to_string() + &"\u{0300}\u{200b}".repeat(40);
        assert_eq!(clean(&sneaky).chars().count(), 1 + STACK_MAX);
    }

    #[test]
    fn honest_lines_in_other_scripts_draw_unchanged() {
        for line in [
            "مَرْحَباً بِالْعَالَمِ، كَيْفَ حَالُكَ؟",
            "שָׁלוֹם עוֹלָם, מַה שְׁלוֹמְךָ",
            "สวัสดีชาวโลก ภาษาไทยมีวรรณยุกต์ เช่น น้ำ ก๊ก",
            "नमस्ते दुनिया, क्षत्रिय ज्ञान कृष्ण",
            "tiếng việt: ệ ề ễ ặ ằ ẫ ừ",
            "བོད་སྐད། དགེ་བཤེས་རྒྱལ་མཚན",
            "日本語 한국어 🔥👨\u{200d}👩\u{200d}👧 🇯🇵",
        ] {
            assert_eq!(clean(line), line);
        }
    }

    #[test]
    fn tab_becomes_space_newline_dropped() {
        assert_eq!(clean("a\tb\nc"), "a bc");
    }
}
