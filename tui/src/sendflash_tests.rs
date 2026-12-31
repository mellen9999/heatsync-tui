//! a line you just sent draws the same pictures when its echo takes the stand-in's place: the same
//! stacks, each under the same key, so nothing is asked of the loader twice and no picture goes back
//! to its word for a frame while the other one loads (mobile site, 12-31: "when i send a message with an
//! emote the emote flashes once").

use super::*;
use crate::input::send_focused;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::proto;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

fn em(name: &str, url: &str, provider: &str, id: &str) -> Emote {
    let mut e = heatsync_core::emote::msg_ref(name, url, provider, false).unwrap();
    e.id = id.into();
    e
}

/// a twitch tab `x_7` whose room has PogU (7tv) and whose globals have Kappa, the way the catalog serves it
/// (the 1.0 picture), and a twitch login made here.
fn app() -> (App, Receiver<crate::twitch::Ask>) {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    let kappa = em(
        "Kappa",
        "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0",
        "twitch",
        "25",
    );
    a.emotes[0] = EmoteSet::from_list([
        em(
            "PogU",
            "https://cdn.7tv.app/emote/01F6X47D7G0000374S98XE8M01/1x.webp",
            "7tv",
            "PogU",
        ),
        kappa,
    ])
    .into();
    let (ttx, trx) = channel();
    a.twitch_tx = Some(ttx);
    a.me = vec!["me_tw".into()];
    a.me_twitch = vec!["me_tw".into()];
    a.focus = 0;
    a.mode = InputMode::Insert;
    (a, trx)
}

fn say(a: &mut App, text: &str) {
    a.line.replace_range(0, a.line.text().chars().count(), text);
    send_focused(a);
}

/// the pictures the newest row of tab 0 asks for, in order, each by the key the store is asked for.
fn stacks(a: &App) -> Vec<String> {
    let m = a.channels[0].messages.back().expect("a row");
    let mut keys = Vec::new();
    crate::layout::each_stack(&m.text, a.emotes[0].for_row(m), m.refs(), false, |k| {
        keys.push(k.to_string())
    });
    keys
}

/// the twitch echo of your line, as the relay frames it (`tags` = the irc `emotes` tag, empty for none).
fn twitch_echo(a: &mut App, id: &str, text: &str, tags: &str) {
    let raw = format!(
        r#"{{"type":"irc:message","channel":"x_7","message":{{"username":"me_tw","content":"{text}","id":"{id}","emotes":"{tags}"}}}}"#
    );
    let proto::Event::Chat(l) = proto::parse(&raw) else {
        panic!("not a chat line")
    };
    crate::feed::deliver(a, l, 1);
}

#[test]
fn a_room_emote_typed_by_word_keeps_its_picture_through_the_echo() {
    let (mut a, _trx) = app();
    say(&mut a, "gg PogU");
    let before = stacks(&a);
    assert_eq!(before.len(), 1, "the stand-in draws it: {before:?}");
    twitch_echo(&mut a, "t1", "gg PogU", "");
    assert_eq!(a.channels[0].messages.len(), 1, "one row");
    assert_eq!(stacks(&a), before);
}

#[test]
fn a_twitch_global_typed_by_word_keeps_its_picture_through_the_echo() {
    let (mut a, _trx) = app();
    say(&mut a, "test Kappa");
    let before = stacks(&a);
    assert_eq!(before.len(), 1, "the stand-in draws it: {before:?}");
    // twitch's echo names it by id, in its tag
    twitch_echo(&mut a, "t1", "test Kappa", "25:5-9");
    assert_eq!(a.channels[0].messages.len(), 1, "one row");
    assert_eq!(
        stacks(&a),
        before,
        "the echo draws the picture the stand-in drew"
    );
}

/// a line of someone's, said `ago` seconds back, as a replay hands it over (cold, by its own time)
fn old_line(a: &App, who: &str, text: &str, ago: u64) -> heatsync_core::Message {
    let at = crate::clock::now_secs() - ago;
    let mut m =
        crate::sendmark::stand_in(Platform::Twitch, &a.channels[0].name.clone(), who, text, at);
    m.extra.send = None;
    m.extra.mine = who == "me_tw";
    m.id = Some(format!("old-{ago}"));
    m
}

// mellen, mobile site, 12-31: "i tabbed back and sent a msg and it appeared above a line i sent 2m ago". the app after
// a sleep: a line sent from your phone 2m ago comes back in the room's replay once the socket is up again
#[test]
fn a_replay_after_a_sleep_never_lands_below_the_line_you_just_sent() {
    let (mut a, _trx) = app();
    say(&mut a, "back from sleep");
    let line = old_line(&a, "me_tw", "sent from the phone", 120);
    a.channels[0].place_cold(line);
    let line = old_line(&a, "amy", "seen while it slept", 90);
    a.channels[0].place_cold(line);
    let texts: Vec<&str> = a.channels[0]
        .messages
        .iter()
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(
        texts,
        [
            "sent from the phone",
            "seen while it slept",
            "back from sleep"
        ]
    );
}

#[test]
fn a_live_line_after_the_replay_is_still_the_bottom_row() {
    let (mut a, _trx) = app();
    say(&mut a, "back from sleep");
    let line = old_line(&a, "me_tw", "sent from the phone", 120);
    a.channels[0].place_cold(line);
    twitch_echo(&mut a, "t9", "back from sleep", "");
    let texts: Vec<&str> = a.channels[0]
        .messages
        .iter()
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(texts, ["sent from the phone", "back from sleep"]);
}
