//! emoji by name: `:skull` is 💀. the table is heatsync's own (the site's `emoji-data.json`, gemoji
//! names, the same file the desktop app and the extension carry): one text file of `name glyph` lines
//! compiled in, never parsed into memory — a lookup walks the text. the law ranks these as its last
//! tier ([`crate::law::Tier::Emoji`]); this file only says which names there are.

use crate::emote::Emote;

const TABLE: &str = include_str!("../data/emoji.txt");

/// the provider the law's emoji tier carries: no mark, no picture, never blocked.
pub const PROVIDER: &str = "emoji";

fn rows() -> impl Iterator<Item = (&'static str, &'static str)> {
    TABLE.lines().filter_map(|l| l.split_once(' '))
}

/// the glyph a shortcode names (`skull` → 💀), lowercase and without its colons.
pub fn glyph(code: &str) -> Option<&'static str> {
    rows().find(|(n, _)| *n == code).map(|(_, g)| g)
}

/// every shortcode whose name holds `typed` (any case, a leading or closing colon ignored) as the
/// law's emoji tier: the name is the shortcode and the id too, so two names of one glyph are two rows.
/// the law ranks them and drops what does not match.
pub fn pool(typed: &str) -> Vec<Emote> {
    let low = typed
        .trim_start_matches(':')
        .trim_end_matches(':')
        .to_ascii_lowercase();
    if low.is_empty() {
        return Vec::new();
    }
    rows()
        .filter(|(n, _)| n.contains(&low))
        .map(|(n, _)| Emote {
            name: n.to_string(),
            url: String::new(),
            provider: PROVIDER.to_string(),
            id: n.to_string(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_the_sites_and_never_drifts_unseen() {
        // the site's public/static/emoji-data.json, desktop's emoji.txt: 1950 names. a change here is a
        // change on every app, so it is a change to this line too
        assert_eq!(rows().count(), 1950);
        assert_eq!(
            crate::blockid::sha256_hex(TABLE.as_bytes()),
            "803138eb080e33c3f46dac803042f193c996c002bb80d66aa28c04b53a06c289"
        );
        assert_eq!(glyph("skull"), Some("💀"));
        assert_eq!(glyph("100"), Some("💯"));
        assert_eq!(glyph("nope_not_a_name"), None);
    }

    #[test]
    fn every_row_is_a_lowercase_name_and_one_glyph_the_emoji_reader_knows() {
        let mut bad = Vec::new();
        for (n, g) in rows() {
            assert!(
                !n.is_empty()
                    && n.bytes().all(|b| b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b == b'_'
                        || b == b'+'
                        || b == b'-'),
                "{n}"
            );
            if crate::emoji::cluster(g) != Some(g.len()) {
                bad.push(format!("{n} {g}"))
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn the_pool_holds_the_names_that_hold_the_word() {
        let names = |t: &str| pool(t).into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert!(names("skull").contains(&"skull".to_string()));
        assert!(names(":SKUL:").contains(&"skull".to_string()));
        assert!(names("kul").iter().all(|n| n.contains("kul")));
        assert!(pool("").is_empty() && pool("::").is_empty());
        assert!(pool("zzzzqq").is_empty());
    }
}
