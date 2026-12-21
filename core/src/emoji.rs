//! where a unicode emoji starts and ends in a run of text. one grammar for every
//! reader: the big-line rule counts the emoji of a word with it ([`crate::only`]),
//! and the terminal's console tier finds the emoji it draws as pictures with it.
//!
//! an emoji is a flag (two regional indicators), a keycap (`1️⃣`), or a pictograph
//! drawn as emoji (it defaults to it, or the emoji selector follows) with an
//! optional skin tone, joined ones (zwj) and subdivision-flag tags. an
//! approximation of the unicode emoji sequence, with no table of every sequence
//! and no dependency: whether a font has one picture for it is the font's question.

const VS16: char = '\u{FE0F}';
const ZWJ: char = '\u{200D}';
const KEYCAP: char = '\u{20E3}';

fn skin(c: &char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(c)
}

/// a regional indicator: half a flag.
pub fn indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn tag(c: &char) -> bool {
    ('\u{E0020}'..='\u{E007F}').contains(c)
}

/// the length in bytes of the emoji `s` starts with, None when it starts with anything else.
pub fn cluster(s: &str) -> Option<usize> {
    let mut it = s.char_indices().peekable();
    let (_, c) = it.next()?;
    let end =
        |it: &mut std::iter::Peekable<std::str::CharIndices>| it.peek().map_or(s.len(), |p| p.0);
    if indicator(c) {
        it.next_if(|p| indicator(p.1))?;
        return Some(end(&mut it));
    }
    if matches!(c, '0'..='9' | '#' | '*') {
        it.next_if(|p| p.1 == VS16)?;
        it.next_if(|p| p.1 == KEYCAP)?;
        return Some(end(&mut it));
    }
    if !pictograph(c) {
        return None;
    }
    if it.next_if(|p| p.1 == VS16).is_none() && !emoji_default(c) {
        return None;
    }
    it.next_if(|p| skin(&p.1));
    loop {
        // a joiner belongs to the emoji only with a pictograph after it
        let mut ahead = it.clone();
        if ahead.next_if(|p| p.1 == ZWJ).is_none() || ahead.next_if(|p| pictograph(p.1)).is_none() {
            break;
        }
        it = ahead;
        it.next_if(|p| p.1 == VS16);
        it.next_if(|p| skin(&p.1));
    }
    while it.next_if(|p| tag(&p.1)).is_some() {}
    Some(end(&mut it))
}

/// a tag no chat text can hold (a control byte): the url of a stack's layer that is an emoji, not a download.
const LAYER_TAG: &str = "\u{1}emoji:";

/// the layer url of `cluster` as the base of a stack: an overlay emote laid on an emoji is one picture,
/// the emoji under the emote. the loader makes it from the system's colour emoji font, never fetches it.
pub fn layer_url(cluster: &str) -> String {
    format!("{LAYER_TAG}{cluster}")
}

/// the emoji a layer url stands for; None for any other url.
pub fn layer_cluster(url: &str) -> Option<&str> {
    url.strip_prefix(LAYER_TAG)
        .filter(|c| !c.is_empty() && !c.contains(['\n', '#']))
}

/// does `s` hold an emoji anywhere.
pub fn any(s: &str) -> bool {
    s.char_indices().any(|(i, _)| cluster(&s[i..]).is_some())
}

/// one piece of a run of text: an emoji, or the text between emoji.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Emoji(&'a str),
    Text(&'a str),
}

/// `s` cut into its emoji and the text around them, in order. every byte is in exactly one piece.
pub fn pieces(s: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut rest = s;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        if let Some(n) = cluster(rest) {
            let (e, r) = rest.split_at(n);
            rest = r;
            return Some(Piece::Emoji(e));
        }
        let n = rest
            .char_indices()
            .skip(1)
            .find(|&(i, _)| cluster(&rest[i..]).is_some())
            .map_or(rest.len(), |(i, _)| i);
        let (t, r) = rest.split_at(n);
        rest = r;
        Some(Piece::Text(t))
    })
}

