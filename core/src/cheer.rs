//! twitch cheer words ("Cheer100", a channel's "Kappa500") drawn as their art, as the site and the desktop
//! app do. only a line twitch itself tagged with bits is read this way (a plain line that says "Cheer100"
//! stays text). the rule is twitch's: a known prefix (any case) + digits, a whole word, and the tier is the
//! highest one at or under the amount. the art is heatsync's answer for a room (`/api/cheermotes/twitch/:login`),
//! hostile json: every address is checked against the one host the server hands out, every size bounded.
//! cheermotes are not emotes: they join a line as its own refs, and the law never sees them.

use std::collections::HashMap;

use serde_json::Value;

use crate::emote::{msg_ref, Emote};

/// the one host the art comes from; an address on any other host is dropped.
pub const HOST: &str = "d3aqoihi2n8ty8.cloudfront.net";
const PROVIDER: &str = "cheer";
const MAX_PREFIXES: usize = 200;
const MAX_TIERS: usize = 20;
/// the most pictures one line draws; its other cheer words stay text.
pub const MAX_PER_LINE: usize = 20;
const MAX_DIGITS: usize = 9;

/// a room's art: each prefix (lowercase) and its tiers, smallest first. a tier is its `min` and the
/// address of its still picture at 2x.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Art(HashMap<String, Vec<(u32, String)>>);

/// `/api/cheermotes/twitch/:login` for a room, `None` when the room is no twitch login.
pub fn path(room: &str) -> Option<String> {
    let ok = (1..=25).contains(&room.len())
        && room
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    ok.then(|| format!("/api/cheermotes/twitch/{room}"))
}

