//! the small slash commands that act on this screen: `/lclear`, `/clearsent`.

use super::handle_key;
use crate::app::{App, InputMode};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::tr;
use heatsync_core::Platform;

/// `text` typed into the box and sent.
fn run(a: &mut App, text: &str) {
    a.mode = InputMode::Insert;
    a.line.replace_range(0, a.line.text().chars().count(), text);
    handle_key(a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
}

#[test]
fn clearsent_forgets_what_up_brings_back_and_itself_too() {
    let mut a = app();
    run(&mut a, "/help");
    a.line
        .set_history(["hello".to_string(), "second".to_string()]);
    run(&mut a, "/clearsent");
    assert!(a.line.history().is_empty(), "{:?}", a.line.history());
    assert_eq!(a.status.as_deref(), Some(tr("slash.clearsent_done")));
}

fn with_lines() -> App {
    let mut a = app();
    for t in ["one", "two"] {
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", t, 1);
        m.extra.send = None;
        a.channels[0].record(m, 1);
    }
    a.focus = 0;
    a
}

#[test]
fn lclear_empties_the_tab_on_screen_only_and_says_so() {
    let mut a = with_lines();
    let mut k = crate::sendmark::stand_in(Platform::Kick, "ex_p5", "amy", "kept", 1);
    k.extra.send = None;
    a.channels[1].record(k, 1);
    run(&mut a, "/lclear");
    assert!(a.channels[0].messages.is_empty());
    assert_eq!(
        a.channels[1].messages.len(),
        1,
        "another tab keeps its lines"
    );
    assert_eq!(a.status.as_deref(), Some(tr("slash.lclear_done")));
    assert!(a.line.text().is_empty(), "the command left the box");
    run(&mut a, "/lc");
    assert_eq!(a.status.as_deref(), Some(tr("slash.lclear_none")));
}

#[test]
fn with_no_desktop_watch_plays_nothing_and_says_so_and_p_is_the_same_door() {
    // the tests have no desktop: nothing may be started, whatever is installed
    let mut a = with_lines();
    run(&mut a, "/watch");
    assert_eq!(
        a.status.as_deref(),
        Some("video needs a desktop or the linux console · chat stays here")
    );
    assert!(a.open_rx.try_recv().is_err(), "no player said anything");
    a.status = None;
    a.mode = InputMode::Normal;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
    );
    assert_eq!(
        a.status.as_deref(),
        Some("video needs a desktop or the linux console · chat stays here")
    );
    // a tab that is no channel has no stream
    a.channels[0].kind = heatsync_core::TabKind::Feed;
    run(&mut a, "/watch");
    assert_eq!(a.status.as_deref(), Some(tr("slash.watch_needs_tab")));
}
