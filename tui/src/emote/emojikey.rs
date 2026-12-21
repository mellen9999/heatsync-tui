//! the cache key of an emoji drawn as a picture (the console tier only): the
//! emoji itself plus how many rows tall it is. a line's emoji are the emotes' own
//! height ([`BODY_SCALE`] rows, `emoji_size=1x` takes them back to one) and
//! [`heatsync_core::only::BIG_SCALE`] times that on a big line, the same
//! enlargement an emote gets. every row of it is two cells wide, and the cells
//! are held before the picture lands, so a line never moves.

use heatsync_core::only::BIG_SCALE;

/// an emoji's width in cells per row of its height: every emoji is two columns wide, as its text.
pub(crate) const W: u16 = 2;
/// the rows a line's emoji are by default: the emotes' own height.
pub(crate) const BODY_SCALE: u16 = 2;
/// the most rows a key can name: a big line's emoji at the default size.
pub(crate) const MAX_ROWS: u16 = BODY_SCALE * BIG_SCALE;

/// the rows of a line's emoji: `small` (`emoji_size=1x`) is one row, else the emotes' height, and
/// [`BIG_SCALE`] times that on a big line.
pub(crate) fn rows(big: bool, small: bool) -> u16 {
    let base = if small { 1 } else { BODY_SCALE };
    if big {
        base * BIG_SCALE
    } else {
        base
    }
}
/// a tag no chat text can hold (a control byte) before the rows and the emoji.
const TAG: &str = "\u{1}emoji";

/// the first character of a heatsync badge's own picture: a cluster no chat text can hold (a control
/// byte), so the font is never asked for it and nothing a chatter sends can forge one.
pub(crate) const MARK: char = '\u{2}';

/// the cluster of a heatsync badge's picture (`hsbadge` id): drawn by us, not found in a font.
pub(crate) fn mark(id: &str) -> String {
    format!("{MARK}{id}")
}

/// the picture key of `cluster` drawn `rows` tall (one for a mark in a row of text, [`rows`] for a line's emoji).
pub(crate) fn key(cluster: &str, rows: u16) -> String {
    format!("{TAG}{rows}\n{cluster}")
}

/// a key's emoji and the rows it is drawn at; None for any other picture's key.
/// a stripe's tag after the emoji is left to the caller.
pub(crate) fn parse(key: &str) -> Option<(&str, u16)> {
    let rest = key.strip_prefix(TAG)?;
    let (rows, rest) = rest.split_once('\n')?;
    let rows: u16 = rows.parse().ok().filter(|r| (1..=MAX_ROWS).contains(r))?;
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
        assert_eq!(parse(&key("🌇", 1)), Some(("🌇", 1)));
        assert_eq!(parse(&key("🌇", 2)), Some(("🌇", 2)));
        assert_eq!(parse(&key("👨‍👩‍👧", 4)), Some(("👨‍👩‍👧", MAX_ROWS)));
        // on a stripe the tier appends its own tag after the emoji
        let striped = crate::zebra::picture_key(key("🇯🇵", 1), crate::zebra::Under::Stripe);
        assert_eq!(parse(&striped), Some(("🇯🇵", 1)));
        for k in [
            "",
            "u/Kappa",
            "\u{1}emoji",
            "\u{1}emoji1",
            "\u{1}emoji1\n",
            "\u{1}emoji5\n🌇",
            "\u{1}emoji0\n🌇",
            "\u{1}emojix\n🌇",
            &crate::emote::render::badge_key("u/x"),
        ] {
            assert_eq!(parse(k), None, "{k:?}");
        }
        // a heatsync badge's picture is a key like any emoji's, on its own cluster
        let m = key(&mark("ember"), 1);
        assert_eq!(parse(&m), Some(("\u{2}ember", 1)));
        assert_eq!(width(1), 2);
        assert_eq!(width(2), 4);
        assert_eq!(width(MAX_ROWS), 8);
        // the default is the emotes' height, small is one row, big is twice either
        assert_eq!(BODY_SCALE, crate::emote::render::EMOTE_H);
        assert_eq!(MAX_ROWS, crate::emote::render::BIG_H);
        assert_eq!(
            [
                rows(false, false),
                rows(true, false),
                rows(false, true),
                rows(true, true)
            ],
            [2, 4, 1, 2]
        );
    }
}
