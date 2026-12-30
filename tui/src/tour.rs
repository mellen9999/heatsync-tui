//! the first-run tour: three cards, each one a thing a new person would not find alone — the live list (`o`),
//! how to send (no heatsync account, where to log in, tab for emotes), and the line picker with the one
//! switch most people want. the same shape as the extension's and the desktop app's tours, said
//! for a keyboard. it opens once on a fresh install (no settings file yet, no marker), `/tour` brings it
//! back. enter or → goes on, ← goes back, esc skips; the last card holds real settings rows, turned
//! with space through the very path the settings screen uses. every key it answers is shown in the footer,
//! so a stranger can finish it without knowing vim.

use crate::app::{App, InputMode};
use crate::palette;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::tr;
use ratatui::text::{Line, Span};

/// the marker file in the settings folder: its being there is the whole record. written when the tour
/// opens, so a crash or a quit halfway never has it greeting a person twice.
const SEEN: &str = "tour";

/// the locale key of each card (`title · line · line`) and the settings rows it holds.
const CARDS: [(&str, &[&str]); 3] = [
    ("tour.c1", &[]),
    ("tour.c2", &[]),
    ("tour.c3", &["mention_notify"]),
];
const LAST: usize = CARDS.len() - 1;

#[derive(Default)]
pub(crate) struct Tour {
    at: usize,
    /// the picked switch on a card that has them.
    row: usize,
}

fn marker() -> Option<std::path::PathBuf> {
    crate::config::dir().map(|d| d.join(SEEN))
}

/// a fresh install: no marker and no settings file yet. a person who has used the app (a settings file
/// exists) is never greeted; `/tour` is there for them.
fn due() -> bool {
    let (Some(m), Some(c)) = (marker(), crate::config::dir().map(|d| d.join("config"))) else {
        return false;
    };
    !m.exists() && !c.exists()
}

/// the live run's start: greet a fresh install.
pub(crate) fn first_run(app: &mut App) {
    if due() {
        open(app);
    }
}

/// `/tour`, and the first run: from the first card.
pub(crate) fn open(app: &mut App) {
    if let Some(m) = marker() {
        if let Some(d) = m.parent() {
            let _ = crate::config::make_dir(d);
        }
        // a marker that cannot be written only means the card shows again
        let _ = crate::usagestore::write_atomic_keeping_mode(&m, "1\n");
    }
    app.tour = Tour::default();
    app.mode = InputMode::Tour;
    app.status = None;
}

fn close(app: &mut App) {
    app.mode = InputMode::Normal;
    app.status = None;
}

/// the settings rows of the card in front.
fn rows(app: &App) -> &'static [&'static str] {
    CARDS[app.tour.at.min(LAST)].1
}

pub(crate) fn key(app: &mut App, k: KeyEvent) {
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return;
    }
    let has_rows = !rows(app).is_empty();
    match k.code {
        KeyCode::Esc | KeyCode::Char('q') => close(app),
        KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') if app.tour.at == LAST => close(app),
        KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
            app.tour.at += 1;
            app.tour.row = 0;
        }
        KeyCode::Left | KeyCode::Char('h') => {
            app.tour.at = app.tour.at.saturating_sub(1);
            app.tour.row = 0;
        }
        KeyCode::Char('j') | KeyCode::Down if has_rows => {
            app.tour.row = (app.tour.row + 1).min(rows(app).len() - 1);
        }
        KeyCode::Char('k') | KeyCode::Up if has_rows => {
            app.tour.row = app.tour.row.saturating_sub(1);
        }
        KeyCode::Char(' ') if has_rows => {
            if let Some(key) = rows(app).get(app.tour.row) {
                crate::settings::flip(app, key);
            }
        }
        _ => {}
    }
}

/// the footer's words for the card in front.
pub(crate) fn hint(app: &App) -> &'static str {
    if rows(app).is_empty() {
        tr("tour.hint")
    } else {
        tr("tour.hint_last")
    }
}

