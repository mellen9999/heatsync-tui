//! seasons for the emote law: which month a holiday lives in, and which emote
//! names belong to it. the site's `shared/emote-seasons.ts`, same rules.
//!
//! pure: no clock, no i/o. the law reads the season from its ctx and the app
//! picks it from the local month.
//!
//! name rule. a season word counts in a name when it sits at a word edge: it
//! starts the name, follows a non-letter, starts a camelCase hump, or ends the
//! name (a variant named after its base: `pepexmas`). a word buried mid-lowercase
//! (`pepesantahat`) is a miss. `witch` is start-edge only, since it ends `twitch`
//! and `switch`. a 7tv tag counts only when it IS a season word, whole.

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Season {
    Christmas,
    Halloween,
}

const ORDER: [Season; 2] = [Season::Christmas, Season::Halloween];

impl Season {
    /// local months 1-12 the season is on
    fn months(self) -> &'static [u32] {
        match self {
            Season::Christmas => &[12],
            Season::Halloween => &[10],
        }
    }

    /// lowercase words
    fn words(self) -> &'static [&'static str] {
        match self {
            Season::Christmas => &[
                "xmas",
                "christmas",
                "santa",
                "holiday",
                "festive",
                "snowman",
                "reindeer",
                "grinch",
                "jingle",
                "candycane",
                "mistletoe",
            ],
            Season::Halloween => &[
                "halloween",
                "spooky",
                "pumpkin",
                "witch",
                "vampire",
                "candycorn",
                "trickortreat",
            ],
        }
    }
}

/// words that may not match as the tail of a longer name: they end real, unrelated names
const START_ONLY: [&str; 1] = ["witch"];

/// the season a local month (1-12) is in, or none
pub fn season_of(month: u32) -> Option<Season> {
    ORDER.into_iter().find(|s| s.months().contains(&month))
}

/// the season to hand the law: only with the setting on, and only in a season's month
pub fn active(on: bool, month: u32) -> Option<Season> {
    if on {
        season_of(month)
    } else {
        None
    }
}

/// does the word at `pos` sit at a word edge: the start, after a non-letter, a camelCase hump, or the end (unless start-only)
fn at_edge(name: &[char], lower: &[char], word: &[char], word_str: &str, pos: usize) -> bool {
    let prev = if pos == 0 { None } else { Some(name[pos - 1]) };
    if prev.is_none_or(|c| !c.is_alphabetic()) {
        return true;
    }
    if name[pos].is_uppercase() && prev.is_some_and(char::is_lowercase) {
        return true;
    }
    pos + word.len() == lower.len() && !START_ONLY.contains(&word_str)
}

fn positions(lower: &[char], w: &[char]) -> Vec<usize> {
    if w.is_empty() || lower.len() < w.len() {
        return Vec::new();
    }
    (0..=(lower.len() - w.len()))
        .filter(|&pos| lower[pos..pos + w.len()] == w[..])
        .collect()
}

fn has_word(name: &[char], lower: &[char], word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    positions(lower, &w)
        .into_iter()
        .any(|pos| at_edge(name, lower, &w, word, pos))
}

/// the name's characters and its lowercase, read the same way everywhere
fn spell(name: &str) -> (Vec<char>, Vec<char>) {
    let chars: Vec<char> = name.chars().collect();
    // lowercasing can change a name's length (rare): then the spelling is read from the lowercase form
    let lower: Vec<char> = name.to_lowercase().chars().collect();
    if chars.len() == lower.len() {
        (chars, lower)
    } else {
        (lower.clone(), lower)
    }
}

/// does this name belong to this season by the name rule
pub fn is_seasonal(name: &str, season: Season) -> bool {
    let (spelled, lower) = spell(name);
    season.words().iter().any(|w| has_word(&spelled, &lower, w))
}

/// is `name` the season's own version of the word `typed`: seasonal, and with one season word taken out at
/// the edge the name rule matched it (and the `_`/`-` left at that seam) it spells `typed`, any case.
/// `pepeXmas`, `XmasPepe`, `pepe_santa`, `pepexmas` are christmas twins of `pepe`; `pepeHatXmas` is not
/// (what is left is `pepeHat`), and neither is `pepe` (not seasonal) or a name that is only the season word
pub fn is_season_twin(name: &str, typed: &str, season: Season) -> bool {
    let want: Vec<char> = typed.to_lowercase().chars().collect();
    if want.is_empty() {
        return false;
    }
    let (spelled, lower) = spell(name);
    let seam = |c: &char| *c == '_' || *c == '-';
    for word in season.words() {
        let w: Vec<char> = word.chars().collect();
        for pos in positions(&lower, &w) {
            if !at_edge(&spelled, &lower, &w, word, pos) {
                continue;
            }
            let left = spelled[..pos]
                .iter()
                .rposition(|c| !seam(c))
                .map_or(0, |i| i + 1);
            let right = spelled[pos + w.len()..]
                .iter()
                .position(|c| !seam(c))
                .map_or(spelled.len(), |i| pos + w.len() + i);
            let rest: Vec<char> = spelled[..left]
                .iter()
                .chain(&spelled[right..])
                .copied()
                .collect();
            if !rest.is_empty()
                && rest
                    .iter()
                    .collect::<String>()
                    .to_lowercase()
                    .chars()
                    .eq(want.iter().copied())
            {
                return true;
            }
        }
    }
    false
}

