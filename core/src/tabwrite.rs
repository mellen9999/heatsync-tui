//! writing the account's saved tab list back (`PUT /api/cli/multichat {channels, rev}`). the list is the one the
//! site, the extension and the desktop app keep: every entry of it goes back as it came, so what another app
//! stored (a send choice, a feed this app cannot open) is never lost; a tab opened here adds one new entry, a tab
//! closed here takes away the entries that are exactly that tab, and nothing else changes.
//!
//! `legsOff` is the chats a person took out of a tab on purpose (twitch, kick, youtube); nothing automatic puts one
//! back. it is read as the entry holds it (a word this app does not know is kept), carried over an entry that
//! arrives without the key (an older app's: "did not look", not "none"), changed by the edit that takes a chat out
//! or names it again, and written on every entry sent, `[]` when none.

use crate::proto::tab_of;
use crate::Platform;
use serde_json::{json, Map, Value};

pub type Raw = Map<String, Value>;
/// one tab: its channels in order, the first leading.
pub type Tab = Vec<(Platform, String)>;

/// the server's limit on a list.
pub const MAX: usize = 50;

const OFF: &str = "legsOff";
const PLATFORMS: [Platform; 3] = [Platform::Twitch, Platform::Kick, Platform::Youtube];

/// an entry's cleared chats: the three platform words in twitch, kick, youtube order, then any other word it holds
/// (kept, never read). a missing or malformed key is none.
pub fn legs_off(e: &Raw) -> Vec<String> {
    let held: Vec<&str> = e
        .get(OFF)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    order(held.into_iter().map(str::to_string).collect())
}

