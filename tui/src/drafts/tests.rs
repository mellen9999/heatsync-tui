use crate::app::{App, InputMode};
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(a: &mut App, c: KeyCode) {
    handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

fn typed(a: &mut App, s: &str) {
    a.mode = InputMode::Insert;
    for c in s.chars() {
        press(a, KeyCode::Char(c));
    }
    press(a, KeyCode::Esc);
    a.mode = InputMode::Normal;
}

fn to_tab(a: &mut App, i: usize) {
    a.mode = InputMode::Normal;
    handle_key(
        a,
        KeyEvent::new(KeyCode::Char((b'1' + i as u8) as char), KeyModifiers::ALT),
    );
}

#[test]
fn what_was_typed_in_a_tab_is_there_when_you_come_back() {
    let mut a = app();
    a.focus = 0;
    typed(&mut a, "half a thought");
    to_tab(&mut a, 1);
    assert_eq!(a.focus, 1);
    assert!(a.line.is_empty(), "the other tab starts clear");
    typed(&mut a, "second tab words");
    to_tab(&mut a, 0);
    assert_eq!(a.line.text(), "half a thought");
    to_tab(&mut a, 1);
    assert_eq!(a.line.text(), "second tab words");
}

#[test]
fn a_reply_waits_with_its_tab_and_a_sent_line_leaves_nothing_behind() {
    let mut a = app();
    a.focus = 0;
    a.reply = Some(("m1".into(), "bob".into()));
    typed(&mut a, "hi bob");
    to_tab(&mut a, 1);
    assert!(a.reply.is_none(), "the other tab has no reply pending");
    to_tab(&mut a, 0);
    assert_eq!(a.reply.as_ref().map(|r| r.0.as_str()), Some("m1"));
    // sent: the box is empty, so going away and back finds nothing parked
    a.line.accept();
    a.reply = None;
    to_tab(&mut a, 1);
    to_tab(&mut a, 0);
    assert!(a.line.is_empty() && a.reply.is_none());
    assert!(a.drafts.is_empty());
}

#[test]
fn a_closed_tab_takes_its_draft_with_it() {
    let mut a = app();
    a.focus = 1;
    typed(&mut a, "never sent");
    to_tab(&mut a, 0);
    assert_eq!(a.drafts.len(), 1, "parked while its tab is open");
    // the second tab is closed the way a person closes it (`/part`, from another tab) and another opens
    a.mode = InputMode::Normal;
    press(&mut a, KeyCode::Char('i'));
    for c in "/part kick:kripp".chars() {
        press(&mut a, KeyCode::Char(c));
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.channels.len(), 1, "the tab is closed");
    crate::input::open_channel(&mut a, "third");
    assert_eq!(a.channels.len(), 2);
    a.mode = InputMode::Normal;
    to_tab(&mut a, 0);
    typed(&mut a, "y");
    to_tab(&mut a, 1);
    assert!(
        a.line.is_empty(),
        "the closed tab's words did not move to a new tab"
    );
    assert_eq!(a.drafts.len(), 1, "only the open tab's draft is kept");
}
