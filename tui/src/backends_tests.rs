//! the picture backend follows the client tmux shows. one running app, a foot window and a tty (the
//! linux console) taking turns as the client: whichever is current gets its pictures, and the backend it
//! needs is built the first time it is there, not at every frame and not only at the start.

use super::*;
use crate::draw::emote_mode;
use crate::emote::fbdev::MemDev;
use crate::emote::fbpack::{test_format, Format};
use crate::layout::EmoteMode;
use crate::tmuxenv::pretend_client;
use crate::zebra::Under;
use std::cell::Cell;
use std::sync::Arc;

const FOOT: (&str, &str) = ("foot", "/dev/pts/4");
const TTY: (&str, &str) = ("linux", "/dev/tty2");

/// a framebuffer on memory.
fn fb() -> FbEmotes {
    let fmt = Format {
        xres: 40 * 8,
        yres: 10 * 16,
        line_len: 40 * 8 * 4,
        ..test_format(4)
    };
    let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
    FbEmotes::test(dev, fmt, 8, 16)
}

/// a sixel store inside tmux, as a foot window gets it.
fn store() -> EmoteStore {
    EmoteStore::test_store(8, 16).test_in_tmux()
}

/// the word for what draws now.
fn mode(a: &App) -> &'static str {
    match emote_mode(a) {
        EmoteMode::Term(_) => "term",
        EmoteMode::Fb(_) => "fb",
        EmoteMode::Text => "text",
    }
}

/// [`follow_with`] with builders that count their calls and hand out a backend each time.
fn follow_counting(a: &mut App, tried: &mut Option<u32>, made: &Cell<(u32, u32)>) -> bool {
    follow_with(
        a,
        tried,
        || {
            made.set((made.get().0 + 1, made.get().1));
            Some(store())
        },
        || {
            made.set((made.get().0, made.get().1 + 1));
            Some(fb())
        },
    )
}

/// started in foot (a store, no framebuffer), then attached on a tty: the framebuffer is opened for it.
#[test]
fn started_in_foot_then_attached_on_a_tty_the_console_gets_its_pictures() {
    let mut a = crate::special::tests::app();
    a.store = Some(store());
    let (mut tried, made) = (None, Cell::new((0, 0)));
    let _foot = pretend_client(FOOT.0, FOOT.1);
    assert_eq!(mode(&a), "term");
    assert!(
        !follow_counting(&mut a, &mut tried, &made),
        "foot has its store"
    );
    // the tty becomes the client: no framebuffer yet, so names, never a sixel the console cannot draw
    let _tty = pretend_client(TTY.0, TTY.1);
    assert_eq!(mode(&a), "text");
    assert!(
        follow_counting(&mut a, &mut tried, &made),
        "a backend was built"
    );
    assert_eq!(made.get(), (0, 1), "the framebuffer, once");
    assert_eq!(mode(&a), "fb");
    // the same client again: nothing is tried
    assert!(!follow_counting(&mut a, &mut tried, &made));
    // back to foot and to the tty: both are there, nothing is built again
    let _foot = pretend_client(FOOT.0, FOOT.1);
    assert_eq!(mode(&a), "term");
    assert!(!follow_counting(&mut a, &mut tried, &made));
    let _tty = pretend_client(TTY.0, TTY.1);
    assert_eq!(mode(&a), "fb");
    assert!(!follow_counting(&mut a, &mut tried, &made));
    assert_eq!(made.get(), (0, 1));
}

/// started on a tty (a framebuffer, no store), then attached in foot: the store is built for it.
#[test]
fn started_on_a_tty_then_attached_in_foot_foot_gets_its_pictures() {
    let mut a = crate::special::tests::app();
    a.fb = Some(fb());
    let (mut tried, made) = (None, Cell::new((0, 0)));
    let _tty = pretend_client(TTY.0, TTY.1);
    assert_eq!(mode(&a), "fb");
    assert!(
        !follow_counting(&mut a, &mut tried, &made),
        "the tty has its framebuffer"
    );
    // foot becomes the client: names until its store is built, then pictures
    let _foot = pretend_client(FOOT.0, FOOT.1);
    assert_eq!(mode(&a), "text");
    assert!(follow_counting(&mut a, &mut tried, &made));
    assert_eq!(made.get(), (1, 0), "the store, once");
    assert_eq!(mode(&a), "term");
    assert!(!follow_counting(&mut a, &mut tried, &made));
    // and the tty gets its pixels straight back
    let _tty = pretend_client(TTY.0, TTY.1);
    assert_eq!(mode(&a), "fb");
    assert!(!follow_counting(&mut a, &mut tried, &made));
    assert_eq!(made.get(), (1, 0));
}

