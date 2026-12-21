//! `/gif [words]`: heatsync's gif library (the site's gifs tab) in the `o` picker. no words lists the
//! busiest, words list what they find; typing narrows what came, enter puts the picked gif's link in the
//! message box and enter again sends it, the way the site's picker fills its box. nothing needs a login.
//! the ask runs off-thread; the demo answers from a fixed list and never touches the network.

use heatsync_core::gif;
use heatsync_core::i18n::tr;
use heatsync_core::Platform;
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::app::{App, InputMode};
use crate::picker::{Ask, Entry, Fetched, Section};
use crate::{palette, picker};

/// the most gifs one page lists, and the longest search sent (the site's own page and cap).
const PAGE: usize = 24;
const MAX_QUERY: usize = 64;
const MAX_LABEL: usize = 80;

/// `/gif [words]`.
pub(crate) fn run(app: &mut App, words: &str) {
    crate::livecat::open(app, Ask::Gifs(clean(words)));
}

/// the words as one plain line, bounded: control characters out, runs of space one, at most 64 characters.
pub(crate) fn clean(words: &str) -> String {
    let plain = heatsync_core::sanitize::clean(words);
    let one: Vec<&str> = plain.split_whitespace().collect();
    one.join(" ")
        .chars()
        .take(MAX_QUERY)
        .collect::<String>()
        .trim()
        .to_string()
}

/// one gif row: its label is what the row says, its link rides in `also` where the filter never looks.
/// a link that is not https on a giphy or tenor picture is no row (the line rule for gifs, `core::gif`).
fn entry_of(v: &Value) -> Option<Entry> {
    let url = gif::one(v.get("url")?.as_str()?, "gif")?.url;
    let words =
        heatsync_core::sanitize::clean(v.get("label").and_then(Value::as_str).unwrap_or(""));
    let label: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let label: String = label.chars().take(MAX_LABEL).collect();
    let label = if label.is_empty() {
        "gif".to_string()
    } else {
        label
    };
    Some(Entry {
        section: Section::Top,
        platform: Platform::Twitch,
        name: label.clone(),
        display: label,
        viewers: None,
        info: String::new(),
        also: vec![url],
    })
}

/// the gifs off a library answer; no `gifs` list is a failed ask. one row per link, at most a page.
fn rows(v: &Value) -> Option<Vec<Entry>> {
    let mut out: Vec<Entry> = Vec::new();
    for e in v.get("gifs")?.as_array()?.iter().filter_map(entry_of) {
        if out.len() == PAGE {
            break;
        }
        if out.iter().all(|o| o.also != e.also) {
            out.push(e);
        }
    }
    Some(out)
}

/// blocking — run it on a thread.
pub(crate) fn fetch(q: &str) -> Fetched {
    let ask = Ask::Gifs(q.to_string());
    match crate::http::gif_search(q, PAGE as u32)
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
            error: Some(tr("gifs.failed").into()),
            ..Default::default()
        },
    }
}

/// the demo's answer: a fixed few (made-up links), the ones whose label holds the words.
pub(crate) fn demo(q: &str) -> Fetched {
    let q = q.to_lowercase();
    let entries = [
        ("mock dance", "mockdance"),
        ("mock cat typing", "mockcat"),
        ("mock clap", "mockclap"),
    ]
    .into_iter()
    .filter(|(label, _)| label.contains(&q))
    .filter_map(|(label, id)| {
        entry_of(&serde_json::json!({
            "url": format!("https://media.giphy.com/media/{id}/giphy.gif"),
            "label": label,
        }))
    })
    .collect();
    Fetched {
        ask: Ask::Gifs(q),
        entries,
        ..Default::default()
    }
}

/// a gif row: the label, the cursor's row reversed.
pub(crate) fn row(e: &Entry, w: usize, selected: bool) -> Line<'static> {
    let text = format!(" {}", picker::clip(&e.display, w.saturating_sub(1)));
    if selected {
        let pad = w.saturating_sub(unicode_width::UnicodeWidthStr::width(text.as_str()));
        return Line::from(Span::styled(
            format!("{text}{}", " ".repeat(pad)),
            palette::SEL,
        ));
    }
    Line::from(Span::styled(text, palette::TEXT))
}

