//! restart, reconnect, sleep, lost network: a line typed while the line is down either goes once or is
//! refused where the person can see it. it never waits in a queue to go out later, after they were told
//! it did not arrive and typed it again.

use super::*;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

/// a kick tab whose only way to send is the relay socket (`out`), with that socket `up` or down. the
/// receiver is what the relay thread would read.
fn relay_tab(up: bool) -> (App, Receiver<crate::net::Outbound>) {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: up,
    };
    a.channels
        .push(heatsync_core::Channel::new("vid1", Platform::Youtube, 50));
    let (otx, orx) = channel();
    a.out = Some(otx);
    a.special.web_token = true;
    a.focus = 1;
    a.mode = InputMode::Insert;
    (a, orx)
}

fn say(a: &mut App, text: &str) {
    a.line.replace_range(0, a.line.text().chars().count(), text);
    send_focused(a);
}

fn chats(rx: &Receiver<crate::net::Outbound>) -> usize {
    rx.try_iter()
        .filter(|o| matches!(o, crate::net::Outbound::Chat { .. }))
        .count()
}

#[test]
fn a_line_typed_while_the_relay_socket_is_down_is_refused_and_kept_in_the_box() {
    let (mut a, orx) = relay_tab(false);
    say(&mut a, "are you there");
    assert_eq!(
        chats(&orx),
        0,
        "nothing waits in the socket's queue to go out when it comes back"
    );
    assert_eq!(a.status.as_deref(), Some(tr("hsauth.err_offline")));
    assert_eq!(
        a.line.text(),
        "are you there",
        "the words stay to try again"
    );
    assert!(
        a.channels[0]
            .messages
            .iter()
            .all(|m| m.extra.send.is_none()),
        "no stand-in row claims it went"
    );
}

#[test]
fn the_same_line_goes_once_when_the_socket_is_back() {
    let (mut a, orx) = relay_tab(false);
    say(&mut a, "are you there");
    assert_eq!(chats(&orx), 0);
    // the socket comes back (the feed's `Connected`), and the person sends the words still in the box
    if let Feed::Live { connected, .. } = &mut a.feed {
        *connected = true;
    }
    send_focused(&mut a);
    assert_eq!(chats(&orx), 1, "once");
    send_focused(&mut a);
    assert_eq!(chats(&orx), 0, "an empty box sends nothing more");
}
