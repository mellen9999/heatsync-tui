//! the cache key of an emoji drawn as a picture (the console tier only): the
//! emoji itself plus how many rows tall it is. an emoji keeps the two cells its
//! text takes, on the text row, so a line never moves when its picture lands.
//! on a big line it is drawn [`heatsync_core::only::BIG_SCALE`] times larger,
//! the same enlargement an emote gets.

use heatsync_core::only::BIG_SCALE;

/// an emoji's width in cells, as its text: every emoji is two columns wide.
pub(crate) const W: u16 = 2;
/// a tag no chat text can hold (a control byte) before the rows and the emoji.
const TAG: &str = "\u{1}emoji";

/// the first character of a heatsync badge's own picture: a cluster no chat text can hold (a control
/// byte), so the font is never asked for it and nothing a chatter sends can forge one.
pub(crate) const MARK: char = '\u{2}';

/// the cluster of a heatsync badge's picture (`hsbadge` id): drawn by us, not found in a font.
pub(crate) fn mark(id: &str) -> String {
    format!("{MARK}{id}")
}

/// the picture key of `cluster`: one row tall, or `BIG_SCALE` rows on a big line.
pub(crate) fn key(cluster: &str, big: bool) -> String {
    let rows = if big { BIG_SCALE } else { 1 };
    format!("{TAG}{rows}\n{cluster}")
}

/// a key's emoji and the rows it is drawn at; None for any other picture's key.
/// a stripe's tag after the emoji is left to the caller.
pub(crate) fn parse(key: &str) -> Option<(&str, u16)> {
    let rest = key.strip_prefix(TAG)?;
    let (rows, rest) = rest.split_once('\n')?;
    let rows: u16 = rows.parse().ok().filter(|r| (1..=BIG_SCALE).contains(r))?;
    let cluster = rest.split('\n').next().filter(|c| !c.is_empty())?;
    Some((cluster, rows))
}

/// the width in cells of an emoji drawn `rows` tall.
pub(crate) fn width(rows: u16) -> u16 {
    W * rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_says_its_emoji_and_rows_and_nothing_else_parses() {
        assert_eq!(parse(&key("🌇", false)), Some(("🌇", 1)));
        assert_eq!(parse(&key("👨‍👩‍👧", true)), Some(("👨‍👩‍👧", BIG_SCALE)));
        // on a stripe the tier appends its own tag after the emoji
        let striped = crate::zebra::picture_key(key("🇯🇵", false), crate::zebra::Under::Stripe);
        assert_eq!(parse(&striped), Some(("🇯🇵", 1)));
        for k in [
            "",
            "u/Kappa",
            "\u{1}emoji",
            "\u{1}emoji1",
            "\u{1}emoji1\n",
            "\u{1}emoji9\n🌇",
            "\u{1}emojix\n🌇",
            &crate::emote::render::badge_key("u/x"),
        ] {
            assert_eq!(parse(k), None, "{k:?}");
        }
        // a heatsync badge's picture is a key like any emoji's, on its own cluster
        let m = key(&mark("ember"), false);
        assert_eq!(parse(&m), Some(("\u{2}ember", 1)));
        assert_eq!(width(1), 2);
        assert_eq!(width(BIG_SCALE), 2 * BIG_SCALE);
    }
}
