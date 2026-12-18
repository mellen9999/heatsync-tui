//! the mod commands typed in the composer: /ban /unban /timeout /delete /nuke.
//!
//! twitch no longer runs these as chat text, so they are caught here and sent
//! through heatsync as real mod actions. parsing only — nothing here touches
//! the network.

use crate::hsauth::ModAction;
use heatsync_core::i18n::tr;

#[derive(Debug, PartialEq)]
pub enum Parsed {
    /// do `action` to `target` (a login, or a message id for Delete).
    Run(ModAction, String),
    /// typed wrong: say how it's done.
    Usage(&'static str),
    /// `/nuke <term> [seconds]`: the lines of the tab that said the term lately (lowercase), and the window.
    Nuke(String, u32),
}

/// a shorter `/nuke` term would take half the room with it.
const NUKE_MIN_TERM: usize = 2;
/// how far back `/nuke` looks when no seconds are typed, and the most it takes.
const NUKE_SECS: u32 = 30;
const NUKE_MAX_SECS: u32 = 300;

const MAX_TIMEOUT: u32 = 14 * 24 * 3600;
/// what the server takes of a reason (`reason` in `POST /api/cli/mod`), in characters.
const MAX_REASON: usize = 500;

/// `Some` when the line is one of ours. `last_id_of(user)` finds that user's
/// newest message id in the focused tab, for `/delete <user>`.
pub fn parse(line: &str, last_id_of: impl Fn(&str) -> Option<String>) -> Option<Parsed> {
    let body = line.trim().strip_prefix('/')?;
    if body.starts_with('/') {
        return None; // `//x` is an escaped literal
    }
    let mut it = body.split_whitespace();
    // the verb is a mod command only if the table says so (aliases resolve to the name)
    let spec = heatsync_core::cmds::find(it.next()?)
        .filter(|s| s.route == heatsync_core::cmds::Route::Mod)?;
    let first = it.next();
    match spec.name {
        "ban" => Some(match first.and_then(login) {
            Some(u) => Parsed::Run(ModAction::Ban(reason(it)), u),
            None => Parsed::Usage(tr("input.usage_ban")),
        }),
        "unban" => Some(match first.and_then(login) {
            Some(u) => Parsed::Run(ModAction::Unban, u),
            None => Parsed::Usage(tr("input.usage_unban")),
        }),
        "timeout" => Some(match first.and_then(login) {
            Some(u) => {
                // a word that isn't a duration is the start of the reason: it stays in it
                let rest = it.clone();
                match it.next().map(secs) {
                    None => Parsed::Run(ModAction::Timeout(600, None), u),
                    Some(Dur::Secs(s)) => Parsed::Run(ModAction::Timeout(s, reason(it)), u),
                    // a length past twitch's limit (or zero) is said, never quietly turned into ten minutes
                    Some(Dur::OutOfRange) => Parsed::Usage(tr("input.timeout_limit")),
                    Some(Dur::NotOne) => Parsed::Run(ModAction::Timeout(600, reason(rest)), u),
                }
            }
            None => Parsed::Usage(tr("input.usage_timeout")),
        }),
        "delete" => Some(match first {
            Some(a) if is_message_id(a) => Parsed::Run(ModAction::Delete, a.to_string()),
            Some(a) => match login(a).and_then(|u| last_id_of(&u)) {
                Some(id) => Parsed::Run(ModAction::Delete, id),
                None => Parsed::Usage(tr("input.usage_delete_none")),
            },
            None => Parsed::Usage(tr("input.usage_delete")),
        }),
        "nuke" => Some(nuke(first, it)),
        _ => None,
    }
}

/// `/nuke <term> [seconds]`: a term of two letters or more, a window clamped to 1-300 seconds.
fn nuke<'a>(term: Option<&str>, mut rest: impl Iterator<Item = &'a str>) -> Parsed {
    let usage = Parsed::Usage(tr("input.usage_nuke"));
    let Some(term) = term.map(str::to_lowercase) else {
        return usage;
    };
    if term.chars().count() < NUKE_MIN_TERM {
        return usage;
    }
    let secs = match rest.next() {
        None => NUKE_SECS,
        Some(s) => match s.trim_end_matches('s').parse::<u32>() {
            Ok(n) => n.clamp(1, NUKE_MAX_SECS),
            Err(_) => return usage,
        },
    };
    match rest.next() {
        Some(_) => usage,
        None => Parsed::Nuke(term, secs),
    }
}