fn on_host(u: &str) -> bool {
    u.strip_prefix("https://")
        .and_then(|r| r.strip_prefix(HOST))
        .is_some_and(|r| r.starts_with('/'))
        && u.len() <= 512
        && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn prefix_ok(p: &str) -> bool {
    (1..=25).contains(&p.len())
        && p.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// the picture's address: `u` is the still 1x and 2x, both must be there and on the host.
fn still(t: &Value) -> Option<String> {
    let s = t.get("still")?;
    let one = |k: &str| {
        s.get(k)
            .and_then(Value::as_str)
            .filter(|u| on_host(u))
            .map(str::to_string)
    };
    one("1")?;
    one("2")
}

impl Art {
    /// the server's answer `{prefixes: {prefix: [{min, animated, still}]}}`. an answer with no usable
    /// prefix is not art (`None`), so a later ask tries again. the animated art is not read: a line's
    /// cheer is drawn from its still picture.
    pub fn parse(v: &Value) -> Option<Art> {
        let mut out = HashMap::new();
        for (prefix, tiers) in v.get("prefixes")?.as_object()?.iter().take(MAX_PREFIXES) {
            let prefix = prefix.to_ascii_lowercase();
            let Some(tiers) = tiers.as_array().filter(|_| prefix_ok(&prefix)) else {
                continue;
            };
            let mut good: Vec<(u32, String)> = tiers
                .iter()
                .take(MAX_TIERS)
                .filter_map(|t| {
                    let min = u32::try_from(t.get("min")?.as_u64()?)
                        .ok()
                        .filter(|&m| m >= 1)?;
                    Some((min, still(t)?))
                })
                .collect();
            if !good.is_empty() {
                good.sort_by_key(|t| t.0);
                out.insert(prefix, good);
            }
        }
        (!out.is_empty()).then_some(Art(out))
    }

    /// the twitch reading of a word: the picture of its tier and the amount it names, else `None`.
    pub fn word(&self, word: &str) -> Option<(&str, u32)> {
        if !word.is_ascii() {
            return None;
        }
        for k in (1..word.len()).rev() {
            let (head, tail) = word.split_at(k);
            if tail.len() > MAX_DIGITS || !tail.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Some(amount) = tail.parse::<u32>().ok().filter(|&n| n >= 1) else {
                continue;
            };
            let Some(tiers) = self.0.get(head.to_ascii_lowercase().as_str()) else {
                continue;
            };
            let tier = tiers.iter().rfind(|t| t.0 <= amount).unwrap_or(&tiers[0]);
            return Some((&tier.1, amount));
        }
        None
    }

    /// the refs a cheer line's words take: one per distinct cheer word, at most [`MAX_PER_LINE`].
    pub fn dress(&self, text: &str) -> Vec<Emote> {
        let mut out: Vec<Emote> = Vec::new();
        for w in text.split_whitespace() {
            if out.len() >= MAX_PER_LINE {
                break;
            }
            if out.iter().any(|e| e.name == w) {
                continue;
            }
            let Some((url, _)) = self.word(w) else {
                continue;
            };
            if let Some(e) = msg_ref(w, url, PROVIDER, false) {
                out.push(e.into_pick());
            }
        }
        out
    }
}

/// the amount a drawn cheer word names: `Some` only for a picture from the cheer host (a stack of
/// anything else, whatever its name, is no cheer).
pub fn amount_of(name: &str, url: &str) -> Option<u32> {
    if !on_host(url) {
        return None;
    }
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits == name.len() || digits > MAX_DIGITS {
        return None;
    }
    name[name.len() - digits..].parse().ok().filter(|&n| n >= 1)
}

/// which colour the amount wears: one rung per tier, `0` = the line's own colour.
/// 5 yellow, 4 red, 3 cyan, 2 green, 1 magenta.
pub fn rung(amount: u32) -> u8 {
    match amount {
        100_000.. => 5,
        10_000.. => 4,
        5_000.. => 3,
        1_000.. => 2,
        100.. => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn u(p: &str, min: u32, r: u8) -> String {
        format!("https://{HOST}/actions/{p}/dark/static/{min}/{r}.png")
    }

    fn tier(p: &str, min: u32) -> Value {
        json!({"min": min, "still": {"1": u(p, min, 1), "2": u(p, min, 2), "4": u(p, min, 4)}})
    }

    fn art() -> Art {
        let v = json!({"prefixes": {"Cheer": [tier("cheer", 100), tier("cheer", 1), tier("cheer", 1000)],
            "kappa": [tier("kappa", 1)]}});
        Art::parse(&v).expect("art")
    }

    #[test]
    fn a_word_is_a_prefix_any_case_and_digits_at_the_tier_under_the_amount() {
        let a = art();
        assert_eq!(a.word("Cheer1"), Some((u("cheer", 1, 2).as_str(), 1)));
        assert_eq!(a.word("cheer99").unwrap().0, u("cheer", 1, 2));
        assert_eq!(a.word("CHEER100").unwrap().0, u("cheer", 100, 2));
        assert_eq!(
            a.word("Cheer1500").unwrap(),
            (u("cheer", 1000, 2).as_str(), 1500)
        );
        for no in [
            "Cheer",
            "Cheer0",
            "Cheerx5",
            "5",
            "Cheer100x",
            "Cheer1234567890",
            "Dheer1",
            "Kappa1é",
        ] {
            assert!(a.word(no).is_none(), "{no}");
        }
    }

    #[test]
    fn a_line_dresses_each_distinct_cheer_word_once_as_the_lines_own_pick() {
        let got = art().dress("Cheer100 hi Cheer100 Kappa5 cheer1");
        let names: Vec<_> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Cheer100", "Kappa5", "cheer1"]);
        assert!(got.iter().all(|e| e.kind == crate::emote::RefKind::Pick));
        assert!(art().dress("no cheers here").is_empty());
        let many: String = (1..=30).map(|n| format!("Cheer{n} ")).collect();
        assert_eq!(art().dress(&many).len(), MAX_PER_LINE);
    }

    #[test]
    fn an_answer_off_the_host_or_without_a_still_pair_is_dropped_and_none_is_no_art() {
        let off = json!({"prefixes": {"cheer": [{"min": 1, "still": {
            "1": "https://evil.example/1.png", "2": "https://evil.example/2.png"}}]}});
        assert!(Art::parse(&off).is_none());
        let one = json!({"prefixes": {"cheer": [{"min": 1, "still": {"1": u("cheer", 1, 1)}}]}});
        assert!(Art::parse(&one).is_none());
        let sneaky = json!({"prefixes": {"cheer": [{"min": 1, "still": {
            "1": format!("https://{HOST}.evil.example/1.png"),
            "2": format!("https://{HOST}.evil.example/2.png")}}]}});
        assert!(Art::parse(&sneaky).is_none());
        assert!(Art::parse(&json!({})).is_none());
        let bad_prefix = json!({"prefixes": {"che er": [tier("x", 1)], "": [tier("x", 1)]}});
        assert!(Art::parse(&bad_prefix).is_none());
    }

    #[test]
    fn the_amount_is_read_only_from_a_picture_on_the_cheer_host() {
        assert_eq!(amount_of("Cheer100", &u("cheer", 100, 2)), Some(100));
        assert_eq!(
            amount_of("Cheer100", "https://cdn.7tv.app/emote/x/2x.webp"),
            None
        );
        assert_eq!(amount_of("Cheer", &u("cheer", 1, 2)), None);
        assert_eq!(amount_of("100", &u("cheer", 1, 2)), None);
        assert_eq!(amount_of("Cheer0", &u("cheer", 1, 2)), None);
    }

    #[test]
    fn the_amount_colour_has_one_rung_per_tier_and_the_path_takes_only_a_twitch_login() {
        let r: Vec<u8> = [1, 99, 100, 999, 1000, 5000, 10_000, 100_000]
            .map(rung)
            .to_vec();
        assert_eq!(r, [0, 0, 1, 1, 2, 3, 4, 5]);
        assert_eq!(
            path("nl_demo1").as_deref(),
            Some("/api/cheermotes/twitch/nl_demo1")
        );
        for bad in ["", "A", "a/b", "a b", "../x", &"a".repeat(26)] {
            assert!(path(bad).is_none(), "{bad}");
        }
    }
}
