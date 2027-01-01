//! a chatter's heatsync emote set as `GET /api/users/emotes/batch` answers it, and which of it a line can
//! draw. the server's frame carries the set's emotes only when its cache already held them, so a sender's
//! first line was plain words; the site asks for the set itself and the terminal does the same, with the
//! site's rules (client/chat/sender-emotes.js): only the words the line has (an exact word, or the word
//! without a trailing overlay `0`, in any case), never one the sender got after the line was said or
//! stopped using before it, a 7tv one only when personal emotes are on, a withheld one (content flag) never.

use std::collections::HashSet;

use serde_json::Value;

use crate::emote::{msg_ref, Emote};

/// most emotes held for one sender. a heavy saver has hundreds (the site and the apps hold the whole set), so
/// this is a ceiling against a junk answer, not a trim of a real set: the word a sender typed can sit anywhere in it.
pub const MAX_SET: usize = 2000;
/// most of a sender's emotes drawn on one line.
pub const MAX_DRAW: usize = 64;
/// words of a line looked at.
const MAX_WORDS: usize = 400;
/// the server's clock against a platform's: the site's pad on both gates.
const SKEW_MS: u64 = 120_000;

/// one emote of the set, with when the sender had it (0 = not said).
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub emote: Emote,
    /// the name folded for matching a line's words, made once so a line costs no allocation per held emote.
    lower: Box<str>,
    /// when they got it (ms): a line said before this does not draw it.
    pub added_ms: u64,
    /// the last time they used the word (ms), for one they no longer own: a line said after this does not.
    pub until_ms: u64,
    /// when we learned they dropped it (ms, our own clock), 0 = still theirs: a line said after this does not
    /// draw it, one said while they held it still does. desktop's tombstone (`heatsync/senders.rs`).
    pub removed_ms: u64,
}

/// the site's `deriveProvider`: where the picture comes from.
fn provider(source: &str, url: &str) -> String {
    if url.contains("cdn.7tv.app") {
        "7tv".into()
    } else if url.contains("cdn.betterttv.net") {
        "bttv".into()
    } else if url.contains("cdn.frankerfacez.com") {
        "ffz".into()
    } else if !source.is_empty() && source != "extension" {
        source.into()
    } else {
        "heatsync".into()
    }
}

/// a server time: epoch ms, or `2026-12-17T10:00:00Z` / `2026-12-17 10:00:00`; 0 = unknown, and one more
/// than ten minutes ahead of now is a clock fault, also unknown.
fn when(v: Option<&Value>, now_ms: u64) -> u64 {
    let ms = match v {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => {
            let s = s.trim().replace(' ', "T");
            crate::iso::parse(&s).map_or(0, |t| u64::try_from(t).unwrap_or(0).saturating_mul(1000))
        }
        _ => 0,
    };
    if ms > now_ms.saturating_add(600_000) {
        0
    } else {
        ms
    }
}

/// one sender's rows → what can be drawn. a row with no picture (a content-flag stub) is dropped, so its word
/// stays plain text. `now_ms` is only for the future-date check.
pub fn parse(rows: &Value, now_ms: u64) -> Vec<Held> {
    let mut out: Vec<Held> = Vec::new();
    let mut names: HashSet<String> = HashSet::new();
    for r in rows.as_array().into_iter().flatten().take(MAX_SET * 2) {
        if out.len() >= MAX_SET {
            break;
        }
        let name = ["custom_name", "name"]
            .iter()
            .find_map(|k| r.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()));
        let (Some(name), Some(url)) = (name, r.get("url").and_then(Value::as_str)) else {
            continue;
        };
        if crate::cw::flagged(r) {
            continue;
        }
        let source = r.get("source").and_then(Value::as_str).unwrap_or("");
        let zw = r
            .get("zero_width")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // the same host rule as a sender's picks: a set row naming any other host is never fetched,
        // or every terminal that sees the sender's line would send its address to that host
        if !crate::proto::emote_host(url) {
            continue;
        }
        let Some(emote) = msg_ref(name, url, &provider(source, url), zw) else {
            continue;
        };
        // the live inventory comes first: a name it holds is never shadowed by an older pairing
        if !names.insert(emote.name.clone()) {
            continue;
        }
        out.push(Held {
            lower: emote.name.to_lowercase().into(),
            emote,
            added_ms: when(r.get("added_at"), now_ms),
            until_ms: when(r.get("until"), now_ms),
            removed_ms: 0,
        });
    }
    out
}

