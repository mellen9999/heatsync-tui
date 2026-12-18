//! `/people <words>`: heatsync profiles whose name has the words (the site's search › profiles), in the
//! `o` picker: typing narrows, enter opens the profile's page. who is live says so, with the viewers.
//! the ask runs off-thread; the demo answers from its fixed list and never touches the network.

use heatsync_core::i18n::tr;
use heatsync_core::Platform;
use serde_json::Value;

use crate::app::App;
use crate::picker::{self, Ask, Entry, Fetched, Section};

/// the most profiles one search lists, and the longest search sent.
const LIMIT: u32 = 30;
const MAX: usize = 100;

/// `/people <words>`.
pub(crate) fn run(app: &mut App, words: &str) {
    let q = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if q.is_empty() || q.chars().count() > MAX {
        app.status = Some(tr("slash.usage_people").into());
        return;
    }
    crate::livecat::open(app, Ask::People(q));
}

/// one profile row: its name, the platform it came from, and live with its viewers when it is.
fn entry_of(v: &Value) -> Option<Entry> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let name = text("username");
    if name.is_empty() || name.len() > 100 {
        return None;
    }
    let platform = match text("platform") {
        "kick" => Platform::Kick,
        "youtube" => Platform::Youtube,
        _ => Platform::Twitch,
    };
    let live = |p: &str| v["live_status"][p].as_bool().unwrap_or(false);
    let viewers = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let on = live("twitch") || live("kick") || live("youtube");
    let shown = match text("displayName") {
        "" => name,
        d => d,
    };
    let one_line = |t: &str| {
        heatsync_core::sanitize::clean(&t.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    Some(Entry {
        section: Section::Top,
        platform,
        name: name.to_string(),
        display: one_line(shown),
        viewers: on.then(|| viewers("twitch_viewer_count") + viewers("kick_viewer_count")),
        info: if on {
            tr("picker.live").into()
        } else {
            String::new()
        },
        also: Vec::new(),
    })
}

/// the profiles' rows off a search answer; no `results` list is a failed ask.
fn rows(v: &Value) -> Option<Vec<Entry>> {
    Some(
        v.get("results")?
            .as_array()?
            .iter()
            .filter_map(entry_of)
            .collect(),
    )
}

/// blocking — run it on a thread.
pub(crate) fn fetch(q: &str) -> Fetched {
    let ask = Ask::People(q.to_string());
    match crate::http::profile_search(q, LIMIT)
        .as_ref()
        .and_then(rows)
    {
        Some(entries) => Fetched {
            ask,
            entries,
            ..Default::default()
        },
        None => Fetched {
            ask,
            error: Some(tr("profiles.failed").into()),
            ..Default::default()
        },
    }
}

/// the demo's answer: the names of its fixed live list that hold the words.
pub(crate) fn demo(q: &str) -> Fetched {
    let entries = picker::demo()
        .entries
        .into_iter()
        .filter(|e| e.name.contains(&q.to_lowercase()))
        .map(|e| Entry {
            section: Section::Top,
            ..e
        })
        .collect();
    Fetched {
        ask: Ask::People(q.to_string()),
        entries,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn a_search_answer_lists_names_and_who_is_live() {
        // the fields heatsync.org answered with on 12-18 (names made up)
        let v = serde_json::json!({"results": [
            {"username": "ann", "displayName": "Ann  B", "platform": "kick",
             "live_status": {"twitch": false, "kick": true, "youtube": false},
             "twitch_viewer_count": 0, "kick_viewer_count": 120},
            {"username": "bo", "displayName": null, "platform": "youtube",
             "live_status": {"twitch": false, "kick": false, "youtube": false}},
            {"username": "", "platform": "twitch"},
        ]});
        let r = rows(&v).unwrap();
        assert_eq!(r.len(), 2, "a row with no name is left out");
        assert_eq!(
            (r[0].platform, r[0].display.as_str(), r[0].viewers),
            (Platform::Kick, "Ann B", Some(120))
        );
        assert_eq!((r[1].display.as_str(), r[1].viewers), ("bo", None));
        assert!(rows(&serde_json::json!({"error": "Search failed"})).is_none());
    }

    #[test]
    fn enter_opens_the_profile_page_and_a_blank_search_is_refused() {
        let mut a = app();
        run(&mut a, "  ");
        assert!(a.picker.is_none());
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_people")));
        run(&mut a, "mock");
        crate::input::drain_picker(&mut a);
        let p = a.picker.as_ref().unwrap();
        assert_eq!(p.ask, Ask::People("mock".into()));
        assert!(p.visible().len() >= 2, "the demo's mock names");
        let screen: String = p.lines(80, 12).iter().map(|l| l.to_string()).collect();
        assert!(screen.contains("people: mock"), "{screen}");
        let first = p.visible()[0].name.clone();
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.picker.is_none());
        assert_eq!(
            crate::openurl::opened().last().cloned(),
            Some(format!("https://heatsync.org/profile/{first}"))
        );
    }

    #[test]
    fn nobody_by_that_name_says_so() {
        let mut a = app();
        run(&mut a, "zzzz");
        crate::input::drain_picker(&mut a);
        let screen: String = a
            .picker
            .as_ref()
            .unwrap()
            .lines(80, 8)
            .iter()
            .map(|l| l.to_string())
            .collect();
        assert!(screen.contains(tr("profiles.none")), "{screen}");
    }
}
