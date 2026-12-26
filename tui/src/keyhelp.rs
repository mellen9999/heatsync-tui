//! the `?` list: every key the chat view answers, with a plain line each.
//!
//! the footer has room for the essentials only, so before this a key like `T`
//! (move the tab bar) lived in the readme and nowhere a person would look. this
//! table is the one place a key's meaning is written: the `?` screen draws it,
//! and the tests below fail when `normal_key` handles a key the table doesn't
//! name. the readme names only a few keys; `readme_claims` checks those exist.

use crate::palette;
use heatsync_core::i18n::{tr, trf};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// (key as typed, locale key for what it does). one row per action; aliases
/// are named in the row's words, never as rows of their own.
pub(crate) const NORMAL: &[(&str, &str)] = &[
    ("j k", "keys.chan"),
    ("alt+1-9", "keys.jump"),
    ("i", "keys.say"),
    ("alt+shift+1-6", "keys.send_chips"),
    ("o", "keys.pick"),
    ("o *", "keys.follows_all"),
    ("o i", "keys.pick_type"),
    ("x", "keys.close"),
    ("U", "keys.whispersread"),
    ("w", "keys.convos"),
    ("m", "keys.manage"),
    ("pgup pgdn", "keys.scroll"),
    ("ctrl+u ctrl+d", "keys.half"),
    ("g G", "keys.edge"),
    ("r R", "keys.readline"),
    ("/", "keys.find"),
    ("ctrl+k", "keys.archive"),
    ("@", "keys.named"),
    ("/", "keys.findmod"),
    ("n N", "keys.findnext"),
    ("f", "keys.hints"),
    ("v", "keys.cursor"),
    ("v 5j", "keys.count"),
    ("v v", "keys.visual"),
    ("v enter", "keys.menu"),
    ("v enter", "keys.run"),
    ("v t", "keys.thread"),
    ("v c", "keys.card"),
    ("c h", "keys.user_log"),
    ("c r", "keys.report_person"),
    ("v Y L", "keys.copy"),
    ("v i", "keys.into_box"),
    ("v C", "keys.copy_thread"),
    ("v m B w", "keys.person"),
    ("v !", "keys.report_line"),
    ("v W @", "keys.dm_mention"),
    ("v T X", "keys.mod_person"),
    ("v P", "keys.pin_line"),
    ("v h", "keys.hide_events"),
    ("v e", "keys.emote_menu"),
    ("v p", "keys.paint"),
    ("v + s S R !", "keys.feedact"),
    ("v Q", "keys.feedquote"),
    ("v Q", "keys.quote_line"),
    ("v E d", "keys.feedown"),
    ("v d", "keys.dmdelete"),
    ("v #", "keys.feedtag"),
    ("enter", "keys.enter"),
    ("T", "keys.tabbar"),
    ("#", "keys.tabnum"),
    ("t", "keys.stamps"),
    ("H", "keys.clock"),
    ("B", "keys.big"),
    ("E", "keys.personal"),
    ("L", "keys.tablist"),
    ("A", "keys.bell"),
    ("W", "keys.flash"),
    ("D", "keys.notify"),
    ("Q", "keys.quiet"),
    ("S", "keys.streamer"),
    ("p", "keys.watch"),
    ("s", "keys.settings"),
    ("s f", "keys.followevents"),
    ("M", "keys.modtools"),
    ("I", "keys.importfollows"),
    ("P", "keys.pin"),
    ("X", "keys.pred"),
    ("space", "keys.pause"),
    ("? f1", "keys.keys"),
    ("q", "keys.quit"),
];

/// widest key column, so the words line up.
fn key_w() -> usize {
    NORMAL.iter().map(|(k, _)| k.width()).max().unwrap_or(0)
}