/// a sender's set read again: what `fresh` holds is theirs now; a name it lacks is tombstoned (lines said while
/// they had it keep it), never dropped, unless no start was ever known (nothing confirms a line was theirs). a
/// name it holds again with the same picture clears the tombstone and keeps the earliest start, so a re-add
/// never takes the emote off lines it already drew on. bounded at [`MAX_SET`], the oldest tombstones out first.
pub fn merge(old: &[Held], fresh: Vec<Held>, now_ms: u64) -> Vec<Held> {
    let mut out = fresh;
    let names: HashSet<String> = out.iter().map(|h| h.emote.name.clone()).collect();
    for h in &mut out {
        if let Some(was) = old
            .iter()
            .find(|o| o.emote.name == h.emote.name && o.emote.url == h.emote.url)
        {
            if was.added_ms != 0 && h.added_ms != 0 {
                h.added_ms = h.added_ms.min(was.added_ms);
            }
        }
    }
    for o in old {
        if names.contains(&o.emote.name) {
            continue;
        }
        if o.removed_ms != 0 {
            out.push(o.clone());
        } else if o.added_ms != 0 {
            let mut gone = o.clone();
            gone.removed_ms = now_ms.max(1);
            out.push(gone);
        }
    }
    if out.len() > MAX_SET {
        let mut dead: Vec<(u64, usize)> = out
            .iter()
            .enumerate()
            .filter(|(_, h)| h.removed_ms != 0)
            .map(|(i, h)| (h.removed_ms, i))
            .collect();
        dead.sort_unstable();
        let cut: HashSet<usize> = dead
            .into_iter()
            .take(out.len() - MAX_SET)
            .map(|(_, i)| i)
            .collect();
        let mut i = 0;
        out.retain(|_| {
            i += 1;
            !cut.contains(&(i - 1))
        });
        out.truncate(MAX_SET);
    }
    out
}

