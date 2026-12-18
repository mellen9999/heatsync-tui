//! big emote-only lines — does this line draw its pictures bigger. the site's
//! `shared/emote-only.ts`, ported; `core/tests/emote-only.vectors.json` is the
//! contract (see `core/tests/emote_only_vectors.rs`).
//!
//! the rule reads the LAW'S read of a line, never its text: each word, in
//! order, is one of [`Kind`]. so there is no second resolver here: whatever the
//! row already drew as a picture is a picture, and [`verdict_of`] derives the
//! read from the segments [`crate::emote::segments_with`] laid out. an overlay
//! and a bound modifier belong to their picture and are never counted. one
//! text word, anywhere, makes a normal line; 1 to [`BIG_MAX`] pictures and no
//! text draw big; 6 or more stay normal (a spam wall stays dense).

use crate::emote::Segment;

/// the most pictures a big line holds; one more and the line is a wall.
pub const BIG_MAX: usize = 5;
/// big = this many times the line's normal emote height.
pub const BIG_SCALE: u16 = 2;

/// what one word of a line draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a picture the law drew (room, user, global or platform-native).
    Emote,
    /// one unicode emoji (a word of three emoji is three of these).
    Emoji,
    /// a zero-width emote stacked on the picture before it.
    Overlay,
    /// a modifier word bound to a picture.
    Mod,
    /// anything else: a word, a link, a mention, a name the room does not
    /// know, a taken-down emote, a modifier with nothing to change.
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub big: bool,
    /// emotes and emoji counted, never an overlay or a modifier.
    pub pictures: usize,
}

#[derive(Default)]
struct Tally {
    pictures: usize,
    text: bool,
    /// a picture is on the line for an overlay to sit on.
    open: bool,
}

impl Tally {
    fn push(&mut self, k: Kind) {
        match k {
            Kind::Text => self.text = true,
            Kind::Emote | Kind::Emoji => {
                self.pictures += 1;
                self.open = true;
            }
            // an overlay with no picture before it draws inline: it is a picture
            Kind::Overlay if !self.open => {
                self.pictures += 1;
                self.open = true;
            }
            Kind::Overlay | Kind::Mod => {}
        }
    }

    fn verdict(&self) -> Verdict {
        Verdict {
            big: !self.text && (1..=BIG_MAX).contains(&self.pictures),
            pictures: self.pictures,
        }
    }
}

/// the rule on a read: one [`Kind`] per word of the line, in order.
pub fn emote_only(read: &[Kind]) -> Verdict {
    let mut t = Tally::default();
    for &k in read {
        t.push(k);
    }
    t.verdict()
}

/// the rule on the line the terminal drew: an emote stack is a picture (its
/// extra layers are overlays), a word of emoji is a picture per emoji, any
/// other word is text. a modifier bound to a stack is inside the stack, and an
/// unbound one stayed a word, so neither needs a read of its own.
pub fn verdict_of(segs: &[Segment]) -> Verdict {
    let mut t = Tally::default();
    for seg in segs {
        match seg {
            Segment::Stack(s) => {
                t.push(Kind::Emote);
                for _ in 1..s.layers.len() {
                    t.push(Kind::Overlay);
                }
            }
            Segment::Text(text) => {
                for w in text.split_whitespace() {
                    match emoji_run(w) {
                        Some(n) => (0..n).for_each(|_| t.push(Kind::Emoji)),
                        None => t.push(Kind::Text),
                    }
                }
            }
        }
    }
    t.verdict()
}

/// how many emoji a word is made of, None when it is anything but emoji (see
/// [`crate::emoji`] for what one is). a keycap is not counted here: the site's
/// rule reads `1️⃣` as text, and this is its port.
pub(crate) fn emoji_run(word: &str) -> Option<usize> {
    let mut rest = word;
    let mut n = 0;
    while !rest.is_empty() {
        if rest.starts_with(|c: char| c.is_ascii()) {
            return None;
        }
        rest = &rest[crate::emoji::cluster(rest)?..];
        n += 1;
    }
    (n > 0).then_some(n)
}

/// the emoji of a word that is one emoji with a `0` glued after it (`🌐0`): the overlay marker the site
/// reads. the row draws the emoji without its 0. a keycap (`0️⃣`), a digit and a word of two emoji are not it.
pub(crate) fn emoji_overlay(word: &str) -> Option<&str> {
    let base = word.strip_suffix('0')?;
    (emoji_run(base)? == 1).then_some(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    #[test]
    fn one_emoji_and_a_glued_zero_is_the_overlay_marker_and_nothing_else_is() {
        assert_eq!(emoji_overlay("\u{1F310}0"), Some("\u{1F310}"));
        assert_eq!(
            emoji_overlay("\u{1F44D}\u{1F3FD}0"),
            Some("\u{1F44D}\u{1F3FD}")
        );
        for w in [
            "\u{1F310}",
            "0",
            "10",
            "0\u{FE0F}\u{20E3}",
            "\u{1F310}\u{1F525}0",
            "\u{1F310}00",
            "Kappa0",
            "",
        ] {
            assert_eq!(emoji_overlay(w), None, "{w:?}");
        }
    }

    #[test]
    fn five_pictures_are_big_and_six_are_a_wall() {
        assert_eq!(
            emote_only(&[Emote; 5]),
            Verdict {
                big: true,
                pictures: 5
            }
        );
        assert_eq!(
            emote_only(&[Emote; 6]),
            Verdict {
                big: false,
                pictures: 6
            }
        );
        assert_eq!(
            emote_only(&[]),
            Verdict {
                big: false,
                pictures: 0
            }
        );
    }

    #[test]
    fn overlays_and_modifiers_are_never_counted_and_one_word_ends_it() {
        assert_eq!(emote_only(&[Mod, Emote, Overlay, Mod]).pictures, 1);
        assert!(!emote_only(&[Emote, Text, Emote]).big);
        // an overlay with nothing under it draws inline, so it is a picture
        assert_eq!(
            emote_only(&[Overlay]),
            Verdict {
                big: true,
                pictures: 1
            }
        );
        assert_eq!(emote_only(&[Text, Overlay]).pictures, 1);
    }

    #[test]
    fn a_word_of_emoji_is_a_picture_each() {
        for (w, n) in [
            ("😂", 1),
            ("😂😂😂", 3),
            ("🔥", 1),
            ("❤️", 1), // heart + emoji selector
            ("✅", 1), // emoji by default
            ("👍🏽", 1), // skin tone
            ("🇸🇪", 1), // a flag is two regional indicators
            ("🇸🇪🇳🇴", 2),
            ("👨‍👩‍👧‍👦", 1), // zwj family
            ("🏴󠁧󠁢󠁥󠁮󠁧󠁿", 1), // subdivision flag
            ("🏳️‍🌈", 1),
        ] {
            assert_eq!(emoji_run(w), Some(n), "{w}");
        }
    }

    #[test]
    fn anything_else_is_not_emoji() {
        for w in [
            "",
            "a",
            "Kappa",
            "Kappa😂",
            "😂!",
            "1",
            "#",
            "™",
            "♥",
            "©",
            "→",
            "🇸",
            "http://x",
            "w!",
        ] {
            assert_eq!(emoji_run(w), None, "{w:?}");
        }
        // text-default symbols become emoji with the selector, and not without
        assert_eq!(emoji_run("♥\u{FE0F}"), Some(1));
        assert_eq!(emoji_run("™\u{FE0F}"), Some(1));
    }
}