/// the words left after the name (and the length) are the reason, as typed with single spaces. twitch
/// takes at most 500 characters of it, which is also what the server accepts: a longer one is cut there.
/// none typed is none.
fn reason<'a>(words: impl Iterator<Item = &'a str>) -> Option<String> {
    let r: String = words
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_REASON)
        .collect();
    (!r.is_empty()).then_some(r)
}

/// a twitch login: letters, digits, underscore, 1..=25, optional leading @.
pub(crate) fn login(s: &str) -> Option<String> {
    let s = s.trim_start_matches('@').to_lowercase();
    (!s.is_empty() && s.len() <= 25 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(s)
}

/// what a word after the user is: a length in seconds, a length twitch would refuse, or not a length.
enum Dur {
    Secs(u32),
    OutOfRange,
    NotOne,
}

/// `600`, `90s`, `10m`, `2h`, `1d` → seconds, 1..=14 days. digits with a unit (or none) are a length, so
/// `99d` and `0` are out of range, where `spamming` is just the start of the reason.
fn secs(s: &str) -> Dur {
    let s = s.to_lowercase();
    let Some(last) = s.chars().last() else {
        return Dur::NotOne;
    };
    let (num, mult) = match last {
        'm' => (&s[..s.len() - 1], 60),
        'h' => (&s[..s.len() - 1], 3600),
        'd' => (&s[..s.len() - 1], 86400),
        's' => (&s[..s.len() - 1], 1),
        c if c.is_ascii_digit() => (&s[..], 1),
        _ => return Dur::NotOne,
    };
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return Dur::NotOne;
    }
    num.parse::<u32>()
        .ok()
        .and_then(|n| n.checked_mul(mult))
        .filter(|v| (1..=MAX_TIMEOUT).contains(v))
        .map_or(Dur::OutOfRange, Dur::Secs)
}