/// the card in front, `w` x `h`: its counter and title, its lines, and its switches.
pub(crate) fn lines(app: &App, w: u16, h: u16) -> Vec<Line<'static>> {
    let at = app.tour.at.min(LAST);
    let text = tr(CARDS[at].0);
    let mut parts = text.split(" · ");
    let title = parts.next().unwrap_or_default();
    let mut out = vec![
        Line::from(vec![
            Span::styled(format!(" {}/{} ", at + 1, CARDS.len()), palette::TAG),
            Span::styled(format!(" {title}"), palette::HEAD),
        ]),
        Line::raw(""),
    ];
    let width = (w as usize).saturating_sub(4).max(8);
    for part in parts {
        for piece in crate::keyhelp::wrap(part, width) {
            out.push(Line::from(Span::styled(
                format!("   {piece}"),
                palette::TEXT,
            )));
        }
    }
    let held = rows(app);
    if !held.is_empty() {
        out.push(Line::raw(""));
        let name_w = held.iter().map(|k| k.len()).max().unwrap_or(0);
        for (i, key) in held.iter().enumerate() {
            let word = if crate::settings::is_on(app, key) {
                tr("input.state_on")
            } else {
                tr("input.state_off")
            };
            let tip = crate::settings::tip(key).map(tr).unwrap_or_default();
            let line = format!("  {key:<name_w$}  {word:<4} {tip}");
            let line = crate::picker::clip(&line, w as usize);
            let style = if i == app.tour.row {
                palette::SEL
            } else {
                palette::TEXT
            };
            out.push(Line::from(Span::styled(line, style)));
        }
    }
    out.truncate(h as usize);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;

    /// through the app's own key door, so the mode's wiring is under test too.
    fn press(a: &mut App, c: KeyCode) {
        crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
    }

    /// an app that saves, like the live one (the demo never writes settings).
    fn live() -> App {
        let mut a = app();
        a.feed = crate::app::Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a
    }

    fn text(a: &App) -> String {
        lines(a, 80, 24)
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_fresh_install_is_greeted_once_and_a_returning_one_never() {
        let d = crate::config::own_test_dir();
        let mut a = app();
        first_run(&mut a);
        assert_eq!(a.mode, InputMode::Tour, "no marker, no settings file");
        assert!(d.join("tour").exists(), "marked the moment it opens");
        close(&mut a);
        first_run(&mut a);
        assert_eq!(a.mode, InputMode::Normal, "once");
        // an install that has a settings file is a returning one
        std::fs::remove_file(d.join("tour")).unwrap();
        std::fs::write(d.join("config"), "zebra=on\n").unwrap();
        first_run(&mut a);
        assert_eq!(
            a.mode,
            InputMode::Normal,
            "a person who has settings is not greeted"
        );
        // but /tour is always there
        open(&mut a);
        assert_eq!(a.mode, InputMode::Tour);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn enter_goes_on_left_goes_back_esc_skips_and_the_last_enter_ends_it() {
        let d = crate::config::own_test_dir();
        let mut a = app();
        open(&mut a);
        assert!(text(&a).starts_with(" 1/3 "));
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Right);
        assert!(text(&a).starts_with(" 3/3 "));
        press(&mut a, KeyCode::Right);
        assert!(
            text(&a).starts_with(" 3/3 "),
            "stops at the last until enter ends it"
        );
        press(&mut a, KeyCode::Left);
        press(&mut a, KeyCode::Char('h'));
        assert!(text(&a).starts_with(" 1/3 "));
        press(&mut a, KeyCode::Left);
        assert!(text(&a).starts_with(" 1/3 "), "stops at the first");
        for _ in 0..2 {
            press(&mut a, KeyCode::Enter);
        }
        assert!(text(&a).starts_with(" 3/3 "));
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.mode, InputMode::Normal, "enter on the last card is done");
        open(&mut a);
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.mode, InputMode::Normal, "esc skips from anywhere");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn every_card_shows_the_keys_that_work_and_nothing_else_acts_behind_it() {
        let d = crate::config::own_test_dir();
        let mut a = app();
        open(&mut a);
        let zebra = a.zebra;
        // keys that are not the tour's change nothing: not the settings, not the box
        for c in ['i', 'o', 's', 'z', ' ', 'j', 'x'] {
            press(&mut a, KeyCode::Char(c));
        }
        assert_eq!(a.mode, InputMode::Tour);
        assert_eq!(a.zebra, zebra);
        assert!(text(&a).starts_with(" 1/3 "));
        assert!(!hint(&a).is_empty() && hint(&a).contains("esc"));
        for _ in 0..2 {
            press(&mut a, KeyCode::Enter);
        }
        assert!(hint(&a).contains("space") && hint(&a).contains("esc"));
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_last_card_turns_real_settings_with_space_and_saves_them() {
        let d = crate::config::own_test_dir();
        let mut a = live();
        open(&mut a);
        for _ in 0..2 {
            press(&mut a, KeyCode::Enter);
        }
        assert!(text(&a).contains("mention_notify"));
        // every row on this card starts off: link previews are on from the start, so they are not a row here
        assert!(!text(&a).contains("link_previews"));
        assert!(!a.alerts.notify);
        press(&mut a, KeyCode::Char(' '));
        assert!(
            a.alerts.notify,
            "applied at once, by the settings screen's own path"
        );
        press(&mut a, KeyCode::Char('j'));
        press(&mut a, KeyCode::Down);
        press(&mut a, KeyCode::Char(' '));
        assert!(
            !a.alerts.notify,
            "j and the arrow stop on the last row, space flips it back"
        );
        press(&mut a, KeyCode::Char(' '));
        crate::saver::flush();
        let file = std::fs::read_to_string(d.join("config")).unwrap_or_default();
        assert!(file.contains("mention_notify=on"), "{file}");
        // a card with no switches takes no space
        press(&mut a, KeyCode::Left);
        press(&mut a, KeyCode::Char(' '));
        assert!(a.alerts.notify);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_screen_shows_the_card_and_the_footer_says_the_keys() {
        let d = crate::config::own_test_dir();
        let mut a = app();
        crate::input::handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
        );
        for c in "/tour".chars() {
            press(&mut a, KeyCode::Char(c));
        }
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.mode, InputMode::Tour, "/tour opens it");
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
        t.draw(|f| crate::draw::ui(f, &a)).unwrap();
        let b = t.backend().buffer();
        let rows: Vec<String> = (0..20)
            .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect())
            .collect();
        let all = rows.join("\n");
        assert!(
            all.contains("1/3")
                && all.contains("add a channel")
                && all.contains("press o for who's live"),
            "{all}"
        );
        assert!(
            rows.last().unwrap().contains("esc skip"),
            "the footer names the keys: {all}"
        );
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn every_language_gives_every_card_a_title_and_at_least_two_lines() {
        for code in ["en", "de", "ja", "ar", "zh_CN", "th", "ru", "pt_BR"] {
            let by: std::collections::HashMap<_, _> =
                heatsync_core::i18n::entries(code).into_iter().collect();
            for (key, _) in CARDS {
                let v = by.get(key).unwrap_or_else(|| panic!("{code}: {key}"));
                assert!(
                    v.split(" \u{b7} ").count() >= 3
                        && v.split(" \u{b7} ").all(|p| !p.trim().is_empty()),
                    "{code} {key}: title \u{b7} line \u{b7} line, got {v}"
                );
            }
        }
    }

    #[test]
    fn every_card_fits_a_small_screen_and_has_a_title_and_lines() {
        let mut a = app();
        for at in 0..CARDS.len() {
            a.tour.at = at;
            for w in [40u16, 80] {
                let l = lines(&a, w, 24);
                assert!(l.len() >= 3, "card {at}: a title and its words");
                for line in &l {
                    let n: usize = line
                        .spans
                        .iter()
                        .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
                        .sum();
                    assert!(n <= w as usize, "card {at} at {w}: a line is {n} wide");
                }
            }
        }
    }

    #[test]
    fn the_tour_is_three_cards_and_each_one_says_its_place() {
        assert_eq!(CARDS.len(), 3);
        let mut a = app();
        for at in 0..3 {
            a.tour.at = at;
            assert!(text(&a).starts_with(&format!(" {}/3 ", at + 1)), "{at}");
        }
    }

    #[test]
    fn the_cards_teach_the_live_list_how_to_send_and_where_no_account_is_needed() {
        let all = CARDS.map(|(k, _)| tr(k)).join("\n");
        assert!(all.contains("press o"), "the live list: {all}");
        assert!(
            all.contains("heatsync-tui login twitch"),
            "how to log in: {all}"
        );
        assert!(all.contains("no account needed"), "{all}");
        assert!(all.contains("tab opens the emote list"), "{all}");
        // nothing that only states the obvious
        assert!(!all.contains("type a message"), "{all}");
    }

    #[test]
    fn every_locale_has_the_three_cards_and_the_old_ones_are_gone() {
        for code in heatsync_core::i18n::LOCALES {
            let by: std::collections::HashMap<_, _> =
                heatsync_core::i18n::entries(code).into_iter().collect();
            for k in ["tour.c1", "tour.c2", "tour.c3"] {
                assert!(by.contains_key(k), "{code}: {k}");
            }
            for n in 4..=6 {
                let k = format!("tour.c{n}");
                assert!(!by.contains_key(k.as_str()), "{code}: {k} is retired");
            }
        }
    }
}
