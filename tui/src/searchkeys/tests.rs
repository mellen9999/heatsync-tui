use super::*;
use crate::input::handle_key;
use crate::special::tests::app;
use heatsync_core::Platform;

fn say(a: &mut App, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
}

fn fed() -> App {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    for i in 0..30 {
        let who = if i % 10 == 3 { "pogger" } else { "u" };
        let what = if i % 10 == 3 {
            format!("POG {i}")
        } else {
            format!("line {i}")
        };
        say(&mut a, who, &what);
    }
    a.page_fit.set(10);
    a
}

fn press(a: &mut App, code: KeyCode) {
    handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(a: &mut App, s: &str) {
    for c in s.chars() {
        press(a, KeyCode::Char(c));
    }
}

fn screen(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

#[test]
fn slash_opens_the_search_and_typing_narrows_the_tab_to_the_matches() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    assert_eq!(a.mode, InputMode::Search);
    typed(&mut a, "pog");
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("POG 23")));
    assert!(!s.iter().any(|r| r.contains("line 5")), "only matches show");
    assert!(s.last().unwrap().contains("/pog"), "{:?}", s.last());
    assert!(s.last().unwrap().contains("3 found"));
}

#[test]
fn hits_are_reversed_in_the_row() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let reversed: String = b
        .content()
        .iter()
        .filter(|c| c.modifier.contains(ratatui::style::Modifier::REVERSED))
        .map(|c| c.symbol())
        .collect();
    assert!(reversed.contains("POG"), "{reversed:?}");
}

#[test]
fn enter_keeps_it_and_n_and_capital_n_walk_the_matches_wrapping() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.mode, InputMode::Normal);
    assert!(a.search.on.is_some());
    let seq = a.channels[0].seq;
    let first = seq - a.channels[0].messages.len() as u64;
    // matches sit at 3, 13, 23 (of 30); with nothing parked n starts at the oldest
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.channels[0].view, Some(first + 3));
    assert_eq!(a.search.note, "1/3");
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.channels[0].view, Some(first + 13));
    press(&mut a, KeyCode::Char('N'));
    press(&mut a, KeyCode::Char('N'));
    assert_eq!(a.search.note, "3/3", "wrapped back to the newest");
}

#[test]
fn esc_clears_it_and_puts_the_view_back() {
    let mut a = fed();
    a.channels[0].view = Some(a.channels[0].seq - 1 - 5);
    let parked = a.channels[0].view;
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('n'));
    assert_ne!(a.channels[0].view, parked);
    press(&mut a, KeyCode::Esc);
    assert!(a.search.on.is_none());
    assert_eq!(a.channels[0].view, parked, "back where it was");
    assert!(
        screen(&a).iter().any(|r| r.contains("line 24")),
        "unfiltered again"
    );
}

#[test]
fn esc_while_typing_cancels_and_an_empty_enter_keeps_nothing() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "x");
    press(&mut a, KeyCode::Esc);
    assert_eq!((a.mode, a.search.on.is_some()), (InputMode::Normal, false));
    press(&mut a, KeyCode::Char('/'));
    press(&mut a, KeyCode::Enter);
    assert!(a.search.on.is_none());
    assert_eq!(a.mode, InputMode::Normal);
}

#[test]
fn n_and_capital_n_do_nothing_without_a_search_and_leaving_the_tab_drops_it() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('n'));
    assert_eq!(a.channels[0].view, None);
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Char('j'));
    assert!(a.search.on.is_none(), "a search belongs to its tab");
}

#[test]
fn at_name_keeps_one_persons_lines_in_the_tab() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "@pog");
    let s = screen(&a);
    assert!(s.iter().filter(|r| r.contains("POG ")).count() == 3);
    assert!(!s.iter().any(|r| r.contains("line ")));
}

/// an app on the mod log tab: bans of troll (twitch) and bob (kick), a timeout of alice, a delete.
fn modlogged() -> App {
    use heatsync_core::proto::{Delete, Target};
    use heatsync_core::TabKind;
    let mut a = app();
    crate::special::add(&mut a, TabKind::ModLog);
    let del = |p, ch: &str, t, secs, label: &str| Delete {
        platform: p,
        channel: ch.into(),
        target: t,
        label: label.into(),
        secs,
        at: 0,
        by: String::new(),
    };
    let u = |n: &str| Target::User(n.into());
    for d in [
        del(Platform::Twitch, "xqc", u("troll"), None, "banned"),
        del(
            Platform::Twitch,
            "xqc",
            u("alice"),
            Some(600),
            "timed out 10m",
        ),
        del(Platform::Kick, "kripp", u("bob"), None, "banned"),
        del(
            Platform::Twitch,
            "xqc",
            Target::Msg("m1".into()),
            None,
            "deleted",
        ),
    ] {
        crate::modtab::record(&mut a, &d);
    }
    a.focus = crate::special::find(&a, TabKind::ModLog).unwrap();
    a.mode = InputMode::Normal;
    a
}