/// platform message ids are uuids: 8-4-4-4-12 hex.
fn is_message_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }
    const ID: &str = "3b1c2d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d";

    #[test]
    fn ban_and_unban_take_a_user_and_ignore_the_at_and_case() {
        assert_eq!(
            parse("/ban @Troll", none),
            Some(Parsed::Run(ModAction::Ban(None), "troll".into()))
        );
        assert_eq!(
            parse("/ban troll being rude", none),
            Some(Parsed::Run(
                ModAction::Ban(Some("being rude".into())),
                "troll".into()
            ))
        );
        assert_eq!(
            parse("/unban troll", none),
            Some(Parsed::Run(ModAction::Unban, "troll".into()))
        );
        assert_eq!(
            parse("/untimeout troll", none),
            Some(Parsed::Run(ModAction::Unban, "troll".into()))
        );
        assert!(matches!(parse("/ban", none), Some(Parsed::Usage(_))));
        assert!(matches!(
            parse("/ban bad-name!", none),
            Some(Parsed::Usage(_))
        ));
    }

    #[test]
    fn timeout_defaults_to_ten_minutes_and_reads_units() {
        let t = |l: &str| parse(l, none);
        assert_eq!(
            t("/timeout a"),
            Some(Parsed::Run(ModAction::Timeout(600, None), "a".into()))
        );
        assert_eq!(
            t("/timeout a 30"),
            Some(Parsed::Run(ModAction::Timeout(30, None), "a".into()))
        );
        assert_eq!(
            t("/timeout a 10m"),
            Some(Parsed::Run(ModAction::Timeout(600, None), "a".into()))
        );
        assert_eq!(
            t("/timeout a 2h spam"),
            Some(Parsed::Run(
                ModAction::Timeout(7200, Some("spam".into())),
                "a".into()
            ))
        );
        assert_eq!(
            t("/timeout a spamming"),
            Some(Parsed::Run(
                ModAction::Timeout(600, Some("spamming".into())),
                "a".into()
            ))
        );
        // past twitch's 14-day cap, zero, or too big to count: the limit is said, nothing is sent
        for len in ["99d", "15d", "0", "0m", "99999999999", "999999999d"] {
            assert_eq!(
                t(&format!("/timeout a {len}")),
                Some(Parsed::Usage(tr("input.timeout_limit"))),
                "{len}"
            );
        }
        assert_eq!(
            t("/timeout a 14d"),
            Some(Parsed::Run(
                ModAction::Timeout(14 * 86400, None),
                "a".into()
            ))
        );
        // a word with digits in it that is not a length is still the reason
        assert_eq!(
            t("/timeout a 2fast"),
            Some(Parsed::Run(
                ModAction::Timeout(600, Some("2fast".into())),
                "a".into()
            ))
        );
        assert!(matches!(t("/timeout"), Some(Parsed::Usage(_))));
    }

    #[test]
    fn delete_takes_a_message_id_or_a_users_last_message() {
        assert_eq!(
            parse(&format!("/delete {ID}"), none),
            Some(Parsed::Run(ModAction::Delete, ID.into()))
        );
        let found = |u: &str| (u == "troll").then(|| ID.to_string());
        assert_eq!(
            parse("/delete @Troll", found),
            Some(Parsed::Run(ModAction::Delete, ID.into()))
        );
        assert!(matches!(
            parse("/delete nobody", found),
            Some(Parsed::Usage(_))
        ));
        assert!(matches!(parse("/delete", none), Some(Parsed::Usage(_))));
    }

    #[test]
    fn nuke_takes_a_term_of_two_letters_or_more_and_a_clamped_window() {
        let usage = Some(Parsed::Usage(tr("input.usage_nuke")));
        for bad in ["/nuke", "/nuke a", "/nuke spam lots", "/nuke spam 10 more"] {
            assert_eq!(parse(bad, none), usage, "{bad}");
        }
        let nuke = |t: &str, s| Some(Parsed::Nuke(t.into(), s));
        assert_eq!(parse("/NUKE Spam", none), nuke("spam", 30));
        assert_eq!(parse("/nuke spam 10s", none), nuke("spam", 10));
        assert_eq!(parse("/nuke spam 9000", none), nuke("spam", 300));
        assert_eq!(parse("/nuke spam 0", none), nuke("spam", 1));
        assert_eq!(parse("/nuker spam", none), None);
    }

    #[test]
    fn everything_else_is_not_ours() {
        for l in ["hello", "/me waves", "/vip x", "//ban x", "/join hot", "/"] {
            assert_eq!(parse(l, none), None, "{l}");
        }
    }

    #[test]
    fn verbs_are_case_insensitive() {
        assert_eq!(
            parse("/BAN x", none),
            Some(Parsed::Run(ModAction::Ban(None), "x".into()))
        );
    }
    #[test]
    fn a_typed_reason_is_kept_whole_and_cut_where_the_server_cuts_it() {
        let t = |l: &str| parse(l, none);
        // spaces between words fold to one, the name and the length are not part of it
        assert_eq!(
            t("/ban @Troll   spamming   the   emote wall"),
            Some(Parsed::Run(
                ModAction::Ban(Some("spamming the emote wall".into())),
                "troll".into()
            ))
        );
        assert_eq!(
            t("/timeout troll 10m links"),
            Some(Parsed::Run(
                ModAction::Timeout(600, Some("links".into())),
                "troll".into()
            ))
        );
        // a length alone is no reason; unban has none to carry
        assert_eq!(
            t("/timeout troll 10m"),
            Some(Parsed::Run(ModAction::Timeout(600, None), "troll".into()))
        );
        assert_eq!(
            t("/unban troll sorry"),
            Some(Parsed::Run(ModAction::Unban, "troll".into()))
        );
        let long = "é".repeat(600);
        let Some(Parsed::Run(ModAction::Ban(Some(r)), _)) = t(&format!("/ban troll {long}")) else {
            panic!("a long reason still bans");
        };
        assert_eq!(r.chars().count(), 500);
    }
}