/// both clients attached at once: the current one (tmux's most recently active) is the one drawn for, in
/// either order, and what is asked of the loaders is asked of that backend only.
#[test]
fn with_both_clients_attached_the_current_one_is_drawn_for() {
    let mut a = crate::special::tests::app();
    a.store = Some(store());
    a.fb = Some(fb());
    // foot is current
    let _foot = pretend_client(FOOT.0, FOOT.1);
    assert_eq!(mode(&a), "term");
    request(&mut a.store, &a.fb, "k_foot");
    assert!(a.store.as_ref().unwrap().test_asked("k_foot"));
    assert_eq!(a.fb.as_ref().unwrap().test_cached(), 0);
    // the tty is current (a key was pressed there): the framebuffer is asked, the store is not
    let _tty = pretend_client(TTY.0, TTY.1);
    assert_eq!(mode(&a), "fb");
    request(&mut a.store, &a.fb, "k_tty");
    assert!(!a.store.as_ref().unwrap().test_asked("k_tty"));
    assert_eq!(a.fb.as_ref().unwrap().test_cached(), 1);
    // and a stripe is flattened only for the one that cannot blend it
    assert_eq!(Under::Stripe.for_loader(&a.store, &a.fb), Under::Stripe);
    let _foot = pretend_client(FOOT.0, FOOT.1);
    assert_eq!(Under::Stripe.for_loader(&a.store, &a.fb), Under::Black);
}

/// both built and the store's own check still says "usable" (it is read every couple of seconds): a console
/// client is drawn for at once, never sent sixels for the seconds that check lags behind.
#[test]
fn a_console_client_is_never_sent_sixels_while_the_stores_own_check_lags() {
    let mut a = crate::special::tests::app();
    a.store = Some(store());
    assert!(a.store.as_ref().unwrap().usable());
    let _tty = pretend_client(TTY.0, TTY.1);
    assert_eq!(mode(&a), "text", "no framebuffer to draw into");
    a.fb = Some(fb());
    assert_eq!(mode(&a), "fb");
}

/// a backend that could not be built is not tried again until the client moves: opening a framebuffer and
/// probing a terminal fork tmux, and the loop passes here every frame.
#[test]
fn a_failed_try_waits_for_the_client_to_move_again() {
    let mut a = crate::special::tests::app();
    a.store = Some(store());
    let tried_n = Cell::new(0);
    let mut tried = None;
    let _tty = pretend_client(TTY.0, TTY.1);
    for _ in 0..50 {
        let built = follow_with(
            &mut a,
            &mut tried,
            || unreachable!("the store is there"),
            || {
                tried_n.set(tried_n.get() + 1);
                None
            },
        );
        assert!(!built);
    }
    assert_eq!(
        tried_n.get(),
        1,
        "one try for this client, not one per frame"
    );
    let _again = pretend_client("linux", "/dev/tty3");
    follow_with(
        &mut a,
        &mut tried,
        || None,
        || {
            tried_n.set(tried_n.get() + 1);
            None
        },
    );
    assert_eq!(tried_n.get(), 2, "another client, another try");
}

/// outside tmux nothing moves: no client, no try.
#[test]
fn outside_tmux_nothing_is_built_behind_the_apps_back() {
    let mut a = crate::special::tests::app();
    let mut tried = None;
    let built = follow_with(
        &mut a,
        &mut tried,
        || unreachable!("no tmux, no client"),
        || unreachable!("no tmux, no client"),
    );
    assert!(!built);
}
