//! `/category [name]`: browse live by category. no name lists the categories live now (most watched
//! first, typing narrows, enter opens one); a name lists what is live in it. both answer in the `o`
//! picker, so joining, merging and filtering work as there. the ask runs off-thread; the demo answers
//! from its fixed list and never touches the network.

use heatsync_core::i18n::{tr, trf};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Feed, InputMode};
use crate::http::Category;
use crate::palette;
use crate::picker::{self, Ask, Fetched};

/// how many categories the list carries, and how many streams one category shows.
const CATS_LIMIT: u32 = 100;
const IN_LIMIT: u32 = 100;

/// the server's slug of a category name: lowercase, each run of anything but a-z and 0-9 one dash, no
/// dash at either end (`Slots & Casino` → `slots-casino`).
pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(64).collect()
}

/// `/category [name]`.
pub(crate) fn run(app: &mut App, name: Option<&str>) {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        None => open(app, Ask::Categories),
        Some(n) => match slug(n) {
            s if s.is_empty() => app.status = Some(tr("livecat.bad_name").into()),
            s => open(app, Ask::In(s)),
        },
    }
}

/// open the picker on `ask` and ask for its answer.
pub(crate) fn open(app: &mut App, ask: Ask) {
    app.status = None;
    app.mode = InputMode::Pick;
    app.picker = Some(picker::Picker::asking(ask.clone()));
    let tx = app.pick_tx.clone();
    if matches!(app.feed, Feed::Mock(_)) {
        let _ = tx.send(demo(ask));
        return;
    }
    let heat = app.live_heat;
    std::thread::spawn(move || {
        let _ = tx.send(fetch(ask, heat));
    });
}

/// blocking — run it on a thread.
fn fetch(ask: Ask, heat: bool) -> Fetched {
    let failed = || Some(tr("livecat.load_failed").to_string());
    match &ask {
        Ask::People(q) => crate::profiles::fetch(q),
        Ask::Gifs(q) => crate::gifpick::fetch(q),
        Ask::Categories => match crate::http::live_categories(CATS_LIMIT) {
            Some(cats) => Fetched {
                ask,
                cats,
                ..Default::default()
            },
            None => Fetched {
                ask,
                error: failed(),
                ..Default::default()
            },
        },
        Ask::In(s) => match crate::http::live_in(s, IN_LIMIT, heat) {
            Some((streams, name)) => Fetched {
                entries: streams.iter().filter_map(picker::entry_of).collect(),
                title: Some(name.unwrap_or_else(|| s.clone())),
                ask,
                ..Default::default()
            },
            None => Fetched {
                ask,
                error: failed(),
                ..Default::default()
            },
        },
        Ask::Live => Fetched::default(),
    }
}

/// the demo's answer, from its fixed live list: its categories, or the rows filed under one.
fn demo(ask: Ask) -> Fetched {
    if let Ask::People(q) = &ask {
        return crate::profiles::demo(q);
    }
    if let Ask::Gifs(q) = &ask {
        return crate::gifpick::demo(q);
    }
    let rows: Vec<picker::Entry> = picker::demo().entries;
    let cat_of = |e: &picker::Entry| e.info.split(" · ").next().unwrap_or("").to_string();
    match &ask {
        Ask::In(s) => {
            let entries: Vec<picker::Entry> = rows
                .into_iter()
                .filter(|e| slug(&cat_of(e)) == *s)
                .map(|e| picker::Entry {
                    section: picker::Section::Top,
                    ..e
                })
                .collect();
            let title = entries.first().map(cat_of).or_else(|| Some(s.clone()));
            Fetched {
                ask,
                entries,
                title,
                ..Default::default()
            }
        }
        _ => {
            let mut cats: Vec<Category> = Vec::new();
            for e in &rows {
                let name = cat_of(e);
                match cats.iter_mut().find(|c| c.name == name) {
                    Some(c) => {
                        c.viewers += e.viewers.unwrap_or(0);
                        c.streams += 1;
                    }
                    None => cats.push(Category {
                        slug: slug(&name),
                        name,
                        viewers: e.viewers.unwrap_or(0),
                        streams: 1,
                    }),
                }
            }
            cats.sort_by_key(|c| std::cmp::Reverse(c.viewers));
            Fetched {
                ask: Ask::Categories,
                cats,
                ..Default::default()
            }
        }
    }
}

