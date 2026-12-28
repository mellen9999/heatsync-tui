//! the wheel over the tab bar: one notch, however many arrows the terminal sends for it, is one tab.

use crate::app::InputMode;
use crate::wheel::Notch;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

fn arrow(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// the app's key path for a run of (ms, key) events: the burst filter, then the real key handler.
/// returns the focused tab after.
fn run(keys: &[(u64, KeyCode)]) -> usize {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Normal;
    for n in 0..6 {
        a.channels.push(heatsync_core::Channel::new(
            &format!("ch{n}"),
            heatsync_core::Platform::Twitch,
            50,
        ));
        a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    }
    a.focus = 2;
    let mut n = Notch::default();
    let t0 = Instant::now();
    for &(ms, code) in keys {
        let k = arrow(code);
        let tabs = a.mode == InputMode::Normal;
        if n.rest_of_burst(&k, tabs, t0 + Duration::from_millis(ms)) {
            continue;
        }
        crate::input::handle_key(&mut a, k);
    }
    a.focus
}

#[test]
fn three_wheel_arrows_in_10ms_move_one_tab() {
    let d = KeyCode::Down;
    assert_eq!(run(&[(0, d), (5, d), (10, d)]), 3);
    let u = KeyCode::Up;
    assert_eq!(run(&[(0, u), (5, u), (10, u)]), 1);
}

#[test]
fn two_notches_200ms_apart_move_two_tabs() {
    let d = KeyCode::Down;
    assert_eq!(
        run(&[(0, d), (4, d), (8, d), (200, d), (204, d), (208, d)]),
        4
    );
}

#[test]
fn a_fast_spin_is_a_tab_a_notch_and_a_turn_around_is_a_tab_back() {
    let (d, u) = (KeyCode::Down, KeyCode::Up);
    assert_eq!(run(&[(0, d), (2, d), (2, d), (40, d), (42, d), (44, d)]), 4);
    assert_eq!(run(&[(0, d), (3, d), (6, u), (9, u)]), 2);
}

#[test]
fn a_held_arrow_key_still_steps_at_its_own_pace() {
    let d = KeyCode::Down;
    assert_eq!(run(&[(0, d), (33, d), (66, d)]), 5);
}

#[test]
fn only_the_tab_keys_are_filtered() {
    let mut n = Notch::default();
    let t = Instant::now();
    let k = arrow(KeyCode::Down);
    // chat scrolling by the cursor keeps every arrow
    assert!(!n.rest_of_burst(&k, false, t));
    assert!(!n.rest_of_burst(&k, false, t));
    // letters are never a wheel
    let j = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
    assert!(!n.rest_of_burst(&j, true, t));
    assert!(!n.rest_of_burst(&j, true, t));
}

#[test]
fn a_wheel_of_the_mouse_on_is_one_tab_a_notch_too() {
    let mut n = Notch::default();
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    assert!(!n.rest_of_wheel(false, true, at(0)));
    assert!(n.rest_of_wheel(false, true, at(6)));
    assert!(!n.rest_of_wheel(false, true, at(200)));
    assert!(!n.rest_of_wheel(true, true, at(205)));
    // off the tab keys the wheel is left alone
    assert!(!n.rest_of_wheel(true, false, at(206)));
    assert!(!n.rest_of_wheel(true, false, at(207)));
}
