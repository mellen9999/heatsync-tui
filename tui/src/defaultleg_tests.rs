//! where an untouched tab's first line goes when no heatsync login is in hand: only to a feed something here
//! can send on. a tab on twitch + kick (+ youtube) with only a kick sign-in sends to kick, never bounces off
//! twitch first.

use super::*;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

const NO_TWITCH: &str = "input.status_no_login_twitch";

/// a signed-out twitch + kick + youtube tab (`x_7`, `x_7`, `vid1`), the relay socket up but carrying no chat
/// (no HEATSYNC_TOKEN). `twitch` / `kick`: the sign-ins made on this machine. youtube is live, as a stream
/// the person has open often is, so a default picked by liveness would land there.
fn tab(
    twitch: bool,
    kick: bool,
) -> (
    App,
    Receiver<crate::twitch::Ask>,
    Receiver<crate::kick::Send>,
) {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.out = Some(channel().0);
    let (ttx, trx) = channel();
    let (ktx, krx) = channel();
    a.twitch_tx = twitch.then_some(ttx);
    a.kick_tx = kick.then_some(ktx);
    a.channels[0].extra = vec![
        (Platform::Kick, "x_7".into()),
        (Platform::Youtube, "vid1".into()),
    ];
    a.streams
        .seed_live([(Platform::Youtube, "vid1".to_string())]);
    a.focus = 0;
    a.mode = InputMode::Insert;
    (a, trx, krx)
}

fn say(a: &mut App, text: &str) {
    a.line.replace_range(0, a.line.text().chars().count(), text);
    send_focused(a);
}

fn goes_to(a: &App) -> Vec<Platform> {
    legs_here(a, &a.channels[0], None)
        .iter()
        .map(|l| l.0)
        .collect()
}

fn press(a: &mut App, c: char) {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT));
}

// kx-tui-default-leg: only a kick sign-in, an untouched tab: the first line goes to kick
#[test]
fn a_kick_sign_in_alone_sends_the_untouched_tab_to_kick() {
    let (mut a, trx, krx) = tab(false, true);
    assert_eq!(goes_to(&a), vec![Platform::Kick]);
    say(&mut a, "hello");
    assert_eq!(krx.try_iter().count(), 1);
    assert_eq!(trx.try_iter().count(), 0);
    assert_ne!(a.status.as_deref(), Some(tr(NO_TWITCH)));
}

#[test]
fn a_twitch_sign_in_alone_sends_the_untouched_tab_to_twitch() {
    let (mut a, trx, krx) = tab(true, false);
    assert_eq!(goes_to(&a), vec![Platform::Twitch]);
    say(&mut a, "hello");
    assert_eq!(trx.try_iter().count(), 1);
    assert_eq!(krx.try_iter().count(), 0);
}

// both sign-ins: neither sits out, so the default is the first live one that can send (twitch), and youtube,
// which sends only through an account, is never in the send; choosing kick too sends to both
#[test]
fn both_sign_ins_keep_both_feeds_and_youtube_never_joins() {
    let (mut a, trx, krx) = tab(true, true);
    assert_eq!(goes_to(&a), vec![Platform::Twitch]);
    press(&mut a, 'k');
    assert_eq!(goes_to(&a), vec![Platform::Twitch, Platform::Kick]);
    say(&mut a, "hello");
    assert_eq!((trx.try_iter().count(), krx.try_iter().count()), (1, 1));
}

// nothing here can send: the line still goes to the first feed, and says how to log in
#[test]
fn with_no_sign_in_at_all_the_line_says_how_to_log_in() {
    let (mut a, trx, krx) = tab(false, false);
    assert!(crate::input::sits_out(&a).is_empty(), "nothing sits out");
    assert_eq!(
        goes_to(&a),
        vec![Platform::Youtube],
        "as ever: the live one"
    );
    say(&mut a, "hello");
    assert_eq!((trx.try_iter().count(), krx.try_iter().count()), (0, 0));
    assert!(a.status.is_some());
}

// a feed picked by hand is honoured: it still goes alone when chosen alone (and says how to log in), and a
// feed with no sign-in sits out beside a chosen one that can send
#[test]
fn a_feed_picked_by_hand_is_still_honoured() {
    let (mut a, trx, krx) = tab(false, true);
    press(&mut a, 't');
    assert_eq!(
        goes_to(&a),
        vec![Platform::Kick],
        "twitch sits out beside kick"
    );
    press(&mut a, 'k');
    assert_eq!(goes_to(&a), vec![Platform::Twitch], "chosen alone: it goes");
    say(&mut a, "hello");
    assert_eq!((trx.try_iter().count(), krx.try_iter().count()), (0, 0));
    assert_eq!(a.status.as_deref(), Some(tr(NO_TWITCH)));

    let (mut a, trx, krx) = tab(true, true);
    handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('n'),
            crossterm::event::KeyModifiers::CONTROL,
        ),
    );
    assert_eq!(goes_to(&a), vec![Platform::Kick], "ctrl-n steps to kick");
    say(&mut a, "hello");
    assert_eq!((trx.try_iter().count(), krx.try_iter().count()), (0, 1));
}

// a heatsync login is what it was: every feed can send, nothing sits out
#[test]
fn a_heatsync_login_leaves_every_feed_in() {
    let (mut a, ..) = tab(false, false);
    a.hs = Some(crate::hsauth::testkit::client(
        &crate::hsauth::testkit::Fake::new(Vec::new()),
    ));
    assert!(crate::input::sits_out(&a).is_empty());
}
