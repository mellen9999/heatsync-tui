use super::*;
use crate::app::InputMode;
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(a: &mut App, code: KeyCode) {
    handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

/// the words of every note row in the tab on screen
fn notes(a: &App) -> Vec<String> {
    a.channels[a.focus]
        .messages
        .iter()
        .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
        .collect()
}

/// what the box draws after the draft: its yellow tail, if any
fn yellow(a: &App) -> Option<String> {
    crate::composer::tail(a, a.channels.get(a.focus))
        .filter(|t| t.style == crate::palette::WARN)
        .map(|t| t.text)
}

#[test]
fn a_reply_is_a_row_in_the_tab_on_screen_and_nothing_stays_yellow_by_the_box() {
    let mut a = app();
    a.status = Some("not open: zed".into());
    assert!(yellow(&a).is_some(), "until the wake settles it");
    assert!(settle(&mut a));
    assert_eq!(a.status, None);
    assert_eq!(yellow(&a), None);
    assert_eq!(notes(&a), ["not open: zed"]);
    assert!(!settle(&mut a), "nothing left to move");
}

#[test]
fn the_same_words_twice_in_a_row_are_one_row() {
    let mut a = app();
    for _ in 0..3 {
        a.status = Some("not logged in".into());
        settle(&mut a);
    }
    assert_eq!(notes(&a), ["not logged in"]);
}

#[test]
fn a_row_that_is_already_there_is_not_said_again() {
    let mut a = app();
    let ch = &mut a.channels[0];
    ch.system(crate::feed::note_row(ch.platform, "blocked bob"));
    a.status = Some("blocked bob".into());
    settle(&mut a);
    assert_eq!(notes(&a), ["blocked bob"]);
}

#[test]
fn a_question_waits_for_its_key_and_goes_when_it_falls() {
    let mut a = app();
    a.count = 4;
    a.ask("4".into(), |a| a.count > 0);
    assert!(!settle(&mut a));
    assert_eq!(a.status.as_deref(), Some("4"), "standing: still asked");
    a.count = 0;
    assert!(settle(&mut a));
    assert_eq!(
        a.status, None,
        "answered or cancelled: the words go with it"
    );
    assert!(notes(&a).is_empty(), "a question is not news");
}

#[test]
fn a_reply_set_over_a_question_is_a_reply() {
    let mut a = app();
    a.count = 2;
    a.ask("2".into(), |a| a.count > 0);
    a.status = Some("that list is full".into());
    settle(&mut a);
    assert_eq!(notes(&a), ["that list is full"]);
    assert_eq!(a.status, None);
}

#[test]
fn a_list_that_draws_its_footer_reads_it_there_and_leaving_does_not_say_it_twice() {
    let mut a = app();
    a.mode = InputMode::Settings;
    a.status = Some("nothing reset".into());
    assert!(!settle(&mut a));
    assert_eq!(a.status.as_deref(), Some("nothing reset"));
    a.mode = InputMode::Normal;
    settle(&mut a);
    assert_eq!(a.status, None);
    assert!(notes(&a).is_empty(), "it was read in the footer");
    // said as the list closed: never seen there, so it is a row
    a.status = Some("copied (xclip)".into());
    settle(&mut a);
    assert_eq!(notes(&a), ["copied (xclip)"]);
}

#[test]
fn with_no_tab_to_say_it_in_the_status_line_keeps_it() {
    let mut a = app();
    a.channels.clear();
    a.status = Some("couldn't load".into());
    assert!(!settle(&mut a));
    assert_eq!(a.status.as_deref(), Some("couldn't load"));
}

/// a line that cannot go out is refused in a row on screen, and the words stay in the box to send again
#[test]
fn a_failed_send_keeps_the_draft_and_says_why_in_the_tab() {
    let mut a = app();
    let (_tx, rx) = std::sync::mpsc::channel();
    a.feed = crate::app::Feed::Live {
        rx,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.mode = InputMode::Insert;
    a.line.replace_range(0, 0, "hello there");
    assert!(a.hs.is_none() && a.twitch_tx.is_none(), "signed out");
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.line.text(), "hello there", "the draft is not lost");
    settle(&mut a);
    assert_eq!(a.status, None);
    assert_eq!(yellow(&a), None);
    let said = notes(&a);
    assert!(
        said.iter().any(|s| s.contains("login")),
        "the refusal is a row in the tab: {said:?}"
    );
}

/// esc leaves a mode as it always did: it has nothing of a notice left to clear
#[test]
fn esc_still_leaves_insert_and_there_is_nothing_to_dismiss() {
    let mut a = app();
    a.mode = InputMode::Insert;
    a.status = Some("not logged in".into());
    settle(&mut a);
    assert_eq!(a.status, None);
    key(&mut a, KeyCode::Esc);
    assert_eq!(yellow(&a), None);
}

/// the words a send used to leave by the box are gone: the line itself is the confirmation
#[test]
fn a_sent_line_says_nothing_by_the_box() {
    let send = include_str!("../input/send.rs");
    assert!(!send.contains("status_sent"), "no 'sent →' confirmation");
}

/// the loop settles before it draws: a reply never reaches a frame as a line by the box
#[test]
fn the_loop_settles_before_the_frame_is_drawn() {
    let main = include_str!("../main.rs");
    let settle = main.find("statusrow::settle(&mut app)").expect("wired");
    let draw = main.find("terminal.draw(|f| {").expect("the draw");
    assert!(settle < draw, "settle comes first in the wake");
}