/// `text` broken at spaces into pieces at most `w` columns wide (a word wider
/// than `w` is cut). CJK and thai have no spaces between words, so a piece can
/// also break between any two characters once it is full.
pub(crate) fn wrap(text: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let sep = usize::from(!cur.is_empty());
        if cur.width() + sep + word.width() <= w {
            if sep == 1 {
                cur.push(' ');
            }
            cur.push_str(word);
            continue;
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        for ch in word.chars() {
            if cur.width() + ch.width().unwrap_or(0) > w {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(ch);
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

/// every line of the screen at `width` columns: the title, one or more lines
/// per key (the words wrap under themselves), then the note, one line per
/// `·`-separated part.
fn all_lines(width: u16) -> Vec<Line<'static>> {
    let kw = key_w();
    let indent = 2 + kw + 2;
    let words_w = (width as usize).saturating_sub(indent).max(8);
    let mut all = vec![
        Line::from(Span::styled(
            format!(" {} ", tr("keys.title")),
            palette::TAG,
        )),
        Line::raw(""),
    ];
    for (k, d) in NORMAL {
        for (i, piece) in wrap(tr(d), words_w).into_iter().enumerate() {
            let key = if i == 0 {
                format!("  {k}{}  ", " ".repeat(kw - k.width()))
            } else {
                " ".repeat(indent)
            };
            all.push(Line::from(vec![
                Span::styled(key, palette::HEAD),
                Span::raw(piece),
            ]));
        }
    }
    all.push(Line::raw(""));
    let note_w = (width as usize).saturating_sub(2).max(8);
    // the two marks after a name, drawn as chat draws them. the console draws neither (layout: a white
    // ": " after every name there), so there is nothing to explain there
    if !crate::zebra::console_now() {
        let marks = trf("keys.marks", &[("first", "▏"), ("ping", "▌")]);
        for part in marks.split(" · ") {
            for piece in wrap(part, note_w) {
                all.push(mark_line(&format!("  {piece}")));
            }
        }
        all.push(Line::raw(""));
    }
    // what the feed tab is, and how to change its view
    for part in tr("keys.feed").split(" · ") {
        for piece in wrap(part, note_w) {
            all.push(Line::from(Span::styled(format!("  {piece}"), palette::DIM)));
        }
    }
    all.push(Line::raw(""));
    for part in tr("keys.note").split(" · ") {
        for piece in wrap(part, note_w) {
            all.push(Line::from(Span::styled(format!("  {piece}"), palette::DIM)));
        }
    }
    all
}

/// the screen's lines at `width` columns, from `scroll` down, at most `height` of them.
pub(crate) fn lines(width: u16, scroll: usize, height: u16) -> Vec<Line<'static>> {
    all_lines(width)
        .into_iter()
        .skip(scroll)
        .take(height as usize)
        .collect()
}

/// how far the list can scroll in a pane `width` x `height`.
pub(crate) fn max_scroll(width: u16, height: u16) -> usize {
    all_lines(width).len().saturating_sub(height as usize)
}

/// a legend line, dim, with each name mark in the colour chat draws it in. the first-line mark is a `:`
/// whose yellow is the whole difference: the text carries `▏` as its stand-in, so a `:` in a translation
/// stays dim.
fn mark_line(text: &str) -> Line<'static> {
    let mut spans = Vec::new();
    let mut run = String::new();
    for c in text.chars() {
        let style = match c {
            '▏' => Some(palette::WARN),
            '▌' => Some(palette::PING),
            _ => None,
        };
        let c = if c == '▏' { ':' } else { c };
        match style {
            Some(s) => {
                if !run.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut run), palette::DIM));
                }
                spans.push(Span::styled(c.to_string(), s));
            }
            None => run.push(c),
        }
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, palette::DIM));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// the chars `normal_key` matches with `KeyCode::Char('…')`, read from its source.
    fn handled_chars() -> BTreeSet<char> {
        let src = include_str!("./input/mod.rs");
        let start = src
            .find("fn normal_key(")
            .expect("normal_key in input/mod.rs");
        // the function ends at the first closing brace in column 0
        let end = start + src[start..].find("\n}\n").expect("normal_key ends");
        let body = &src[start..end];
        let mut out = BTreeSet::new();
        let mut rest = body;
        while let Some(i) = rest.find("KeyCode::Char('") {
            let tail = &rest[i + "KeyCode::Char('".len()..];
            if let Some(c) = tail.chars().next() {
                out.insert(c);
            }
            rest = tail;
        }
        out
    }

    /// keys a row names in its words instead of as a row: h l (= j k), a (= i).
    const ALIASES: &[char] = &['h', 'l', 'a'];

    fn listed() -> BTreeSet<String> {
        NORMAL
            .iter()
            .flat_map(|(k, _)| {
                k.split(' ')
                    .map(|p| p.trim_start_matches("ctrl+").to_string())
            })
            .collect()
    }

    #[test]
    fn every_key_the_chat_view_answers_is_in_the_list() {
        let listed = listed();
        let missing: Vec<char> = handled_chars()
            .into_iter()
            .filter(|c| !ALIASES.contains(c))
            .filter(|c| {
                let name = if *c == ' ' {
                    "space".to_string()
                } else {
                    c.to_string()
                };
                !listed.contains(&name)
            })
            .collect();
        assert!(
            missing.is_empty(),
            "normal_key handles {missing:?} but the ? list does not name them"
        );
        // the scan must see the handler, or this test proves nothing
        assert!(handled_chars().len() >= 12);
    }

    #[test]
    fn the_list_names_no_key_the_chat_view_ignores() {
        let handled = handled_chars();
        for (k, _) in NORMAL {
            for part in k.split(' ') {
                let ok = match part {
                    "space" => handled.contains(&' '),
                    "enter" => include_str!("./input/mod.rs")
                        .contains("KeyCode::Enter => {\n            special::enter"),
                    "alt+1-9" => true,
                    // the chips' keys are driven in input::tests (alt_shift_digits_flip_that_chip...)
                    "alt+shift+1-6" => true,
                    // the three keys of the message cursor (spelled `v c`, `v Y`, `v L`) are driven on a
                    // line and must do what the list says, not just appear in the source
                    "c" => in_the_cursor('c').0 == crate::app::InputMode::Card,
                    // whisper opens the box with the whisper in it, ban asks before it acts
                    "w" => in_the_cursor('w').0 == crate::app::InputMode::Insert,
                    // a mention opens the box with @them in it
                    "@" => in_the_cursor('@').0 == crate::app::InputMode::Insert,
                    "X" => in_the_cursor('X')
                        .1
                        .as_deref()
                        .is_some_and(|s| s.starts_with("ban bob?")),
                    "Y" => in_the_cursor('Y').1.as_deref() == Some(tr("copy.name")),
                    // the line answers nothing and nothing answers it: no thread to copy, said
                    "C" => in_the_cursor('C').1.as_deref() == Some(tr("chain.no_thread")),
                    // a count waits for its move, and says so
                    "5j" => in_the_cursor('5').1.as_deref() == Some("5"),
                    "L" => in_the_cursor('L').1.as_deref() == Some(tr("copy.link")),
                    // the line has no emote: the key opens nothing and says so
                    "e" => in_the_cursor('e').1.as_deref() == Some(tr("emote.menu_none")),
                    "p" => {
                        in_the_cursor('p').1.as_deref()
                            == Some(
                                heatsync_core::i18n::trf("paintoff.hidden", &[("name", "bob")])
                                    .as_str(),
                            )
                    }
                    // a chat line quotes to the feed: the box opens with /op and its log link
                    "Q" => in_the_cursor('Q').0 == crate::app::InputMode::Insert,
                    // a chat line is not a feed post: these say so and send nothing
                    "+" => in_the_cursor('+').1.as_deref() == Some(tr("feedact.only_feed")),
                    // ... and `!` on one reports the person: it needs a login, said first
                    "!" => in_the_cursor('!').1.as_deref() == Some(tr("input.talk_no_login")),
                    // `o *`: the star is the `o` list's key, not the chat view's
                    "*" => {
                        let mut p = crate::picker::Picker::new(None, false);
                        let star = crossterm::event::KeyEvent::new(
                            crossterm::event::KeyCode::Char('*'),
                            crossterm::event::KeyModifiers::NONE,
                        );
                        matches!(p.key(star, 5), crate::picker::Action::OpenFollows(_))
                    }
                    "f1" => include_str!("./input/mod.rs").contains("k.code == KeyCode::F(1)"),
                    "pgup" => include_str!("./input/mod.rs").contains("KeyCode::PageUp =>"),
                    "pgdn" => include_str!("./input/mod.rs").contains("KeyCode::PageDown =>"),
                    p if p.starts_with("ctrl+") => handled.contains(&p.chars().last().unwrap()),
                    p if p.chars().count() == 1 => handled.contains(&p.chars().next().unwrap()),
                    other => panic!("unknown key spelling {other}"),
                };
                assert!(
                    ok,
                    "the ? list names `{part}` but normal_key does not answer it"
                );
            }
        }
    }

    /// one line in a tab, the message cursor on it (`v`), then `c`: the mode and status that key leaves.
    fn in_the_cursor(c: char) -> (crate::app::InputMode, Option<String>) {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut a = crate::special::tests::app();
        let mut m =
            crate::sendmark::stand_in(heatsync_core::Platform::Twitch, "x_7", "bob", "hi there", 1);
        m.extra.send = None;
        m.id = Some("m1".into());
        m.extra.ts = 1_796_000_000;
        m.uid = Some("7".into());
        a.channels[0].record(m, 1);
        a.focus = 0;
        for k in ['v', c] {
            let mods = if k.is_uppercase() {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            };
            crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Char(k), mods));
        }
        (a.mode, a.status)
    }

    #[test]
    fn every_row_draws_and_the_list_scrolls_to_its_end() {
        let all = lines(200, 0, u16::MAX);
        for (k, _) in NORMAL {
            assert!(
                all.iter()
                    .any(|l| l.spans.first().is_some_and(|s| s.content.trim() == *k)),
                "row {k} not drawn"
            );
        }
        // a short pane reaches the note at its last scroll
        let h = 6;
        let last = lines(200, max_scroll(200, h), h);
        assert_eq!(last.len(), h as usize);
        let tail = tr("keys.note").rsplit(" · ").next().unwrap();
        assert!(last.last().unwrap().spans[0].content.contains(tail));
        assert_eq!(max_scroll(200, 200), 0);
    }

    #[test]
    fn a_phone_width_terminal_wraps_instead_of_cutting() {
        for w in [34u16, 40, 60] {
            let all = lines(w, 0, u16::MAX);
            for l in &all {
                let cols: usize = l.spans.iter().map(|s| s.content.width()).sum();
                assert!(cols <= w as usize, "{cols} > {w}: {l:?}");
            }
            // every word of every row is still on screen somewhere
            let text: String = all
                .iter()
                .flat_map(|l| l.spans.iter().map(|s| s.content.to_string()))
                .collect::<Vec<_>>()
                .join(" ");
            for (_, d) in NORMAL {
                for word in tr(d).split(' ') {
                    assert!(text.contains(word), "{w} cols lost {word:?}");
                }
            }
        }
    }

    #[test]
    fn wrap_breaks_at_spaces_and_cuts_only_a_word_too_wide() {
        assert_eq!(wrap("move the tab bar", 8), ["move the", "tab bar"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), [""]);
        // double-width characters count as two columns
        assert_eq!(wrap("表示切替", 4), ["表示", "切替"]);
    }
    /// the `?` screen says what the two marks after a name mean, in plain words, in every width.
    #[test]
    fn the_help_says_what_the_marks_after_a_name_mean() {
        for w in [34u16, 60, 120] {
            let text: String = lines(w, 0, u16::MAX)
                .iter()
                .flat_map(|l| l.spans.iter().map(|s| s.content.to_string()))
                .collect::<Vec<_>>()
                .join(" ");
            // a narrow pane wraps the words: read them as one line
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains(": ="), "{w}: the first-line mark: {text}");
            assert!(text.contains("▌ ="), "{w}: the pinged mark: {text}");
            assert!(text.contains("since you opened the app"), "{w}: {text}");
            assert!(text.contains("said your name"), "{w}: {text}");
        }
    }

    #[test]
    fn the_legend_draws_each_mark_in_its_chat_colour() {
        let l = super::mark_line("  ▏ = first · ▌ = ping");
        let first = l
            .spans
            .iter()
            .find(|s| s.content == ":")
            .expect("first mark");
        let ping = l
            .spans
            .iter()
            .find(|s| s.content == "▌")
            .expect("ping mark");
        assert_eq!(first.style, palette::WARN);
        assert_eq!(ping.style, palette::PING);
        assert!(l
            .spans
            .iter()
            .any(|s| s.content.contains("= first") && s.style == palette::DIM));
    }
}
