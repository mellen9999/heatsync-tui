//! a line automod holds is held, not refused: it stays marked, the words stay out of the box
//! (it may still post, and sending it again would post it twice), a mod letting it through
//! says so, and ten minutes of nothing says it was not posted.

use super::*;
use heatsync_core::i18n::tr;
use heatsync_core::{proto, SendMark};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

const WORDS: &str = "hello automod";

/// the sender's receiver is returned: dropped, the send would fail and no stand-in would stand.
fn solo() -> (
    App,
    Sender<crate::twitch::Note>,
    Receiver<crate::twitch::Ask>,
) {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    let (ttx, trx) = channel();
    a.twitch_tx = Some(ttx);
    let (ntx, nrx) = channel();
    a.twitch_notes = Some(nrx);
    a.focus = 0;
    a.mode = InputMode::Insert;
    a.me = vec!["me_tw".into()];
    a.line.replace_range(0, 0, WORDS);
    send_focused(&mut a);
    (a, ntx, trx)
}

fn note(a: &mut App, tx: &Sender<crate::twitch::Note>, id: &str) {
    let line = format!("@msg-id={id} :tmi.twitch.tv NOTICE #x_7 :automod says so");
    tx.send(crate::twitch::classify_notice(&line).expect("a notice"))
        .unwrap();
    crate::feed::drain_twitch(a);
}

fn echo(a: &mut App) {
    let raw = format!(
        r#"{{"type":"irc:message","channel":"x_7","message":{{"username":"me_tw","content":"{WORDS}","id":"t1"}}}}"#
    );
    let proto::Event::Chat(l) = proto::parse(&raw) else {
        panic!("not a chat line")
    };
    crate::feed::deliver(a, l, 1);
}

fn mark(a: &App) -> Option<SendMark> {
    a.channels[0]
        .messages
        .back()
        .and_then(|m| m.extra.send.clone())
}

#[test]
fn a_held_line_says_it_is_held_and_its_words_stay_out_of_the_box() {
    let (mut a, tx, _trx) = solo();
    assert_eq!(mark(&a), Some(SendMark::Pending));
    note(&mut a, &tx, "msg_rejected");
    assert_eq!(mark(&a), Some(SendMark::Held));
    assert!(a.line.is_empty(), "sending it again would post it twice");
    assert_eq!(a.status.as_deref(), Some(tr("input.notice_msg_rejected")));
    assert_eq!(
        a.channels[0].messages.len(),
        1,
        "no second row for the notice"
    );
}

#[test]
fn a_line_automod_blocks_outright_is_still_a_refusal_and_goes_back_to_the_box() {
    let (mut a, tx, _trx) = solo();
    note(&mut a, &tx, "msg_rejected_mandatory");
    assert!(matches!(mark(&a), Some(SendMark::Refused(_))));
    assert_eq!(a.line.text(), WORDS);
}

#[test]
fn a_mod_letting_it_through_settles_the_row_and_says_so() {
    let (mut a, tx, _trx) = solo();
    note(&mut a, &tx, "msg_rejected");
    a.status = None;
    echo(&mut a);
    assert_eq!(
        a.channels[0].messages.len(),
        1,
        "the echo takes the stand-in's place"
    );
    assert_eq!(mark(&a), None);
    assert_eq!(a.status.as_deref(), Some(tr("send.held_through")));
}

#[test]
fn a_plain_echo_says_nothing_of_automod() {
    let (mut a, _tx, _trx) = solo();
    a.status = None;
    echo(&mut a);
    assert_eq!(mark(&a), None);
    assert_eq!(a.status, None);
}

#[test]
fn ten_minutes_of_nothing_means_it_was_not_posted_and_a_short_wait_does_not() {
    let (mut a, tx, _trx) = solo();
    note(&mut a, &tx, "msg_rejected");
    let at = a.channels[0].messages[0].extra.ts;
    assert!(!crate::sendmark::lapse(
        &mut a.channels[0],
        at + crate::sendmark::HOLD_SECS - 1
    ));
    assert_eq!(
        mark(&a),
        Some(SendMark::Held),
        "held lines are not 'unconfirmed' at 20s"
    );
    assert!(crate::sendmark::lapse(
        &mut a.channels[0],
        at + crate::sendmark::HOLD_SECS
    ));
    assert_eq!(
        mark(&a),
        Some(SendMark::Refused(tr("send.held_lapsed").into()))
    );
}

#[test]
fn a_hold_with_no_line_of_mine_waiting_is_just_said() {
    let mut a = crate::special::tests::app();
    let (tx, rx) = channel();
    a.twitch_notes = Some(rx);
    note(&mut a, &tx, "msg_rejected");
    let row = a.channels[0].messages.back().expect("the note row");
    assert!(row.extra.local);
    assert_eq!(
        row.note.as_ref().map(|n| n.what.as_str()),
        Some(tr("input.notice_msg_rejected"))
    );
    assert_eq!(a.status, None, "the row says it: nothing by the box too");
}

#[test]
fn one_feed_held_among_several_names_that_feed_and_is_not_a_refusal() {
    use heatsync_core::SendLeg;
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "me_tw", WORDS, 1);
    let leg = |p, mark| SendLeg {
        platform: p,
        channel: "x_7".into(),
        user: "me".into(),
        mark,
    };
    m.extra.send_legs = vec![
        leg(Platform::Twitch, Some(SendMark::Held)),
        leg(Platform::Kick, None),
    ];
    crate::sendfan::refresh(&mut m);
    assert_eq!(m.extra.send, Some(SendMark::Held));
    assert_eq!(
        m.extra.send_note,
        format!("twitch: {}", tr("input.notice_msg_rejected"))
    );
}

#[test]
fn two_feeds_on_one_platform_are_named_by_room_in_the_row_note() {
    use heatsync_core::SendLeg;
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "me_tw", WORDS, 1);
    let leg = |p, room: &str, mark| SendLeg {
        platform: p,
        channel: room.into(),
        user: "me".into(),
        mark,
    };
    m.extra.send_legs = vec![
        leg(Platform::Twitch, "x_7", Some(SendMark::Pending)),
        leg(Platform::Twitch, "poke", Some(SendMark::Pending)),
        leg(Platform::Kick, "x_7", None),
    ];
    crate::sendfan::refresh(&mut m);
    assert_eq!(m.extra.send_note, "out on twitch:x_7+twitch:poke");
    m.extra.send_legs[1].mark = Some(SendMark::Refused("slow mode".into()));
    crate::sendfan::refresh(&mut m);
    let Some(SendMark::Refused(why)) = &m.extra.send else {
        panic!("a refusal")
    };
    assert!(
        why.contains("twitch:poke") && !why.contains("twitch refused"),
        "{why}"
    );
}