/// one category row: name, viewers, how many streams.
pub(crate) fn row(c: &Category, w: usize, selected: bool) -> Line<'static> {
    const NAME_W: usize = 32;
    // the name comes from the platforms: one line, no control or bidi characters
    let one_line = c.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = picker::clip(&heatsync_core::sanitize::clean(&one_line), NAME_W);
    let pad = NAME_W.saturating_sub(UnicodeWidthStr::width(name.as_str()));
    let streams = trf("livecat.streams", &[("n", &c.streams.to_string())]);
    let line = format!(
        " {name}{} {:>6}  {streams}",
        " ".repeat(pad),
        picker::compact(c.viewers)
    );
    let line = picker::clip(&line, w);
    if selected {
        let pad = w.saturating_sub(UnicodeWidthStr::width(line.as_str()));
        return Line::from(Span::styled(
            format!("{line}{}", " ".repeat(pad)),
            palette::SEL,
        ));
    }
    Line::from(Span::styled(line, palette::TEXT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn press(a: &mut App, c: KeyCode) {
        crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
    }

    #[test]
    fn a_name_slugs_as_the_server_does() {
        assert_eq!(slug("Slots & Casino"), "slots-casino");
        assert_eq!(slug("PUBG: Battlegrounds"), "pubg-battlegrounds");
        assert_eq!(slug("  Just Chatting! "), "just-chatting");
        assert_eq!(slug("¿?"), "");
    }

    #[test]
    fn the_list_opens_a_category_and_enter_joins_a_stream_in_it() {
        let mut a = app();
        run(&mut a, None);
        crate::input::drain_picker(&mut a);
        let p = a.picker.as_ref().unwrap();
        assert_eq!(p.ask, Ask::Categories);
        let names: Vec<&str> = p.cats().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names[0], "just chatting",
            "the most watched first: {names:?}"
        );
        // typing narrows, enter opens the one under the cursor
        for c in "irl".chars() {
            press(&mut a, KeyCode::Char(c));
        }
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.picker.as_ref().unwrap().ask, Ask::In("irl".into()));
        crate::input::drain_picker(&mut a);
        let p = a.picker.as_ref().unwrap();
        let rows: Vec<String> = p.visible().iter().map(|e| e.spec()).collect();
        assert_eq!(rows, ["kick:mockkicker"]);
        let screen = p
            .lines(80, 10)
            .iter()
            .map(|l| l.to_string())
            .collect::<String>();
        assert!(screen.contains("live in irl"), "{screen}");
        press(&mut a, KeyCode::Enter);
        assert!(a.picker.is_none());
        assert!(a
            .channels
            .iter()
            .any(|c| c.matches(heatsync_core::Platform::Kick, "mockkicker")));
    }

    #[test]
    fn a_named_category_with_nothing_live_says_so_and_a_blank_name_is_refused() {
        let mut a = app();
        run(&mut a, Some("nothing here"));
        crate::input::drain_picker(&mut a);
        let p = a.picker.as_ref().unwrap();
        assert_eq!(p.ask, Ask::In("nothing-here".into()));
        let screen = p
            .lines(80, 10)
            .iter()
            .map(|l| l.to_string())
            .collect::<String>();
        assert!(screen.contains(tr("livecat.nothing_live")), "{screen}");
        a.picker = None;
        run(&mut a, Some("!!"));
        assert!(a.picker.is_none());
        assert_eq!(a.status.as_deref(), Some(tr("livecat.bad_name")));
    }

    #[test]
    fn the_live_list_answer_never_lands_in_a_category_picker() {
        let mut a = app();
        run(&mut a, None);
        let _ = a.pick_tx.send(picker::demo());
        crate::input::drain_picker(&mut a);
        let p = a.picker.as_ref().unwrap();
        assert!(
            p.visible().is_empty(),
            "no stream rows on the category list"
        );
        assert!(!p.cats().is_empty());
        assert!(
            a.pick_cache.any().is_some(),
            "the live answer still fills o's cache"
        );
    }
}