fn shown(a: &App) -> String {
    screen(a)[..23].join("\n")
}

#[test]
fn on_the_mod_log_tab_cycles_the_action_all_ban_timeout_delete_unban() {
    let mut a = modlogged();
    press(&mut a, KeyCode::Char('/'));
    // all: every row
    let s = shown(&a);
    assert!(
        s.contains("troll") && s.contains("alice") && s.contains("bob"),
        "{s}"
    );
    press(&mut a, KeyCode::Tab);
    let s = shown(&a);
    assert!(
        s.contains("troll") && s.contains("bob") && !s.contains("alice"),
        "{s}"
    );
    assert!(screen(&a).last().unwrap().contains("[ban]"));
    assert_eq!(a.mode, InputMode::Search, "tab keeps the filter line open");
    press(&mut a, KeyCode::Tab);
    let s = shown(&a);
    assert!(
        s.contains("alice") && !s.contains("troll") && !s.contains("bob"),
        "{s}"
    );
    assert!(screen(&a).last().unwrap().contains("[timeout]"));
    press(&mut a, KeyCode::Tab);
    let s = shown(&a);
    assert!(
        !s.contains("alice") && !s.contains("troll") && !s.contains("bob"),
        "{s}"
    );
    assert!(screen(&a).last().unwrap().contains("[delete]"));
    // the unban action: this log holds none
    press(&mut a, KeyCode::Tab);
    assert!(!shown(&a).contains("alice"), "{}", shown(&a));
    assert!(screen(&a).last().unwrap().contains("[unban]"));
    press(&mut a, KeyCode::Tab);
    assert!(shown(&a).contains("alice"), "back to all");
    assert!(!screen(&a).last().unwrap().contains('['));
}

#[test]
fn the_word_and_the_action_both_have_to_hold_and_an_empty_answer_is_said_in_words() {
    let mut a = modlogged();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "bob");
    let s = shown(&a);
    assert!(s.contains("bob") && !s.contains("troll"), "{s}");
    assert!(screen(&a).last().unwrap().contains("1 found"));
    // the room counts as well as the name
    for _ in 0..8 {
        press(&mut a, KeyCode::Backspace);
    }
    typed(&mut a, "KRIPP");
    assert!(shown(&a).contains("bob"));
    press(&mut a, KeyCode::Tab); // ban: bob is one
    assert!(shown(&a).contains("bob"));
    press(&mut a, KeyCode::Tab); // timeout: not bob
    let last = screen(&a).last().unwrap().clone();
    assert!(
        last.contains(heatsync_core::i18n::tr("modlog.no_match")),
        "{last}"
    );
    // the plain "no match" is not what it says (the longer sentence holds those words)
    let said = last.replace(heatsync_core::i18n::tr("modlog.no_match"), "");
    assert!(
        !said.contains(heatsync_core::i18n::tr("find.none")),
        "{last}"
    );
}

#[test]
fn escape_clears_the_word_first_and_leaves_the_filter_second_and_none_is_kept() {
    let mut a = modlogged();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "bob");
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Esc);
    assert_eq!(
        a.mode,
        InputMode::Search,
        "the first esc leaves the filter up"
    );
    assert!(a.search.query.is_empty());
    assert!(
        shown(&a).contains("troll"),
        "the word is gone, the action stays"
    );
    assert!(!shown(&a).contains("alice"));
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal, "the second one leaves it");
    assert!(a.search.on.is_none());
    assert!(shown(&a).contains("alice"), "every row is back");
    // not saved: the next `/` starts from all
    press(&mut a, KeyCode::Char('/'));
    assert_eq!(a.search.action, None);
}

#[test]
fn tab_does_nothing_in_a_chat_and_escape_leaves_at_once() {
    let mut a = fed();
    press(&mut a, KeyCode::Char('/'));
    typed(&mut a, "pog");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.search.action, None);
    assert_eq!(a.search.query, "pog");
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal);
    assert!(a.search.on.is_none());
}
