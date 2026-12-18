//! the box's vi keys that were missing (`.` `ctrl-r` `~` `s` `S`), driven through the real key path:
//! the same keys the person presses reach the editor, and nothing else in the app takes them.

use super::handle_key;
use crate::app::{App, InputMode};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn typed(a: &mut App, keys: &str) {
    for c in keys.chars() {
        let k = match c {
            '\u{1b}' => KeyCode::Esc,
            c => KeyCode::Char(c),
        };
        handle_key(a, KeyEvent::new(k, KeyModifiers::NONE));
    }
}

fn box_with(text: &str) -> App {
    let mut a = app();
    a.mode = InputMode::Insert;
    typed(&mut a, text);
    typed(&mut a, "\u{1b}0");
    assert_eq!(
        a.mode,
        InputMode::Insert,
        "the first esc is the box's own normal mode"
    );
    a
}

#[test]
fn dot_repeats_the_last_change_in_the_box() {
    let mut a = box_with("abcdef");
    typed(&mut a, "x..");
    assert_eq!(a.line.text(), "def");
}

#[test]
fn ctrl_r_redoes_what_u_undid() {
    let mut a = box_with("abc");
    typed(&mut a, "xu");
    assert_eq!(a.line.text(), "abc");
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
    );
    assert_eq!(a.line.text(), "bc");
}

#[test]
fn tilde_s_and_big_s_edit_the_box() {
    let mut a = box_with("hello");
    typed(&mut a, "3~");
    assert_eq!(a.line.text(), "HELlo");
    typed(&mut a, "0sj\u{1b}");
    assert_eq!(a.line.text(), "jELlo");
    typed(&mut a, "Sok\u{1b}");
    assert_eq!(a.line.text(), "ok");
}