fn order(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = PLATFORMS
        .iter()
        .map(|p| p.id())
        .filter(|id| words.iter().any(|w| w == id))
        .map(str::to_string)
        .collect();
    for w in words {
        if !PLATFORMS.iter().any(|p| p.id() == w) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// the platforms an entry cleared (the words this app knows).
pub fn off_platforms(e: &Raw) -> Vec<Platform> {
    legs_off(e)
        .iter()
        .filter_map(|w| Platform::from_id(w))
        .collect()
}

fn put_off(e: &mut Raw, off: Vec<String>) {
    e.insert(
        OFF.into(),
        Value::Array(off.into_iter().map(Value::String).collect()),
    );
}

/// the entry as a writer sends it: the key always there, an array, in order.
pub fn normalize(e: &mut Raw) {
    let off = legs_off(e);
    put_off(e, off);
}

/// a list that arrived: an entry without the key is an older app's, so it keeps what the entry of the same id in
/// `old` holds. an entry that has the key (`[]` included) is taken as written.
pub fn carry_off(mut list: Vec<Raw>, old: &[Raw]) -> Vec<Raw> {
    for e in list.iter_mut().filter(|e| !e.contains_key(OFF)) {
        let id = e.get("id").and_then(Value::as_str);
        if let Some(o) = old
            .iter()
            .find(|o| id.is_some() && o.get("id").and_then(Value::as_str) == id)
        {
            let off = legs_off(o);
            if !off.is_empty() {
                put_off(e, off);
            }
        }
    }
    list
}

fn platforms_of(tab: &[(Platform, String)]) -> Vec<Platform> {
    PLATFORMS
        .into_iter()
        .filter(|p| tab.iter().any(|(q, _)| q == p))
        .collect()
}

/// the `legsOff` of the entry that is `to` after an edit of `from` (None = `to` is a new tab): what `from`'s
/// entry held, plus the platforms `from` had and `to` has not (taken out), minus the platforms `to` has (named
/// again). a platform `to` never had and `from` never had stays as it was.
pub fn off_after(
    list: &[Raw],
    from: Option<&[(Platform, String)]>,
    to: &[(Platform, String)],
) -> Vec<String> {
    let Some(from) = from else { return Vec::new() };
    let mut off = list
        .iter()
        .find(|e| tab_of(e).is_some_and(|t| same(&t, from)))
        .map(legs_off)
        .unwrap_or_default();
    let (before, after) = (platforms_of(from), platforms_of(to));
    off.retain(|w| !Platform::from_id(w).is_some_and(|p| after.contains(&p)));
    for p in before.into_iter().filter(|p| !after.contains(p)) {
        off.push(p.id().to_string());
    }
    order(off)
}

/// a channel as two tabs compare it: youtube handles lose their `@`, everything ignores case.
fn key(p: Platform, v: &str) -> (Platform, String) {
    (p, v.trim_start_matches('@').to_lowercase())
}

/// two tabs hold the same channels (order does not matter).
pub fn same(a: &[(Platform, String)], b: &[(Platform, String)]) -> bool {
    let norm = |t: &[(Platform, String)]| {
        let mut k: Vec<_> = t.iter().map(|(p, v)| key(*p, v)).collect();
        k.sort_by(|x, y| (x.0.id(), &x.1).cmp(&(y.0.id(), &y.1)));
        k.dedup();
        k
    };
    norm(a) == norm(b)
}

/// two tabs hold a channel in common (an edit of a tab, not a different tab).
pub fn shares(a: &[(Platform, String)], b: &[(Platform, String)]) -> bool {
    a.iter()
        .any(|(p, v)| b.iter().any(|(q, w)| key(*p, v) == key(*q, w)))
}

/// the tabs a list makes, in its order (an entry this app cannot open makes none).
pub fn tabs(list: &[Raw]) -> Vec<Tab> {
    list.iter().filter_map(tab_of).collect()
}

/// the list with every entry that is exactly `tab` taken out.
pub fn without(list: &[Raw], tab: &[(Platform, String)]) -> Vec<Raw> {
    list.iter()
        .filter(|e| !tab_of(e).is_some_and(|t| same(&t, tab)))
        .cloned()
        .collect()
}

/// a new entry for `tab` in the shape the site's add form writes: the first twitch, kick and youtube channel
/// in their own keys, the rest in `more`, a kick channel marked as asked for. its id is its first channel's
/// name, made unique among `ids`.
fn fresh(tab: &[(Platform, String)], ids: &[String], now_ms: i64, off: Vec<String>) -> Raw {
    let first = |p: Platform| tab.iter().find(|(q, _)| *q == p).map(|(_, v)| v.as_str());
    let wire = |p: Platform, v: &str| {
        if p == Platform::Youtube {
            v.trim_start_matches('@').to_string()
        } else {
            v.to_string()
        }
    };
    let mut more = Vec::new();
    let mut used: Vec<Platform> = Vec::new();
    for (p, v) in tab {
        if used.contains(p) {
            more.push(json!({ p.id(): wire(*p, v) }));
        } else {
            used.push(*p);
        }
    }
    let base = match (first(Platform::Twitch), first(Platform::Kick)) {
        (Some(t), _) => t.to_string(),
        (None, Some(k)) => k.to_string(),
        _ => format!("yt-{now_ms}"),
    };
    let id = (0..)
        .map(|n| {
            if n == 0 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|c| !ids.contains(c))
        .unwrap_or(base);
    let mut e = Raw::new();
    e.insert("id".into(), id.into());
    for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
        e.insert(
            p.id().into(),
            first(p).map(|v| wire(p, v)).unwrap_or_default().into(),
        );
    }
    if first(Platform::Kick).is_some() {
        e.insert("kickExplicit".into(), true.into());
    }
    if !more.is_empty() {
        e.insert("more".into(), Value::Array(more));
    }
    put_off(&mut e, off);
    e
}

/// the list with `tab` added as a new entry (its `legsOff` is `off`), unless an entry already is that tab or the
/// list is full.
pub fn with(list: &[Raw], tab: &[(Platform, String)], now_ms: i64, off: Vec<String>) -> Vec<Raw> {
    let mut out = list.to_vec();
    if tab.is_empty()
        || out.len() >= MAX
        || out.iter().any(|e| tab_of(e).is_some_and(|t| same(&t, tab)))
    {
        return out;
    }
    let ids: Vec<String> = out
        .iter()
        .filter_map(|e| e.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    out.push(fresh(tab, &ids, now_ms, off));
    out
}

/// the request body: the list, and the revision it was built on (a write on a stale revision is refused, so
/// two apps do not undo each other; none sent when none was ever read).
pub fn body(list: &[Raw], rev: Option<f64>) -> Value {
    let mut b = json!({ "channels": list });
    if let Some(r) = rev.filter(|r| r.is_finite() && *r >= 0.0) {
        b["rev"] = json!(r as u64);
    }
    b
}

/// what the server answered a write.
#[derive(Debug, PartialEq)]
pub enum Put {
    /// stored: the list as the server keeps it, and its new revision.
    Saved(Vec<Raw>, Option<f64>),
    /// another app saved first: the list the server holds now, and its revision. nothing of ours was kept.
    Conflict(Vec<Raw>, Option<f64>),
}

fn answer(v: &Value) -> (Vec<Raw>, Option<f64>) {
    (
        crate::proto::tab_entries(v),
        v.get("rev")
            .and_then(Value::as_f64)
            .filter(|r| r.is_finite()),
    )
}

/// a 200 answer.
pub fn saved(v: &Value) -> Put {
    let (l, r) = answer(v);
    Put::Saved(l, r)
}

/// a 409 answer that says the revision was stale (`error_code: rev_conflict`); any other 409 is not one.
pub fn conflict(v: &Value) -> Option<Put> {
    (v.get("error_code").and_then(Value::as_str) == Some("rev_conflict")).then(|| {
        let (l, r) = answer(v);
        Put::Conflict(l, r)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(v: Value) -> Raw {
        v.as_object().unwrap().clone()
    }

    fn t(parts: &[(Platform, &str)]) -> Tab {
        parts.iter().map(|(p, n)| (*p, n.to_string())).collect()
    }

    #[test]
    fn two_tabs_are_the_same_when_they_hold_the_same_channels() {
        assert!(same(
            &t(&[(Platform::Twitch, "X_7"), (Platform::Kick, "x_7")]),
            &t(&[(Platform::Kick, "x_7"), (Platform::Twitch, "x_7")]),
        ));
        assert!(same(
            &t(&[(Platform::Youtube, "@Some")]),
            &t(&[(Platform::Youtube, "some")]),
        ));
        assert!(!same(
            &t(&[(Platform::Twitch, "x_7")]),
            &t(&[(Platform::Kick, "x_7")]),
        ));
    }

    #[test]
    fn a_new_tab_is_one_new_entry_and_every_other_entry_goes_back_untouched() {
        let list = vec![
            raw(
                json!({"id": "x_7", "twitch": "x_7", "kick": "", "youtube": "",
                "sendTargets": {"twitch": true}, "theirs": [1, 2]}),
            ),
            raw(json!({"id": "x", "youtube": "{not a channel}"})),
        ];
        let out = with(
            &list,
            &t(&[
                (Platform::Kick, "ex_p5"),
                (Platform::Twitch, "ex_p5"),
                (Platform::Twitch, "p_strm_1"),
            ]),
            9,
            Vec::new(),
        );
        assert_eq!(out.len(), 3);
        assert_eq!(out[..2], list[..], "what was there is as it was");
        let n = &out[2];
        assert_eq!(n["id"], "ex_p5");
        assert_eq!(
            (n["twitch"].as_str(), n["kick"].as_str()),
            (Some("ex_p5"), Some("ex_p5"))
        );
        assert_eq!(n["youtube"], "");
        assert_eq!(n["kickExplicit"], true);
        assert_eq!(n["more"], json!([{"twitch": "p_strm_1"}]));
        // the entry reads back as the tab
        assert!(same(
            &tab_of(n).unwrap(),
            &t(&[
                (Platform::Kick, "ex_p5"),
                (Platform::Twitch, "ex_p5"),
                (Platform::Twitch, "p_strm_1")
            ])
        ));
    }

    #[test]
    fn legs_off_is_read_in_order_with_unknown_words_kept_and_a_bad_key_is_none() {
        let e = raw(json!({"id": "a", "legsOff": ["youtube", "tiktok", "kick", 7, "kick"]}));
        assert_eq!(legs_off(&e), ["kick", "youtube", "tiktok"]);
        assert_eq!(off_platforms(&e), [Platform::Kick, Platform::Youtube]);
        assert!(legs_off(&raw(json!({"id": "a", "legsOff": "kick"}))).is_empty());
        let mut n = raw(json!({"id": "a", "legsOff": "kick"}));
        normalize(&mut n);
        assert_eq!(n["legsOff"], json!([]), "always an array");
    }

    #[test]
    fn an_entry_that_arrives_without_the_key_keeps_the_one_we_held() {
        let old = vec![raw(json!({"id": "a", "legsOff": ["kick"]}))];
        let got = carry_off(
            vec![
                raw(json!({"id": "a", "twitch": "a"})),
                raw(json!({"id": "b", "twitch": "b"})),
            ],
            &old,
        );
        assert_eq!(got[0]["legsOff"], json!(["kick"]));
        assert!(got[1].get("legsOff").is_none());
        let written = carry_off(vec![raw(json!({"id": "a", "legsOff": []}))], &old);
        assert_eq!(
            written[0]["legsOff"],
            json!([]),
            "`[]` is written, not missing"
        );
    }

    #[test]
    fn an_edit_takes_a_chat_out_or_puts_it_back() {
        let list = vec![raw(
            json!({"id": "a", "twitch": "a", "kick": "a", "youtube": "", "legsOff": ["tiktok"]}),
        )];
        let both = t(&[(Platform::Twitch, "a"), (Platform::Kick, "a")]);
        let twitch = t(&[(Platform::Twitch, "a")]);
        assert_eq!(off_after(&list, Some(&both), &twitch), ["kick", "tiktok"]);
        assert_eq!(off_after(&list, None, &twitch), Vec::<String>::new());
        let off = vec![raw(
            json!({"id": "a", "twitch": "a", "legsOff": ["kick", "youtube"]}),
        )];
        assert_eq!(
            off_after(&off, Some(&twitch), &both),
            ["youtube"],
            "kick named again"
        );
        assert!(shares(&both, &twitch));
        assert!(!shares(&both, &t(&[(Platform::Youtube, "a")])));
    }

    #[test]
    fn a_new_entry_is_written_with_the_key() {
        let out = with(&[], &t(&[(Platform::Twitch, "a")]), 1, vec!["kick".into()]);
        assert_eq!(out[0]["legsOff"], json!(["kick"]));
        let out = with(&[], &t(&[(Platform::Twitch, "a")]), 1, Vec::new());
        assert_eq!(out[0]["legsOff"], json!([]));
    }

    #[test]
    fn a_tab_the_list_already_has_adds_nothing_and_an_id_is_never_taken_twice() {
        let list = vec![raw(json!({"id": "x_7", "twitch": "x_7"}))];
        assert_eq!(
            with(&list, &t(&[(Platform::Twitch, "X_7")]), 1, Vec::new()),
            list
        );
        let out = with(&list, &t(&[(Platform::Kick, "x_7")]), 1, Vec::new());
        assert_eq!(out[1]["id"], "x_7-1");
        let yt = with(&[], &t(&[(Platform::Youtube, "@Some")]), 77, Vec::new());
        assert_eq!(yt[0]["id"], "yt-77");
        assert_eq!(
            yt[0]["youtube"], "Some",
            "the bare handle, as the site stores it"
        );
        assert_eq!(with(&list, &[], 1, Vec::new()), list);
    }

    #[test]
    fn a_full_list_takes_no_more() {
        let list: Vec<Raw> = (0..MAX)
            .map(|i| raw(json!({"id": format!("c{i}"), "twitch": format!("c{i}")})))
            .collect();
        assert_eq!(
            with(&list, &t(&[(Platform::Twitch, "new")]), 1, Vec::new()).len(),
            MAX
        );
    }

    #[test]
    fn a_closed_tab_takes_only_its_own_entries_out() {
        let list = vec![
            raw(json!({"id": "a", "twitch": "a", "kick": "a"})),
            raw(json!({"id": "b", "twitch": "a"})),
            raw(json!({"id": "c", "twitch": "c", "extra": 1})),
            raw(json!({"id": "d", "youtube": "{not a channel}"})),
        ];
        let out = without(&list, &t(&[(Platform::Twitch, "a")]));
        assert_eq!(
            out.iter()
                .map(|e| e["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["a", "c", "d"],
            "only the entry that is exactly that tab; an entry this app cannot read stays"
        );
    }

    #[test]
    fn the_body_carries_the_revision_it_was_built_on_only_when_there_is_one() {
        let list = vec![raw(json!({"id": "a", "twitch": "a"}))];
        assert_eq!(body(&list, Some(7.0))["rev"], 7);
        assert!(body(&list, None).get("rev").is_none());
        assert!(body(&list, Some(f64::NAN)).get("rev").is_none());
        assert_eq!(body(&list, None)["channels"][0]["id"], "a");
    }

    #[test]
    fn the_answers_are_read_the_way_the_route_spells_them() {
        let ok = json!({"channels": [{"id": "a", "twitch": "a"}], "rev": 4});
        assert_eq!(
            saved(&ok),
            Put::Saved(vec![raw(json!({"id": "a", "twitch": "a"}))], Some(4.0))
        );
        let c = json!({"error_code": "rev_conflict", "channels": [], "rev": 9});
        assert_eq!(conflict(&c), Some(Put::Conflict(vec![], Some(9.0))));
        assert_eq!(conflict(&json!({"error_code": "other"})), None);
    }
}