/// the picked gif's link goes on the end of what is in the box, and the box opens to go on typing.
pub(crate) fn put(app: &mut App, url: &str) {
    let cur = app.line.text();
    let gap = if cur.is_empty() || cur.ends_with(' ') {
        ""
    } else {
        " "
    };
    let n = cur.chars().count();
    app.line.replace_range(n, n, &format!("{gap}{url}"));
    app.mode = InputMode::Insert;
    app.line.focus();
    app.status = Some(tr("gifs.put").into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use serde_json::json;

    fn answer() -> Value {
        // the fields /api/gifs/search answers with (links made up)
        json!({"gifs": [
            {"id": "a1", "url": "https://media4.giphy.com/media/abc/giphy.gif?cid=x",
             "preview": "https://media4.giphy.com/media/abc/giphy_s.gif",
             "animated": "https://media4.giphy.com/media/abc/giphy.gif", "label": "  Cat  Typing\u{7} GIF ", "uses": 3},
            {"id": "a2", "url": "https://media.tenor.com/zzz/jam.gif", "label": ""},
            {"id": "a3", "url": "https://evil.example/x.gif", "label": "not a gif host"},
            {"id": "a4", "url": "http://media.giphy.com/media/abc/giphy.gif", "label": "not https"},
            {"id": "a5", "url": "https://media4.giphy.com/media/abc/giphy.gif?other=1", "label": "same picture again"},
            {"id": "a6", "label": "no link"},
        ], "library": {"state": "ready", "indexed": 10}})
    }

    #[test]
    fn an_answer_lists_labelled_gifs_on_gif_hosts_once() {
        let r = rows(&answer()).unwrap();
        assert_eq!(
            r.len(),
            2,
            "foreign hosts, plain http, a repeat and a row with no link are left out"
        );
        assert_eq!(r[0].display, "Cat Typing GIF");
        assert_eq!(
            r[0].also,
            vec!["https://media4.giphy.com/media/abc/giphy.gif"],
            "the query string is tracking and goes"
        );
        assert_eq!(r[1].display, "gif", "no label still says what it is");
        assert!(rows(&json!({"error": "gif library unavailable"})).is_none());
        assert_eq!(
            rows(&json!({"gifs": []})).unwrap().len(),
            0,
            "an empty library is an answer"
        );
    }

    #[test]
    fn a_hostile_answer_is_bounded() {
        let many: Vec<Value> = (0..200)
            .map(|i| json!({"url": format!("https://media.giphy.com/media/{i}/g.gif"), "label": "x".repeat(500)}))
            .collect();
        let r = rows(&json!({"gifs": many})).unwrap();
        assert_eq!(r.len(), PAGE);
        assert!(r.iter().all(|e| e.display.chars().count() <= MAX_LABEL));
        assert!(rows(&json!({"gifs": "no"})).is_none());
    }

    #[test]
    fn the_words_are_one_bounded_plain_line() {
        assert_eq!(clean("  cat \t jam \u{1b}[31m "), "cat jam [31m");
        assert_eq!(clean(&"a".repeat(200)).chars().count(), MAX_QUERY);
        assert_eq!(clean("   "), "");
    }

    fn screen(a: &App) -> String {
        a.picker
            .as_ref()
            .unwrap()
            .lines(80, 12)
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn enter_puts_the_link_in_the_box_and_a_draft_stays() {
        let mut a = app();
        run(&mut a, " mock ");
        crate::input::drain_picker(&mut a);
        let p = a.picker.as_ref().unwrap();
        assert_eq!(p.ask, Ask::Gifs("mock".into()));
        assert!(screen(&a).contains("gifs: mock"), "{}", screen(&a));
        let url = p.visible()[0].also[0].clone();
        a.line.replace_range(0, 0, "look at this");
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.picker.is_none());
        assert_eq!(a.mode, InputMode::Insert);
        assert_eq!(a.line.text(), format!("look at this {url}"));
        assert_eq!(a.status.as_deref(), Some(tr("gifs.put")));
    }

    #[test]
    fn no_words_lists_the_busiest_and_a_miss_says_so() {
        let mut a = app();
        run(&mut a, "");
        crate::input::drain_picker(&mut a);
        assert!(screen(&a).contains(tr("gifs.top")), "{}", screen(&a));
        run(&mut a, "zzzzqqqq");
        crate::input::drain_picker(&mut a);
        assert!(screen(&a).contains(tr("gifs.none")), "{}", screen(&a));
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.picker.is_some(), "enter on nothing does nothing");
    }

    #[test]
    fn the_slash_command_opens_it_and_a_row_is_one_line_the_cursor_reversed() {
        let mut a = app();
        a.mode = InputMode::Insert;
        a.line.replace_range(0, 0, "/gif mock");
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        crate::input::drain_picker(&mut a);
        assert_eq!(a.picker.as_ref().unwrap().ask, Ask::Gifs("mock".into()));
        let e = a.picker.as_ref().unwrap().visible()[0].clone();
        let sel = row(&e, 30, true);
        assert_eq!(sel.width(), 30, "the cursor row fills the line");
        assert!(sel.to_string().contains(&e.display));
        assert!(
            row(&e, 8, false).width() <= 8,
            "a narrow console clips, never wraps"
        );
    }
}
