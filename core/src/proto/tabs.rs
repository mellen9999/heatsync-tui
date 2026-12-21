//! the account's saved tab list (`multichat:config {channels, rev}`, `multichat:none`): the list the site and the
//! other apps keep. every frame is hostile: a list that is not a list is dropped whole, an entry the site's own check
//! refuses is dropped, counts and sizes are bounded, and what survives is only the channels it names, checked by the
//! one rule every app reads a tab's legs by (`tablegs`).

use super::Event;
use crate::tablegs::{self, Entry};
use crate::Platform;
use serde_json::{Map, Value};

/// the server refuses a longer list (`handleMultichatSync`)
const MAX_CHANNELS: usize = 50;
/// an id is a channel name or `yt-<ms>`
const MAX_ID: usize = 64;
/// the whole entry: a few dozen bytes plus whatever another app adds
const MAX_ENTRY: usize = 2048;

/// the entries of a saved list that pass the site's own check, as they came (an entry this app cannot open
/// rides along: it goes back untouched when the list is written), at most the server's 50.
pub fn entries(v: &Value) -> Vec<Map<String, Value>> {
    v.get("channels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter(|o| sound(o))
        .take(MAX_CHANNELS)
        .cloned()
        .collect()
}

/// the tab one entry makes: its channels in order (none = an entry this app cannot open).
pub fn tab_of(o: &Map<String, Value>) -> Option<Vec<(Platform, String)>> {
    sound(o).then(|| tab(o)).flatten()
}

/// `multichat:config`: the tabs the list holds, each as its channels in the order the tab has them. an entry with
/// no channel this app can open is left out. `None` when the frame carries no list.
pub(super) fn config_event(v: &Value) -> Event {
    let Some(list) = v.get("channels").and_then(Value::as_array) else {
        return Event::Ignore;
    };
    let tabs = list
        .iter()
        .filter_map(Value::as_object)
        .filter(|o| sound(o))
        .take(MAX_CHANNELS)
        .filter_map(tab)
        .collect();
    Event::Tabs {
        tabs,
        raw: entries(v),
        rev: v
            .get("rev")
            .and_then(Value::as_f64)
            .filter(|r| r.is_finite()),
    }
}

fn text<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    match o.get(k) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()).filter(|s| !s.is_empty()),
        // a leg that is not text makes the entry unreadable (`sound` has refused it before this)
        Some(_) => None,
    }
}

/// the entry's own shape: a short plain id, a bounded size, and every channel it names is text
fn sound(o: &Map<String, Value>) -> bool {
    let id_ok = o
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|i| (1..=MAX_ID).contains(&i.len()) && !i.contains(char::is_control));
    id_ok
        && serde_json::to_string(o).is_ok_and(|s| s.len() <= MAX_ENTRY)
        && ["twitch", "kick", "youtube"]
            .iter()
            .all(|k| matches!(o.get(*k), None | Some(Value::Null | Value::String(_))))
}

/// one entry's channels: the primaries (twitch, kick, youtube) then the extras (`more`: objects with one
/// platform key each), through the tab rule: its caps, its shapes, no repeats
fn tab(o: &Map<String, Value>) -> Option<Vec<(Platform, String)>> {
    let more: Vec<(Platform, String)> = o
        .get("more")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_object)
                .filter_map(|m| {
                    [Platform::Twitch, Platform::Kick, Platform::Youtube]
                        .into_iter()
                        .find_map(|p| {
                            m.get(p.id())
                                .and_then(Value::as_str)
                                .map(|v| (p, v.to_string()))
                        })
                })
                .take(tablegs::MAX_LEGS)
                .collect()
        })
        .unwrap_or_default();
    let (legs, _) = tablegs::legs(&Entry {
        primary: [text(o, "twitch"), text(o, "kick"), text(o, "youtube")],
        more: &more,
    });
    let tab: Vec<(Platform, String)> = legs
        .into_iter()
        .map(|l| {
            let v = if l.platform == Platform::Youtube {
                // the account keeps a handle as a bare name: it is a handle, never a video id
                crate::ytname::account_name(&l.value)
            } else {
                l.value.to_ascii_lowercase()
            };
            (l.platform, v)
        })
        .collect();
    (!tab.is_empty()).then_some(tab)
}