/// a character that can be an emoji at all.
fn pictograph(c: char) -> bool {
    matches!(c as u32,
        0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA
        | 0x231A..=0x23FF | 0x24C2 | 0x25AA..=0x25FE | 0x2600..=0x27BF | 0x2934..=0x2935
        | 0x2B05..=0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1FAFF)
}

/// a character a terminal draws as emoji without the emoji selector.
fn emoji_default(c: char) -> bool {
    matches!(c as u32,
        0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615
        | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE
        | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA
        | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755
        | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55
        | 0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x1F201 | 0x1F21A | 0x1F22F
        | 0x1F232..=0x1F236 | 0x1F238..=0x1F23A | 0x1F250..=0x1F251
        | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F7F0 | 0x1F900..=0x1F9FF
        | 0x1FA70..=0x1FAFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(s: &str) -> Vec<Piece<'_>> {
        pieces(s).collect()
    }

    #[test]
    fn every_kind_of_emoji_is_one_cluster() {
        for e in [
            "🟦",
            "🟥",
            "🟰",
            "🌇",
            "👍🏽",
            "🇯🇵",
            "❤️",
            "👨‍👩‍👧",
            "1️⃣",
            "#️⃣",
            "🏳️‍🌈",
            "🏴󠁧󠁢󠁳󠁣󠁴󠁿",
            "🧑🏻‍❤️‍💋‍🧑🏼",
        ] {
            assert_eq!(cluster(e), Some(e.len()), "{e}");
            assert_eq!(cut(e), vec![Piece::Emoji(e)], "{e}");
        }
    }

    #[test]
    fn text_around_emoji_is_its_own_piece() {
        use Piece::*;
        assert_eq!(
            cut("lol🌇🌇!"),
            vec![Text("lol"), Emoji("🌇"), Emoji("🌇"), Text("!")]
        );
        assert_eq!(cut("hi"), vec![Text("hi")]);
        assert_eq!(cut(""), vec![]);
        // a text-default symbol stays text, with the selector it is emoji
        assert_eq!(cut("♥ ♥\u{FE0F}"), vec![Text("♥ "), Emoji("♥\u{FE0F}")]);
        // a keycap needs both its selector and its cap
        assert_eq!(cut("1 1\u{20E3}"), vec![Text("1 1\u{20E3}")]);
    }

    #[test]
    fn broken_sequences_never_swallow_what_follows() {
        use Piece::*;
        // a joiner with no pictograph after it ends the emoji before it
        assert_eq!(cut("🌇\u{200D}x"), vec![Emoji("🌇"), Text("\u{200D}x")]);
        assert_eq!(cut("🌇\u{200D}"), vec![Emoji("🌇"), Text("\u{200D}")]);
        // an odd regional indicator is text, the pair before it a flag
        assert_eq!(cut("🇯🇵🇺"), vec![Emoji("🇯🇵"), Text("🇺")]);
        // lone selectors and joiners are text
        assert_eq!(cut("\u{FE0F}\u{200D}"), vec![Text("\u{FE0F}\u{200D}")]);
    }

    #[test]
    fn a_hostile_run_is_cut_in_one_pass_and_keeps_every_byte() {
        let chain = std::iter::repeat_n("👨", 40)
            .collect::<Vec<_>>()
            .join("\u{200D}");
        assert_eq!(cluster(&chain), Some(chain.len()));
        let wall: String = (0..500)
            .map(|i| char::from_u32(0x1F300 + i).unwrap())
            .collect();
        let n: usize = pieces(&wall)
            .map(|p| match p {
                Piece::Emoji(s) | Piece::Text(s) => s.len(),
            })
            .sum();
        assert_eq!(n, wall.len());
        for s in [
            "\u{E0020}\u{E007F}",
            "\u{1F3FB}",
            "\u{10FFFF}",
            "🇯🇯🇯",
            "\u{20E3}",
        ] {
            let n: usize = pieces(s)
                .map(|p| match p {
                    Piece::Emoji(s) | Piece::Text(s) => s.len(),
                })
                .sum();
            assert_eq!(n, s.len(), "{s:?}");
        }
    }
}
