//! `--mock` is offline: `o` answers with a fixed list at once, and says nothing about the
//! network.

use super::*;
use crossterm::event::KeyEvent;
use std::time::Duration;

#[test]
fn the_picker_in_the_demo_answers_by_itself_with_a_fixed_list() {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Mock(heatsync_core::mock::Driver::new());
    open_picker(&mut a);
    let f = a
        .pick_rx
        .recv_timeout(Duration::from_millis(200))
        .expect("answered at once, not after a network try");
    assert!(f.error.is_none(), "{:?}", f.error);
    assert!(
        f.entries.iter().any(|e| e.name == "mockstreamer"),
        "a fixed list"
    );
}

/// the demo's own app: its three rooms, its emotes, its viewer.
fn demo() -> App {
    let mut a = crate::special::tests::app();
    a.channels = heatsync_core::mock::channels();
    a.emotes = a
        .channels
        .iter()
        .map(|_| heatsync_core::emote::EmoteSet::from_list(heatsync_core::mock::emotes()).into())
        .collect();
    a.me = vec![heatsync_core::mock::VIEWER.to_string()];
    a.focus = 0;
    a
}

#[test]
fn a_line_typed_in_the_demo_is_your_own_with_its_picture_and_goes_nowhere() {
    use heatsync_core::emote::{segments, Segment};
    let mut a = demo();
    let before = a.channels[0].messages.len();
    for c in "ihello hsFire hsCat".chars() {
        handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(a.channels[0].messages.len(), before + 1);
    let m = a.channels[0].messages.back().unwrap();
    assert_eq!(m.text, "hello hsFire hsCat");
    assert_eq!(m.user, heatsync_core::mock::VIEWER);
    assert!(a.me.iter().any(|n| n == &m.user), "the viewer's own name");
    let pics = segments(&m.text, &a.emotes[0])
        .iter()
        .filter(|s| matches!(s, Segment::Stack(_)))
        .count();
    assert_eq!(pics, 2, "both emotes draw as pictures");
    // nothing was handed to a sender: no relay, no twitch, no kick, no account
    assert!(a.out.is_none() && a.twitch_tx.is_none() && a.kick_tx.is_none() && a.hs.is_none());
    assert!(a.channels[1]
        .messages
        .back()
        .is_none_or(|x| x.text != m.text));
}