/// the first season whose word a 7tv tag IS, or none: anything else in the tags is no season
pub fn season_of_tags<S: AsRef<str>>(tags: &[S]) -> Option<Season> {
    ORDER.into_iter().find(|s| {
        tags.iter()
            .any(|t| s.words().contains(&t.as_ref().to_lowercase().as_str()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Season::{Christmas, Halloween};

    #[test]
    fn a_month_maps_to_its_season() {
        assert_eq!(season_of(12), Some(Christmas));
        assert_eq!(season_of(10), Some(Halloween));
        for m in [1, 2, 3, 4, 5, 6, 7, 8, 9, 11] {
            assert_eq!(season_of(m), None);
        }
    }

    #[test]
    fn it_is_on_only_with_the_setting_in_a_season_month() {
        assert_eq!(active(true, 12), Some(Christmas));
        assert_eq!(active(false, 12), None);
        assert_eq!(active(true, 6), None);
    }

    #[test]
    fn a_word_at_an_edge_matches() {
        for n in [
            "xmasPepe",
            "PepeXmas",
            "pepexmas",
            "pepe_xmas",
            "Pepe-Santa",
            "SantaHat",
            "PEPEXMAS",
            "MerryChristmas",
            "ChristmasTree",
        ] {
            assert!(is_seasonal(n, Christmas), "{n}");
        }
        for n in [
            "PepeSpooky",
            "spookyPepe",
            "HalloweenCat",
            "WitchHat",
            "pepeWitch",
            "PumpkinKing",
        ] {
            assert!(is_seasonal(n, Halloween), "{n}");
        }
    }

    #[test]
    fn witch_never_matches_the_tail_of_twitch_or_switch() {
        for n in [
            "twitch",
            "Twitch",
            "TWITCH",
            "PepeTwitch",
            "pepeSwitch",
            "switch",
            "NintendoSwitch",
            "twitchy",
        ] {
            assert!(!is_seasonal(n, Halloween), "{n}");
        }
    }

    #[test]
    fn a_word_buried_mid_lowercase_is_a_miss() {
        assert!(!is_seasonal("pepesantahat", Christmas));
        assert!(!is_seasonal("pleasantly", Christmas));
    }

    #[test]
    fn the_christmas_version_of_a_word_is_its_twin() {
        for n in [
            "pepeXmas",
            "XmasPepe",
            "pepe_santa",
            "pepexmas",
            "PEPEXMAS",
            "Pepe-Xmas",
            "xmas_pepe",
        ] {
            assert!(is_season_twin(n, "pepe", Christmas), "{n}");
        }
        assert!(is_season_twin("peepoChristmas", "peepo", Christmas));
        assert!(is_season_twin("pepeXmas", "PEPE", Christmas));
    }

    #[test]
    fn not_a_twin_when_more_is_left_or_nothing() {
        assert!(!is_season_twin("pepeHatXmas", "pepe", Christmas));
        assert!(!is_season_twin("PepeSantaHat", "pepe", Christmas));
        assert!(!is_season_twin("pepe", "pepe", Christmas));
        assert!(!is_season_twin("peepoXmas", "pepe", Christmas));
        assert!(!is_season_twin("Santa", "santa", Christmas));
        assert!(!is_season_twin("Santa", "", Christmas));
        assert!(!is_season_twin("pepeXmas", "", Christmas));
        assert!(!is_season_twin("xmas_", "", Christmas));
    }

    #[test]
    fn a_word_buried_mid_lowercase_is_no_twin() {
        assert!(!is_season_twin("pepesantahat", "pepehat", Christmas));
    }

    #[test]
    fn witch_twins_only_at_a_start_or_hump() {
        assert!(is_season_twin("witchPepe", "pepe", Halloween));
        assert!(is_season_twin("pepeWitch", "pepe", Halloween));
        assert!(!is_season_twin("pepewitch", "pepe", Halloween));
        assert!(!is_season_twin("twitch", "twi", Halloween));
        assert!(is_season_twin("pepeSpooky", "pepe", Halloween));
        assert!(!is_season_twin("pepeSpooky", "pepe", Christmas));
    }

    #[test]
    fn year_round_names_stay_out() {
        for n in ["ghost", "Skeleton", "zombie", "Boo", "PepeGhost"] {
            for s in ORDER {
                assert!(!is_seasonal(n, s), "{n}");
            }
        }
    }

    #[test]
    fn a_7tv_tag_counts_only_as_a_whole_season_word() {
        assert_eq!(season_of_tags(&["XMAS"]), Some(Christmas));
        assert_eq!(season_of_tags(&["spooky", "x"]), Some(Halloween));
        assert_eq!(season_of_tags(&["higher", "better"]), None);
        assert_eq!(season_of_tags(&["xmasy"]), None);
        assert_eq!(season_of_tags::<&str>(&[]), None);
    }

    #[test]
    fn every_listed_word_is_lowercase() {
        for s in ORDER {
            for w in s.words() {
                assert_eq!(*w, w.to_lowercase());
            }
        }
    }
}
