use super::*;
use crate::http::LogWhy;
use crate::userlog::{Answer, Row, Src};
use crossterm::event::{KeyCode, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver};

thread_local! {
    /// what each ask was for: the source and the words.
    static ASKED: RefCell<Vec<(Src, Option<String>)>> = const { RefCell::new(Vec::new()) };
}

fn found(room: &str, who: &str, text: &str, at: &str, id: &str) -> Row {
    Row::found(room, who, text, at, id)
}

/// answers every ask with two lines, newest first for a search, oldest first for a room's log.
fn fake(src: &Src, _: Option<String>, q: Option<String>) -> Receiver<Answer> {
    ASKED.with(|a| a.borrow_mut().push((src.clone(), q)));
    let rows = match src {
        Src::Around { .. } => vec![
            found("x_7", "amy", "before it", "2026-12-17T20:13:50.000Z", "m0"),
            found(
                "x_7",
                "bob",
                "the pond line",
                "2026-12-17T20:14:00.000Z",
                "m1",
            ),
            found("x_7", "cat", "after it", "2026-12-17T20:14:09.000Z", "m2"),
        ],
        _ => vec![
            found(
                "x_7",
                "bob",
                "the pond line",
                "2026-12-17T20:14:00.000Z",
                "m1",
            ),
            found("ex_p5", "dan", "a pond", "2026-12-16T10:00:00.000Z", "k9"),
        ],
    };
    let (tx, rx) = channel();
    let _ = tx.send(Ok((rows, None)));
    rx
}

fn asked() -> Vec<(Src, Option<String>)> {
    ASKED.with(|a| a.borrow().clone())
}

fn press(a: &mut App, c: KeyCode) {
    crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

fn typed(a: &mut App, s: &str) {
    for c in s.chars() {
        press(a, KeyCode::Char(c));
    }
}

fn shown(a: &App) -> Vec<String> {
    a.archive
        .as_ref()
        .unwrap()
        .lines(100, 12)
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

fn opened(a: &mut App) {
    ASKED.with(|x| x.borrow_mut().clear());
    crate::input::handle_key(a, KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
    assert_eq!(a.mode, InputMode::Archive);
    // the test answers from here, not the network
    a.archive = Some(Log::archive(here(a), fake));
}

#[test]
fn ctrl_k_searches_every_room_tab_keeps_it_to_this_one_and_esc_closes() {
    let mut a = crate::special::tests::app();
    opened(&mut a);
    assert!(
        asked().is_empty(),
        "nothing is asked before there is a word"
    );
    typed(&mut a, "pond");
    press(&mut a, KeyCode::Enter);
    pump(&mut a);
    assert_eq!(asked(), [(Src::Archive(None), Some("pond".into()))]);
    let rows = shown(&a);
    assert!(rows[0].contains(tr("archive.title")) && rows[0].contains("/pond"));
    assert!(rows[1].contains("#x_7") && rows[1].contains("bob: the pond line"));
    assert!(rows[2].contains("#ex_p5") && rows[2].contains("dan: a pond"));
    // tab: only the room of the tab in front, the same words asked again; tab again: every room
    press(&mut a, KeyCode::Tab);
    pump(&mut a);
    assert_eq!(
        asked()[1],
        (Src::Archive(Some("x_7".into())), Some("pond".into()))
    );
    assert!(shown(&a)[0].contains(&trf("archive.in_room", &[("room", "x_7")])));
    press(&mut a, KeyCode::Tab);
    assert_eq!(asked()[2].0, Src::Archive(None));
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal);
    assert!(a.archive.is_none());
}

#[test]
fn enter_opens_the_rooms_log_at_the_line_and_esc_comes_back_to_the_search() {
    let mut a = crate::special::tests::app();
    opened(&mut a);
    typed(&mut a, "pond");
    press(&mut a, KeyCode::Enter);
    pump(&mut a);
    // enter on the top line (bob's, in x_7): the room's log there, the line marked
    press(&mut a, KeyCode::Enter);
    pump(&mut a);
    let (src, q) = asked().last().cloned().unwrap();
    assert_eq!(
        src,
        Src::Around {
            platform: Platform::Twitch,
            room: "x_7".into(),
            at: "2026-12-17T20:14:00.000Z".into(),
            id: Some("m1".into()),
        }
    );
    assert_eq!(q, None);
    let rows = shown(&a);
    assert!(rows[0].contains("#x_7") && rows[0].contains("2026-12-17"));
    assert_eq!(
        rows[1..4],
        [
            " 20:13:50  amy: before it",
            " 20:14:00  bob: the pond line",
            " 20:14:09  cat: after it"
        ]
    );
    // esc: back to the search as it was, words and lines; esc again closes
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Archive);
    assert!(shown(&a)[1].contains("bob: the pond line"));
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal);
}

#[test]
fn esc_on_the_first_word_closes_and_a_failure_says_so() {
    let mut a = crate::special::tests::app();
    opened(&mut a);
    typed(&mut a, "po");
    press(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, InputMode::Normal, "no word yet: esc closes");
    fn down(_: &Src, _: Option<String>, _: Option<String>) -> Receiver<Answer> {
        let (tx, rx) = channel();
        let _ = tx.send(Err(LogWhy::Failed));
        rx
    }
    crate::input::handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    a.archive = Some(Log::archive(None, down));
    typed(&mut a, "pond");
    press(&mut a, KeyCode::Enter);
    pump(&mut a);
    assert!(shown(&a).iter().any(|r| r.contains(tr("archive.failed"))));
    // no room tab in front: tab narrows nothing
    press(&mut a, KeyCode::Tab);
    assert!(a.archive.as_ref().unwrap().scope().is_none());
}