/// the emotes of `held` this line's `text` can draw, said at `at_ms` (0 = not known: no time gate).
/// `personal` = the viewer's personal-emotes switch: off leaves a sender's 7tv emotes as words.
pub fn used(held: &[Held], text: &str, at_ms: u64, personal: bool) -> Vec<Emote> {
    if held.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut words: HashSet<String> = HashSet::new();
    for w in text.split_whitespace().take(MAX_WORDS) {
        let l = w.to_lowercase();
        if l.chars().count() > 1 {
            if let Some(bare) = l.strip_suffix('0') {
                words.insert(bare.to_string());
            }
        }
        words.insert(l);
    }
    held.iter()
        .filter(|h| words.contains(&*h.lower))
        .filter(|h| personal || h.emote.provider != "7tv")
        .filter(|h| at_ms == 0 || h.added_ms == 0 || at_ms.saturating_add(SKEW_MS) >= h.added_ms)
        .filter(|h| at_ms == 0 || h.until_ms == 0 || at_ms <= h.until_ms.saturating_add(SKEW_MS))
        .filter(|h| at_ms == 0 || h.removed_ms == 0 || at_ms < h.removed_ms)
        .take(MAX_DRAW)
        .map(|h| h.emote.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_800_000_000_000;

    fn row(name: &str, extra: Value) -> Value {
        let mut r = json!({"custom_name": name, "url": format!("https://cdn.heatsync.org/{name}.webp"), "source": "upload"});
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    }

    #[test]
    fn a_row_with_a_picture_is_held_and_a_withheld_one_is_not() {
        let rows = json!([
            row("catJAM", json!({"zero_width": true})),
            {"name": "Hidden", "custom_name": "Hidden", "cw": "gore"},
            row("Flagged", json!({"cw": "nsfw"})),
            {"custom_name": "NoUrl"},
            {"url": "https://cdn.heatsync.org/x.webp"},
            row("bad name", json!({})),
            row("Plain", json!({"url": "http://insecure.example/p.webp"})),
            row("Odd", json!({"url": "https://x.example/a.webp"})),
        ]);
        let held = parse(&rows, NOW);
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].emote.name, "catJAM");
        assert!(held[0].emote.zero_width);
        assert_eq!(held[0].emote.provider, "upload");
    }

    #[test]
    fn a_row_on_a_host_that_serves_no_emotes_is_dropped_and_the_known_hosts_are_kept() {
        let at = |url: &str| parse(&json!([{"custom_name": "A", "url": url}]), NOW).len();
        for ok in [
            "https://cdn.7tv.app/emote/1/4x.webp",
            "https://cdn.betterttv.net/emote/1/3x.webp",
            "https://cdn.frankerfacez.com/emote/1/4",
            "https://cdn.heatsync.org/e/a.webp",
            "https://heatsync.org/e/a.webp",
            "https://static-cdn.jtvnw.net/emoticons/v2/1/static/dark/3.0",
            "https://files.kick.com/emotes/1/fullsize",
        ] {
            assert_eq!(at(ok), 1, "{ok}");
        }
        for bad in [
            "https://tracker.example/pixel.webp",
            "https://cdn.7tv.app.evil.example/a.webp",
            "https://evil.example/cdn.7tv.app/a.webp",
            "https://noththeheatsync.org/a.webp",
            "https://user@cdn.7tv.app/a.webp",
            "https://cdn.7tv.app:8443/a.webp",
            "http://cdn.7tv.app/a.webp",
        ] {
            assert_eq!(at(bad), 0, "{bad}");
        }
    }

    #[test]
    fn the_provider_is_read_off_the_address_as_the_site_does() {
        let p = |url: &str, source: &str| {
            let rows = json!([{"custom_name": "A", "url": url, "source": source}]);
            parse(&rows, NOW)[0].emote.provider.clone()
        };
        assert_eq!(p("https://cdn.7tv.app/emote/1/4x.webp", "upload"), "7tv");
        assert_eq!(p("https://cdn.betterttv.net/emote/1/3x", ""), "bttv");
        assert_eq!(p("https://cdn.frankerfacez.com/emote/1/4", ""), "ffz");
        assert_eq!(
            p("https://cdn.heatsync.org/a.webp", "extension"),
            "heatsync"
        );
        assert_eq!(p("https://cdn.heatsync.org/a.webp", ""), "heatsync");
    }

    #[test]
    fn a_name_the_live_inventory_holds_is_not_shadowed_and_the_set_is_bounded() {
        let rows = json!([
            {"custom_name": "Pog", "url": "https://cdn.heatsync.org/live.webp"},
            {"custom_name": "Pog", "url": "https://cdn.heatsync.org/old.webp", "until": NOW},
        ]);
        let held = parse(&rows, NOW);
        assert_eq!(held.len(), 1);
        assert!(held[0].emote.url.ends_with("live.webp"));
        let many: Vec<Value> = (0..MAX_SET + 500)
            .map(|i| row(&format!("e{i}"), json!({})))
            .collect();
        assert_eq!(parse(&Value::Array(many), NOW).len(), MAX_SET);
    }

    #[test]
    fn a_word_far_down_a_big_set_still_draws() {
        // a sender with hundreds of saved emotes: the word they typed sits well past the first sixty-four
        // (a real one had Sus at 78 and sus at 272 of 390, and sus drew as plain text)
        let mut rows: Vec<Value> = (0..390).map(|i| row(&format!("e{i}"), json!({}))).collect();
        rows[78] = row("Sus", json!({}));
        rows[272] = row("sus", json!({}));
        let h = parse(&Value::Array(rows), NOW);
        assert_eq!(h.len(), 390, "the whole set is held");
        let names: Vec<String> = used(&h, "a foe doxxing you? sus", 0, true)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(names.contains(&"sus".to_string()), "{names:?}");
        // a line still draws no more than a line can
        let line: Vec<String> = (0..200).map(|i| format!("e{i}")).collect();
        assert_eq!(used(&h, &line.join(" "), 0, true).len(), MAX_DRAW);
    }

    #[test]
    fn a_wire_time_at_the_top_of_the_range_does_not_overflow_the_time_gates() {
        let held = |added: u64, until: u64| {
            vec![Held {
                emote: msg_ref("A", "https://cdn.heatsync.org/a.webp", "upload", false).unwrap(),
                lower: "a".into(),
                added_ms: added,
                until_ms: until,
                removed_ms: 0,
            }]
        };
        // a line said at the end of time, a set row that ends at the end of time: no panic, and the
        // gates still decide (the line is far past the row's `until`, so it is not drawn unless
        // `until` reaches the same end)
        assert_eq!(used(&held(1, 0), "A", u64::MAX, true).len(), 1);
        assert_eq!(used(&held(1, 10), "A", u64::MAX, true).len(), 0);
        assert_eq!(used(&held(0, u64::MAX), "A", u64::MAX, true).len(), 1);
        assert_eq!(used(&held(u64::MAX, 0), "A", 5, true).len(), 0);
    }

    #[test]
    fn times_read_as_epoch_ms_or_the_servers_text_and_a_future_one_is_unknown() {
        let r = |extra: Value| parse(&json!([row("A", extra)]), NOW);
        assert_eq!(
            r(json!({"added_at": 1_700_000_000_000u64}))[0].added_ms,
            1_700_000_000_000
        );
        assert_eq!(
            r(json!({"added_at": "2026-12-17T10:00:00.000Z"}))[0].added_ms,
            1_797_501_600_000
        );
        assert_eq!(
            r(json!({"added_at": "2026-12-17 10:00:00"}))[0].added_ms,
            1_797_501_600_000
        );
        assert_eq!(r(json!({"added_at": "garbage"}))[0].added_ms, 0);
        assert_eq!(r(json!({"added_at": NOW + 3_600_000}))[0].added_ms, 0);
        assert_eq!(
            r(json!({"until": 1_700_000_000_000u64}))[0].until_ms,
            1_700_000_000_000
        );
    }

    fn held(names: &[&str]) -> Vec<Held> {
        parse(
            &Value::Array(names.iter().map(|n| row(n, json!({}))).collect()),
            NOW,
        )
    }

    #[test]
    fn only_the_words_the_line_has_are_drawn_by_the_exact_word_or_without_a_trailing_zero() {
        let h = held(&["catJAM", "Kappa", "Other"]);
        let names = |t: &str| {
            used(&h, t, 0, true)
                .into_iter()
                .map(|e| e.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("hi catJAM"), ["catJAM"]);
        assert_eq!(names("hi CATJAM and kappa"), ["catJAM", "Kappa"]);
        assert_eq!(names("catJAM0 overlay"), ["catJAM"]);
        assert!(names("catJAMs and notKappa").is_empty());
        assert!(names("").is_empty());
    }

    #[test]
    fn an_emote_got_after_the_line_or_dropped_before_it_is_not_drawn() {
        let rows = json!([
            row("New", json!({"added_at": 1_700_000_600_000u64})),
            row("Old", json!({"until": 1_700_000_000_000u64})),
        ]);
        let h = parse(&rows, NOW);
        let at = |ms: u64| {
            used(&h, "New Old", ms, true)
                .into_iter()
                .map(|e| e.name)
                .collect::<Vec<_>>()
        };
        // said well before they got New: only Old
        assert_eq!(at(1_699_999_000_000), ["Old"]);
        // said in between (inside the skew pad of both ends): both
        assert_eq!(at(1_700_000_550_000), ["New"]);
        assert_eq!(at(1_700_000_000_000), ["Old"]);
        // said long after Old was last used: only New
        assert_eq!(at(1_700_001_000_000), ["New"]);
        // no time on the line: no gate
        assert_eq!(at(0), ["New", "Old"]);
    }

    #[test]
    fn a_7tv_emote_is_a_word_when_personal_emotes_are_off() {
        let rows = json!([
            {"custom_name": "Seven", "url": "https://cdn.7tv.app/emote/1/4x.webp"},
            row("Mine", json!({})),
        ]);
        let h = parse(&rows, NOW);
        let n = |p| used(&h, "Seven Mine", 0, p).len();
        assert_eq!((n(true), n(false)), (2, 1));
    }

    #[test]
    fn a_name_a_read_lacks_is_tombstoned_and_a_re_add_clears_it_keeping_the_earliest_start() {
        let mine = |extra: Value| parse(&json!([row("cards", extra)]), NOW);
        let old = mine(json!({"added_at": 1_000_000u64}));
        // the next read lacks it: kept, closed at our clock; said before draws, said after does not
        let gone = merge(&old, Vec::new(), 5_000_000);
        assert_eq!(gone.len(), 1);
        assert_eq!(used(&gone, "cards", 2_000_000, true).len(), 1);
        assert_eq!(used(&gone, "cards", 5_000_000, true).len(), 0);
        // read again and still lacking: the first tombstone stands, the clock does not move
        let again = merge(&gone, Vec::new(), 9_000_000);
        assert_eq!(again[0].removed_ms, 5_000_000);
        // a name with no known start was never confirmed theirs: nothing to keep it for
        assert!(merge(&mine(json!({})), Vec::new(), 5_000_000).is_empty());
        // added back the same picture later: theirs again, and the lines it drew on are still covered
        let back = merge(&gone, mine(json!({"added_at": 7_000_000u64})), 8_000_000);
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].added_ms, back[0].removed_ms), (1_000_000, 0));
        assert_eq!(used(&back, "cards", 9_000_000, true).len(), 1);
    }

    #[test]
    fn tombstones_stay_inside_the_set_bound_and_the_oldest_go_first() {
        let old: Vec<Held> = (0..MAX_SET)
            .map(|i| {
                let mut h = held(&[&format!("e{i}")]).remove(0);
                h.added_ms = 1;
                h.removed_ms = 10 + i as u64;
                h
            })
            .collect();
        let merged = merge(&old, held(&["fresh"]), NOW);
        assert_eq!(merged.len(), MAX_SET);
        assert!(merged.iter().any(|h| h.emote.name == "fresh"));
        assert!(
            !merged.iter().any(|h| h.emote.name == "e0"),
            "the oldest tombstone went"
        );
        assert!(merged.iter().any(|h| h.emote.name == "e5"));
    }
}
