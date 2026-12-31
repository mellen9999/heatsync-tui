//! an animated emote typed in the message box moves exactly as it does in a chat row: the box draws through
//! the same picture path (`draw_planned`), so it reads the same frame clock and the same animate_emotes switch
//! (`emote::switch::still`). with animation on, the frame the box writes changes as the clock moves and the
//! loop is told when the next flip is due; with it off, the box holds the first frame and asks for no wake-ups.

use crate::app::{App, InputMode};
use crate::emote::render::EmoteStore;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::key::{KeyCode, KeyEvent};
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;

const W: u16 = 40;
const H: u16 = 8;

fn app() -> App {
    let kappa = Emote {
        name: "Kappa".into(),
        url: "u/Kappa".into(),
        provider: "7tv".into(),
        id: "Kappa".into(),
        animated: true,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    };
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([kappa]).into();
    a.line.focus();
    for c in "Kappa ".chars() {
        a.line.key(KeyEvent::bare(KeyCode::Char(c)));
    }
    // two frames of 100ms each, a different colour apiece
    let mut store = EmoteStore::test_store(8, 16).test_flattening();
    store.test_ready_sixel("u/Kappa", &[100, 100]);
    store.begin_frame();
    a.store = Some(store);
    a
}

/// the box drawn with the animation clock at `ms`: the sixel bytes written after the text, and whether the
/// loop was told a flip is due.
fn at(a: &App, ms: u64) -> (Vec<u8>, bool) {
    let store = a.store.as_ref().unwrap();
    store.test_clock(ms);
    store.begin_frame();
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let mut out = Vec::new();
    store.blit(Rect::new(0, 0, W, H), &mut out).unwrap();
    (out, store.next_flip_in().is_some())
}

#[test]
fn an_animated_emote_in_the_box_changes_frame_with_the_clock() {
    crate::emote::switch::set_still(false);
    let a = app();
    let (first, due) = at(&a, 0);
    let (second, _) = at(&a, 150);
    assert!(!first.is_empty(), "the box drew a picture");
    assert_ne!(first, second, "the second frame is another picture");
    assert!(due, "the loop is told when the next frame is due");
}

#[test]
fn with_animations_off_the_box_holds_the_first_frame_and_schedules_nothing() {
    crate::emote::switch::set_still(false);
    let (frame0, _) = at(&app(), 0);
    crate::emote::switch::set_still(true);
    let a = app();
    let (first, due) = at(&a, 0);
    // the clock moves on: a picture that did not change frame is not written again
    let (later, due_later) = at(&a, 150);
    crate::emote::switch::set_still(false);
    assert!(!first.is_empty(), "the box drew a picture");
    assert_eq!(first, frame0, "it is the first frame");
    assert!(
        later.is_empty(),
        "the clock moves and the picture is not drawn again"
    );
    assert!(
        !due && !due_later,
        "nothing wakes the loop for a held picture"
    );
}
