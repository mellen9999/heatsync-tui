use super::*;
use crate::app::InputMode;
use crate::http::LogWhy;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::cell::RefCell;

thread_local! {
    /// the cursors asked for, and the pages the next asks are answered with (first in, first out).
    static ASKED: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
    static PAGES: RefCell<Vec<Answer>> = const { RefCell::new(Vec::new()) };
}

fn row(n: usize) -> Row {
    Row {
        stamp: "2026-12-17 20:14".into(),
        room: "xqc".into(),
        text: format!("line {n}"),
    }
}

fn rows(from: usize, n: usize) -> Vec<Row> {
    (from..from + n).map(row).collect()
}

fn fake(_: Platform, _: String, cursor: Option<String>) -> Receiver<Answer> {
    ASKED.with(|a| a.borrow_mut().push(cursor));
    let (tx, rx) = channel();
    let page = PAGES.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_empty() {
            Err(LogWhy::Failed)
        } else {
            p.remove(0)
        }
    });
    let _ = tx.send(page);
    rx
}

fn serve(pages: Vec<Answer>) {
    ASKED.with(|a| a.borrow_mut().clear());
    PAGES.with(|p| *p.borrow_mut() = pages);
}

fn asked() -> Vec<Option<String>> {
    ASKED.with(|a| a.borrow().clone())
}

fn key(l: &mut Log, c: KeyCode) -> bool {
    l.key(KeyEvent::new(c, KeyModifiers::NONE))
}

fn text(l: &Log) -> String {
    l.lines(80, 12)
        .iter()
        .map(|x| {
            x.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_first_page_shows_newest_first_and_the_keys_scroll_it() {
    serve(vec![Ok((rows(0, 5), None))]);
    let mut l = Log::open(Platform::Twitch, "bob", fake);
    l.pump();
    let t = text(&l);
    assert!(t.contains("bob"), "{t}");
    assert!(t.contains("2026-12-17 20:14  #xqc  line 0"), "{t}");
    assert!(t.contains("that is all of it"), "{t}");
    assert!(!key(&mut l, KeyCode::Char('j')));
    assert!(!key(&mut l, KeyCode::Char('G')));
    assert_eq!(l.top, 4);
    assert!(!key(&mut l, KeyCode::Char('j')), "the end stops");
    assert_eq!(l.top, 4);
    key(&mut l, KeyCode::Char('g'));
    assert_eq!(l.top, 0);
    key(&mut l, KeyCode::Char('k'));
    assert_eq!(l.top, 0);
    assert!(key(&mut l, KeyCode::Esc));
}

#[test]
fn near_the_end_the_next_page_is_asked_for_with_its_cursor_and_the_end_stops_it() {
    serve(vec![
        Ok((rows(0, 40), Some("c1".into()))),
        Ok((rows(40, 10), None)),
    ]);
    let mut l = Log::open(Platform::Twitch, "bob", fake);
    l.pump();
    // 40 rows held and the view at the top: 30 and more below it, nothing asked yet
    l.pump();
    assert_eq!(asked(), [None]);
    for _ in 0..10 {
        key(&mut l, KeyCode::Char('j'));
    }
    for _ in 0..3 {
        l.pump();
    }
    assert_eq!(asked(), [None, Some("c1".into())]);
    assert_eq!(l.rows.len(), 50);
    assert!(l.ended);
    l.pump();
    assert_eq!(asked().len(), 2, "no cursor, nothing more asked");
}

#[test]
fn a_cursor_that_comes_back_the_same_ends_the_walk() {
    serve(vec![
        Ok((rows(0, 5), Some("c1".into()))),
        Ok((rows(5, 5), Some("c1".into()))),
    ]);
    let mut l = Log::open(Platform::Twitch, "bob", fake);
    for _ in 0..6 {
        l.pump();
    }
    assert_eq!(asked(), [None, Some("c1".into())]);
    assert!(l.ended);
}

#[test]
fn pages_with_nothing_in_them_stop_after_a_few() {
    serve(
        (0..20)
            .map(|i| Ok((vec![], Some(format!("c{i}")))))
            .collect(),
    );
    let mut l = Log::open(Platform::Twitch, "bob", fake);
    for _ in 0..40 {
        l.pump();
    }
    assert_eq!(asked().len(), usize::from(EMPTY_PAGES));
    assert!(text(&l).contains("nothing archived for them"));
}

#[test]
fn a_page_that_does_not_come_says_so_and_asks_nothing_more() {
    serve(vec![Err(LogWhy::Failed)]);
    let mut l = Log::open(Platform::Twitch, "bob", fake);
    l.pump();
    l.pump();
    assert!(text(&l).contains("could not load their log"));
    assert_eq!(asked().len(), 1);
}

#[test]
fn a_person_who_left_the_public_archive_is_told_so_not_that_the_log_failed() {
    serve(vec![Err(LogWhy::Hidden)]);
    let mut l = Log::open(Platform::Twitch, "bob", fake);
    l.pump();
    l.pump();
    let t = text(&l);
    assert!(t.contains(heatsync_core::i18n::tr("userlog.hidden")), "{t}");
    assert!(!t.contains("could not load"), "{t}");
    assert_eq!(asked().len(), 1, "nothing more is asked");
}

#[test]
fn h_on_the_card_opens_their_log_and_esc_goes_back_to_the_card_then_the_chat() {
    let mut a = app();
    a.mode = InputMode::Normal;
    a.focus = 0;
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "bob", "hi", 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
    );
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
    );
    assert_eq!(a.mode, InputMode::Card);
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE),
    );
    crate::card::pump(&mut a);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let screen: String = (0..24)
        .map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n")
        .collect();
    assert!(screen.contains("their whole log"), "{screen}");
    assert!(screen.contains("that shade of green though"), "{screen}");
    // a key the log does not know does nothing; the card's own keys are not reachable under it
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE),
    );
    assert!(a.card.as_ref().unwrap().log.is_some());
    handle_key(&mut a, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(a.card.as_ref().unwrap().log.is_none());
    assert_eq!(a.mode, InputMode::Card);
    handle_key(&mut a, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_ne!(a.mode, InputMode::Card);
}
