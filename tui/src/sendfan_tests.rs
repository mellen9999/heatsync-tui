//! the several-feed send, driven the way a person drives it: type, enter, then the feeds answer
//! in every order. a merged tab is one twitch + one kick room, you chat as `me_tw` / `me_kk`.

use super::*;
use heatsync_core::{proto, SendMark};
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

const WORDS: &str = "test Kappa";

fn merged() -> (App, Receiver<net::Outbound>, Receiver<crate::twitch::Ask>) {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    let (tx, rx) = channel();
    a.out = Some(tx);
    let (ttx, trx) = channel();
    a.twitch_tx = Some(ttx);
    // kick goes out over the relay: a socket that takes chat (a HEATSYNC_TOKEN run)
    a.special.web_token = true;
    a.channels[0].extra = vec![(Platform::Kick, "x_7".into())];
    // the send is to both feeds (an untouched tab sends to one)
    assert!(a.channels[0].toggle_send("kick", true, &[], &|_, _| false));
    a.focus = 0;
    a.mode = InputMode::Insert;
    a.me = vec!["me_tw".into(), "me_kk".into()];
    a.me_twitch = vec!["me_tw".into()];
    a.me_kick = vec!["me_kk".into()];
    (a, rx, trx)
}

fn say(a: &mut App, text: &str) {
    a.line.replace_range(0, a.line.text().chars().count(), text);
    send_focused(a);
}

/// a feed's own copy of a line, as the relay delivers it.
fn echo(a: &mut App, p: Platform, id: &str, user: &str, text: &str) {
    let raw = format!(
        r#"{{"type":"kick-chat-message","data":{{"channel":"x_7","id":"{id}","username":"{user}","content":"{text}"}}}}"#
    );
    let proto::Event::Chat(mut l) = proto::parse(&raw) else {
        panic!("not a chat line")
    };
    l.platform = p;
    crate::feed::deliver(a, l, 1);
}

fn rows(a: &App) -> Vec<&heatsync_core::Message> {
    a.channels[0].messages.iter().collect()
}

fn refuse(a: &mut App, p: Platform, why: &str) {
    a.hs_tx
        .send(crate::hsauth::Note {
            platform: p,
            channel: "x_7".into(),
            text: why.into(),
            sent: false,
            is_send: true,
            used: Vec::new(),
            logged_out: false,
            undo: None,
            link: false,
        })
        .unwrap();
    crate::feed::drain_hs(a);
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Tw,
    Kk,
}

fn play(order: &[Step]) -> App {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    for (n, s) in order.iter().enumerate() {
        match s {
            Step::Tw => echo(&mut a, Platform::Twitch, &format!("t{n}"), "me_tw", WORDS),
            Step::Kk => echo(&mut a, Platform::Kick, &format!("k{n}"), "me_kk", WORDS),
        }
    }
    a
}

#[test]
fn one_send_to_two_feeds_is_one_row_whichever_feed_answers_first() {
    for order in [[Step::Tw, Step::Kk], [Step::Kk, Step::Tw]] {
        let a = play(&order);
        let r = rows(&a);
        assert_eq!(r.len(), 1, "{order:?}: one row");
        assert_eq!(r[0].text, WORDS);
        assert_eq!(r[0].user, "me_tw", "{order:?}: the first leg's name");
        assert_eq!(r[0].platform, Platform::Twitch);
        assert!(
            r[0].id.is_some(),
            "{order:?}: the real line, not the stand-in"
        );
        assert_eq!(r[0].extra.send, None, "{order:?}: everyone answered");
        assert!(r[0].extra.send_legs.is_empty() && r[0].extra.send_note.is_empty());
    }
}

#[test]
fn a_feed_still_out_is_named_on_the_row_and_the_other_feeds_echo_does_not_settle_it() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    let r = rows(&a);
    assert_eq!(r.len(), 1, "stand-in: one row for two feeds");
    assert_eq!(r[0].extra.send, Some(SendMark::Pending));
    assert_eq!(r[0].extra.send_note, "out on twitch+kick");
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    let r = rows(&a);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].id.as_deref(), Some("t1"));
    assert_eq!(r[0].extra.send, Some(SendMark::Pending));
    assert_eq!(r[0].extra.send_note, "out on kick");
}

