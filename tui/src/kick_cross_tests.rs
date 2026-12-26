//! kick against twitch and youtube with no heatsync login: the only logins are the ones made to send (a kick token on
//! `kick_tx`, twitch's own sender on `twitch_tx`). what a merged tab sends, where a reply to the other platform's
//! line goes, which names ping. cells that fail are `#[ignore]`d with the gap id of the matrix (`kx-tui-*`).

use crate::app::{App, InputMode};
use crate::input::{legs_here, send_focused};
use heatsync_core::Platform;
use std::sync::mpsc::{channel, Receiver};

/// a twitch tab with a kick channel merged in (x_7 + kick x_7), signed OUT (no `hs`, no `out`), nothing live
fn merged() -> App {
    let mut a = crate::special::tests::app();
    // the feed is up (a send waits on it); no heatsync login, no extension relay
    a.feed = crate::app::Feed::Live {
        rx: channel().1,
        start: std::time::Instant::now(),
        connected: true,
    };
    a.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
    a.focus = 0;
    a.mode = InputMode::Insert;
    a
}

fn typed(a: &mut App, text: &str) {
    a.line.replace_range(0, a.line.text().chars().count(), text);
}

fn says(rx: &Receiver<crate::kick::Send>) -> Vec<(String, String, bool)> {
    rx.try_iter()
        .map(|(chan, text, reply, _)| (chan, text, reply.is_some()))
        .collect()
}

/// a kick sign-in held on this device: the direct sender is up, the channel for twitch is not
fn kick_only(a: &mut App) -> Receiver<crate::kick::Send> {
    let (tx, rx) = channel();
    a.kick_tx = Some(tx);
    rx
}

fn platforms(a: &App) -> Vec<Platform> {
    legs_here(a, &a.channels[0], None)
        .iter()
        .map(|l| l.0)
        .collect()
}

#[test]
fn a_chosen_kick_leg_takes_the_line_with_only_a_kick_sign_in() {
    let mut a = merged();
    let rx = kick_only(&mut a);
    assert!(a.channels[0].toggle_send("kick", true, &[], &|_, _| false));
    assert!(a.channels[0].toggle_send("twitch", false, &[], &|_, _| false));
    typed(&mut a, "hello kick");
    send_focused(&mut a);
    assert_eq!(
        says(&rx),
        [("x_7".to_owned(), "hello kick".to_owned(), false)],
        "status {:?} line {:?}",
        a.status,
        a.line.text()
    );
}

/// an untouched tab: kick's own sign-in is the only one on this device, the line should not be sent to twitch
#[test]
#[ignore = "gap kx-tui-default-leg: legs_here skips only feeds a heatsync send found unlinked (feed.rs), a device sign-in is never consulted, so the default leg is twitch"]
fn an_untouched_merged_tab_sends_to_the_one_platform_you_are_signed_in_on() {
    let mut a = merged();
    let rx = kick_only(&mut a);
    assert_eq!(platforms(&a), [Platform::Kick]);
    typed(&mut a, "hello");
    send_focused(&mut a);
    assert_eq!(
        says(&rx).len(),
        1,
        "the first line goes, it does not bounce off twitch"
    );
}

#[test]
fn a_reply_to_a_kick_line_goes_to_kick_as_a_reply_and_a_twitch_reply_never_threads_on_kick() {
    let mut a = merged();
    let rx = kick_only(&mut a);
    let mut m = crate::sendmark::stand_in(Platform::Kick, "x_7", "bob", "hey", 1);
    m.extra.send = None;
    m.id = Some("kid1".into());
    a.channels[0].messages.push_back(m);
    a.reply = Some(("kid1".into(), "bob".into()));
    typed(&mut a, "yes");
    send_focused(&mut a);
    let got = says(&rx);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].2, "kick threads the reply: {got:?}");
}

#[test]
fn a_kick_sign_in_name_pings_from_a_twitch_line_in_the_tab() {
    let a = merged();
    let me = vec!["kickme".to_string()];
    assert!(heatsync_core::mention::names_any("gg @kickme nice", &me));
    assert!(!heatsync_core::mention::names_any("gg @kickmeister", &me));
    let _ = a;
}

/// youtube is account-only (no anonymous door on the server): with only a kick sign-in, a line aimed at the youtube leg
/// alone is not handed to kick, and a whisper typed at a youtube chatter is no chat line anywhere
#[test]
fn a_line_aimed_at_youtube_alone_is_not_handed_to_kick_and_a_whisper_to_a_chatter_sends_nothing() {
    let mut a = merged();
    a.channels[0].extra.push((Platform::Youtube, "@abc".into()));
    let rx = kick_only(&mut a);
    assert!(a.channels[0].toggle_send("youtube", true, &[], &|_, _| false));
    assert!(a.channels[0].toggle_send("twitch", false, &[], &|_, _| false));
    typed(&mut a, "hello yt");
    send_focused(&mut a);
    assert!(says(&rx).is_empty(), "kick was not chosen: {:?}", says(&rx));
    typed(&mut a, "/w @ytbob hi");
    send_focused(&mut a);
    assert!(says(&rx).is_empty());
}
