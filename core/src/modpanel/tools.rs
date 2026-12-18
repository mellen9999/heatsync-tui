//! the moderator tools typed in the box: shield mode, a warning, an announcement, a shoutout. a
//! role (`/vip`, `/mod`) is the broadcaster's own and lives beside them. parsing only.

use crate::i18n::tr;

/// the longest reason a warning carries, and the longest announcement, in characters.
pub const MAX_REASON: usize = 500;
pub const MAX_ANNOUNCE: usize = 500;

/// the announcement colours twitch has; `primary` is the channel's own.
pub const COLORS: [&str; 5] = ["primary", "blue", "green", "orange", "purple"];

/// a twitch login as typed: the `@` dropped, lowercased, 1 to 25 of a-z 0-9 _.
pub fn login(s: &str) -> Option<String> {
    let l = s.trim().trim_start_matches('@').to_lowercase();
    (!l.is_empty() && l.len() <= 25 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(l)
}

/// no control characters anywhere: a pasted newline would end the line the server shows.
fn clean(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

/// `/announce [colour] <text>`: the colour (the first word, when it names one and a text follows;
/// else `primary`) and the text. `blue` alone is the text "blue". `Err(Some(words))` = too long,
/// `Err(None)` = nothing to say (or a control character in it).
pub fn announce(arg: &str) -> Result<(&'static str, String), Option<&'static str>> {
    let named = |w: &str| COLORS.iter().copied().find(|c| *c == w.to_lowercase());
    let arg = arg.trim();
    let lead = arg
        .split_once(char::is_whitespace)
        .and_then(|(first, tail)| Some((named(first)?, tail.trim())));
    let (color, body) = match lead {
        Some((c, tail)) if !tail.is_empty() => (c, tail),
        _ => ("primary", arg),
    };
    if body.is_empty() || !clean(body) {
        Err(None)
    } else if body.chars().count() > MAX_ANNOUNCE {
        Err(Some(tr("panel.announce_long")))
    } else {
        Ok((color, body.to_string()))
    }
}

/// `/warn <user> <reason>`: the login and the reason (cut at 500).
pub fn warn(arg: &str) -> Option<(String, String)> {
    let (who, why) = arg.split_once(char::is_whitespace)?;
    let reason: String = why.trim().chars().take(MAX_REASON).collect();
    (clean(&reason) && !reason.is_empty()).then(|| login(who).map(|u| (u, reason)))?
}

/// a command that takes exactly one login: `/shoutout <user>`, `/vip <user>`.
pub fn one_login(arg: &str) -> Option<String> {
    (!arg.contains(char::is_whitespace)).then(|| login(arg))?
}

/// `/shield [on|off]`: `None` = flip it.
pub fn shield(arg: &str) -> Option<Option<bool>> {
    match arg.to_lowercase().as_str() {
        "" => Some(None),
        "on" => Some(Some(true)),
        "off" => Some(Some(false)),
        _ => None,
    }
}

/// twitch's fifteen free chat colours, as the server wants them.
pub const NAMED: [&str; 15] = [
    "blue",
    "blue_violet",
    "cadet_blue",
    "chocolate",
    "coral",
    "dodger_blue",
    "firebrick",
    "golden_rod",
    "green",
    "hot_pink",
    "orange_red",
    "red",
    "sea_green",
    "spring_green",
    "yellow_green",
];

/// `/color <name|#hex>`: a twitch colour name (case, spaces, `_` and `-` do not matter) or
/// `#rrggbb` (`#rgb` and the bare digits too), as the server takes it.
pub fn color(arg: &str) -> Option<String> {
    let low = arg.trim().to_ascii_lowercase();
    let key: String = low
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .collect();
    if let Some(n) = NAMED.iter().find(|n| n.replace('_', "") == key) {
        return Some((*n).to_string());
    }
    let hex = low.strip_prefix('#').unwrap_or(&low);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{hex}")),
        3 => Some(format!(
            "#{}",
            hex.chars().flat_map(|c| [c, c]).collect::<String>()
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_a_twitch_name_or_hex() {
        assert_eq!(color("Coral"), Some("coral".into()));
        assert_eq!(color("orangered"), Some("orange_red".into()));
        assert_eq!(color("blue violet"), Some("blue_violet".into()));
        assert_eq!(color("Blue-Violet"), Some("blue_violet".into()));
        assert_eq!(color("#FF8800"), Some("#ff8800".into()));
        assert_eq!(color("f80"), Some("#ff8800".into()));
        assert_eq!(color("#f80"), Some("#ff8800".into()));
        for bad in ["", "mauve", "#12345", "#gg0000", "#1234567", "red blue"] {
            assert_eq!(color(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_login_is_lowercased_and_bounded() {
        assert_eq!(login("@Bob_1"), Some("bob_1".into()));
        assert_eq!(login("b.o.b"), None);
        assert_eq!(login(&"a".repeat(26)), None);
        assert_eq!(login(""), None);
        assert_eq!(one_login("bob"), Some("bob".into()));
        assert_eq!(one_login("bob alice"), None);
    }

    #[test]
    fn announce_takes_a_colour_word_and_blue_alone_is_text() {
        let ok = |a: &str| announce(a).unwrap();
        assert_eq!(ok("hello all"), ("primary", "hello all".into()));
        assert_eq!(ok("Blue hello all"), ("blue", "hello all".into()));
        assert_eq!(ok("blue"), ("primary", "blue".into()));
        assert_eq!(ok("primary x"), ("primary", "x".into()));
        assert_eq!(announce(""), Err(None));
        assert_eq!(announce("  "), Err(None));
        assert!(announce(&"x".repeat(501)).unwrap_err().is_some());
        assert!(announce(&"x".repeat(500)).is_ok());
        assert_eq!(announce("a\nb"), Err(None));
    }

    #[test]
    fn a_warning_needs_a_user_and_a_reason_and_cuts_a_long_one() {
        assert_eq!(
            warn("@Bob  stop  spamming "),
            Some(("bob".into(), "stop  spamming".into()))
        );
        assert_eq!(warn("bob"), None);
        assert_eq!(warn("bob   "), None);
        assert_eq!(warn("b.o.b why"), None);
        let long = format!("bob {}", "x".repeat(900));
        assert_eq!(warn(&long).unwrap().1.len(), MAX_REASON);
    }

    #[test]
    fn shield_is_on_off_or_a_flip() {
        assert_eq!(shield(""), Some(None));
        assert_eq!(shield("ON"), Some(Some(true)));
        assert_eq!(shield("off"), Some(Some(false)));
        assert_eq!(shield("maybe"), None);
    }
}