#[test]
fn a_refusal_on_one_feed_says_which_and_why_on_the_same_row() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    refuse(&mut a, Platform::Kick, "slow mode: wait 30s");
    let r = rows(&a);
    assert_eq!(r.len(), 1, "no second note row");
    assert_eq!(
        r[0].extra.send,
        Some(SendMark::Refused(
            "sent on twitch · refused on kick: slow mode: wait 30s".into()
        ))
    );
}

#[test]
fn alt_enter_sends_only_the_refused_feed_and_it_stays_one_row() {
    let (mut a, rx, trx) = merged();
    say(&mut a, WORDS);
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    refuse(&mut a, Platform::Kick, "slow mode");
    let _ = (rx.try_iter().count(), trx.try_iter().count());
    resend_refused(&mut a);
    let out: Vec<_> = rx.try_iter().collect();
    assert_eq!(out.len(), 1, "kick again");
    assert_eq!(trx.try_iter().count(), 0, "twitch is not posted twice");
    let r = rows(&a);
    assert_eq!(r.len(), 1, "still one row");
    assert_eq!(r[0].extra.send, Some(SendMark::Pending));
    assert_eq!(r[0].extra.send_note, "out on kick");
    echo(&mut a, Platform::Kick, "k2", "me_kk", WORDS);
    let r = rows(&a);
    assert_eq!((r.len(), r[0].extra.send.clone()), (1, None));
}

#[test]
fn alt_enter_on_a_send_where_both_feeds_refused_is_one_row_with_both_out() {
    let (mut a, rx, trx) = merged();
    say(&mut a, WORDS);
    refuse(&mut a, Platform::Twitch, "no");
    refuse(&mut a, Platform::Kick, "no");
    let _ = (rx.try_iter().count(), trx.try_iter().count());
    resend_refused(&mut a);
    assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (1, 1));
    let r = rows(&a);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].extra.send_note, "out on twitch+kick");
}

#[test]
fn someone_elses_identical_words_are_their_own_rows_and_settle_nothing() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    echo(&mut a, Platform::Twitch, "b1", "bob", WORDS);
    echo(&mut a, Platform::Kick, "b2", "bob", WORDS);
    echo(&mut a, Platform::Kick, "b3", "amy", WORDS);
    let r = rows(&a);
    assert_eq!(r.len(), 4, "mine, plus three others");
    assert_eq!(r[0].extra.send, Some(SendMark::Pending), "still out");
    assert_eq!(r[0].extra.send_note, "out on twitch+kick");
}

#[test]
fn a_replayed_echo_is_not_a_second_row() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    echo(&mut a, Platform::Kick, "k1", "me_kk", WORDS);
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    echo(&mut a, Platform::Kick, "k1", "me_kk", WORDS);
    assert_eq!(rows(&a).len(), 1);
}

#[test]
fn a_tab_with_one_feed_sends_one_row_as_before() {
    let (mut a, _rx, _trx) = merged();
    a.channels[0].extra.clear();
    say(&mut a, WORDS);
    let r = rows(&a);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].extra.send, Some(SendMark::Pending));
    assert!(r[0].extra.send_legs.is_empty() && r[0].extra.send_note.is_empty());
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    assert_eq!(rows(&a).len(), 1);
    assert_eq!(rows(&a)[0].extra.send, None);
}

#[test]
fn a_feed_with_no_answer_in_20_seconds_is_named() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    let at = a.channels[0].messages[0].extra.ts + crate::sendmark::TIMEOUT_SECS;
    assert!(crate::sendmark::lapse(&mut a.channels[0], at));
    let r = rows(&a);
    assert_eq!(r[0].extra.send, Some(SendMark::Unconfirmed));
    assert_eq!(r[0].extra.send_note, "no word from kick");
}

#[test]
fn a_feed_with_no_link_leaves_a_plain_single_row() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    assert!(crate::sendmark::retire(
        &mut a.channels[0],
        Platform::Kick,
        "x_7"
    ));
    let r = rows(&a);
    assert_eq!(r.len(), 1);
    assert!(r[0].extra.send_legs.is_empty());
    assert_eq!(r[0].extra.send, Some(SendMark::Pending));
    echo(&mut a, Platform::Twitch, "t1", "me_tw", WORDS);
    assert_eq!(rows(&a).len(), 1);
}

#[test]
fn a_send_note_names_kick_in_full_never_kk() {
    let (mut a, _rx, _trx) = merged();
    say(&mut a, WORDS);
    let note = &rows(&a)[0].extra.send_note;
    assert!(note.contains("kick") && !note.contains("kk"), "{note:?}");
}
