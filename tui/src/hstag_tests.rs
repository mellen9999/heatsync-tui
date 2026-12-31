//! the tag before a name: `[T]`/`[K]`/`[Y]` is the chat the line is in, signed in or not; a send to several chats wears
//! the tag of each chat it is known in (`[T][K]`), no `[H]` any more; one
//! message sent to two or more chats (a fan-out, or a row folded from its legs), in the brand orange.

use crate::layout::{layout_message, EmoteMode, Look};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{Channel, Message, Platform};

fn first_row(m: &Message, merged: bool) -> (String, Option<ratatui::style::Style>) {
    let look = Look {
        tag_platform: merged,
        ..Look::default()
    };
    let rows = layout_message(m, &EmoteSet::new(), EmoteMode::Text, 60, &look);
    let spans = &rows[0].line.spans;
    (
        spans.iter().map(|s| s.content.as_ref()).collect(),
        spans
            .iter()
            .find(|s| s.content.starts_with('['))
            .map(|s| s.style),
    )
}

fn tag(m: &Message, merged: bool) -> String {
    first_row(m, merged)
        .0
        .split(' ')
        .next()
        .unwrap_or("")
        .into()
}

/// a line some chat said: no send, no id of a send.
fn plain(p: Platform, id: &str) -> Message {
    let mut m = crate::sendmark::stand_in(p, "x_7", "amy", "gg", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    m.id = Some(id.into());
    m
}

fn fan_out(ch: &mut Channel, to: &[Platform]) {
    for p in to {
        let mut row = crate::sendmark::stand_in(*p, "x_7", "me", "gg", 1);
        row.extra.sent.as_mut().unwrap().id = "tui-1".into();
        ch.system(row);
    }
    crate::sendfan::fold(ch, to.len(), &["me".to_string()]);
}

#[test]
fn a_line_is_the_letter_of_the_chat_it_is_in() {
    for (p, t) in [
        (Platform::Twitch, "[T]"),
        (Platform::Kick, "[K]"),
        (Platform::Youtube, "[Y]"),
    ] {
        assert_eq!(tag(&plain(p, "a"), true), t);
        // a single-chat tab wears no tag
        assert!(!first_row(&plain(p, "a"), false).0.starts_with('['));
    }
}

#[test]
fn one_chat_with_a_send_id_stays_its_platform_letter() {
    let mut ch = Channel::new("x_7", Platform::Twitch, 100);
    ch.system(plain(Platform::Twitch, "t1"));
    ch.filed(Platform::Twitch, "t1", "s-1");
    let row = &ch.messages[0];
    assert!(row.extra.sent.is_some(), "heatsync did name it");
    assert_eq!(tag(row, true), "[T]");
    // sent through heatsync, signed in or not: a stand-in of one leg is its chat's letter too
    let mut own = crate::sendmark::stand_in(Platform::Kick, "x", "me", "gg", 1);
    own.extra.sent.as_mut().unwrap().id = "tui-2".into();
    assert_eq!(tag(&own, true), "[K]");
}

#[test]
fn an_own_fan_out_to_twitch_and_kick_wears_both_marks_at_once_signed_in_or_not() {
    let mut ch = Channel::new("x_7", Platform::Twitch, 100);
    fan_out(&mut ch, &[Platform::Twitch, Platform::Kick]);
    assert_eq!(ch.messages.len(), 1);
    let (text, _) = first_row(&ch.messages[0], true);
    assert!(text.starts_with("[T][K] "), "{text}");
    // the tab reads one chat: it still says so
    assert!(first_row(&ch.messages[0], false).0.starts_with("[T][K] "));
    // a tab whose platform marks are switched off wears none of them
    let off = Look {
        tag_platform: true,
        marks: crate::layout::Marks {
            platform: false,
            ..Default::default()
        },
        ..Look::default()
    };
    let rows = layout_message(&ch.messages[0], &EmoteSet::new(), EmoteMode::Text, 60, &off);
    assert!(!rows[0].line.spans[0].content.starts_with('['));
}

#[test]
fn the_fan_out_keeps_its_marks_after_every_echo_lands() {
    let mut ch = Channel::new("x_7", Platform::Twitch, 100);
    fan_out(&mut ch, &[Platform::Twitch, Platform::Kick]);
    for (k, p) in [Platform::Twitch, Platform::Kick].into_iter().enumerate() {
        let mut echo = plain(p, &format!("e{k}"));
        echo.user = "me".into();
        echo.extra.mine = true;
        crate::sendfan::land(&mut ch.messages[0], k, echo);
    }
    let row = &ch.messages[0];
    assert!(row.extra.send_legs.is_empty(), "a plain line again");
    assert_eq!(tag(row, true), "[T][K]");
}

#[test]
fn one_send_to_two_rooms_of_one_platform_keeps_its_platform_mark() {
    let mut ch = Channel::new("x_7", Platform::Twitch, 100);
    ch.system(plain(Platform::Twitch, "a1"));
    let mut other = plain(Platform::Twitch, "b1");
    other.extra.channel = "other".into();
    ch.system(other);
    ch.filed(Platform::Twitch, "a1", "s-3");
    ch.filed(Platform::Twitch, "b1", "s-3");
    assert_eq!(ch.messages.len(), 1);
    assert_eq!(tag(&ch.messages[0], true), "[T]");
}

#[test]
fn a_seed_that_arrives_after_both_copies_folds_them_into_one_row_wearing_both() {
    let mut ch = Channel::new("x_7", Platform::Twitch, 100);
    ch.system(plain(Platform::Twitch, "t1"));
    ch.system(plain(Platform::Kick, "k1"));
    assert_eq!(tag(&ch.messages[0], true), "[T]");
    assert_eq!(tag(&ch.messages[1], true), "[K]");
    // the server names the twitch copy: one leg seen, still [T]
    ch.filed(Platform::Twitch, "t1", "s-9");
    assert_eq!(tag(&ch.messages[0], true), "[T]");
    // then the kick copy of the same send: one row, two legs
    ch.filed(Platform::Kick, "k1", "s-9");
    assert_eq!(ch.messages.len(), 1);
    assert_eq!(tag(&ch.messages[0], true), "[T][K]");
}

#[test]
fn a_local_note_wears_no_tag_even_when_it_stands_for_two_legs() {
    let mut m = plain(Platform::Twitch, "a");
    m.extra.local = true;
    m.extra.sent = Some(heatsync_core::sendfold::Sent {
        id: "s".into(),
        legs: vec![Platform::Twitch, Platform::Kick],
        copies: Vec::new(),
        told: 0,
        named: 0,
    });
    assert!(!first_row(&m, true).0.starts_with('['));
}

/// one chat's line, named by the server with the chats its send went to.
fn told(ch: &mut Channel, id: &str, sid: &str, legs: u32) {
    ch.filed_legs(Platform::Kick, id, sid, legs);
}

#[test]
fn the_server_counting_two_legs_names_no_chat_so_the_row_wears_the_one_it_was_seen_in() {
    let mut ch = Channel::new("ex_p5", Platform::Kick, 100);
    ch.system(plain(Platform::Kick, "k1"));
    told(&mut ch, "k1", "s-1", 2);
    // the server counts two chats and never names them: the one chat the row was seen in, never a wrong one, in any tab
    assert!(first_row(&ch.messages[0], false).0.starts_with("[K] "));
    assert!(first_row(&ch.messages[0], true).0.starts_with("[K] "));
}

#[test]
fn the_platforms_the_server_names_are_the_marks_of_the_row_in_any_tab() {
    use heatsync_core::sendfold::chat_bit;
    let mut ch = Channel::new("ex_p5", Platform::Kick, 100);
    ch.system(plain(Platform::Kick, "k1"));
    ch.filed_chats(
        Platform::Kick,
        "k1",
        "s-1",
        3,
        chat_bit(Platform::Youtube) | chat_bit(Platform::Twitch) | chat_bit(Platform::Kick),
    );
    assert_eq!(tag(&ch.messages[0], false), "[T][K][Y]");
    assert_eq!(tag(&ch.messages[0], true), "[T][K][Y]");
    // a later copy's word never takes a named chat back
    ch.filed_chats(Platform::Kick, "k1", "s-1", 1, 0);
    assert_eq!(tag(&ch.messages[0], true), "[T][K][Y]");
}

#[test]
fn the_server_saying_one_leg_or_nothing_leaves_the_platform_letter() {
    for legs in [1, 0] {
        let mut ch = Channel::new("ex_p5", Platform::Kick, 100);
        ch.system(plain(Platform::Kick, "k1"));
        told(&mut ch, "k1", "s-1", legs);
        assert_eq!(tag(&ch.messages[0], true), "[K]", "legs {legs}");
        assert!(!first_row(&ch.messages[0], false).0.starts_with('['));
    }
}

#[test]
fn a_re_announce_names_no_chat_either() {
    let mut ch = Channel::new("ex_p5", Platform::Kick, 100);
    ch.system(plain(Platform::Kick, "k1"));
    told(&mut ch, "k1", "s-1", 1);
    assert_eq!(tag(&ch.messages[0], true), "[K]");
    told(&mut ch, "k1", "s-1", 2);
    assert_eq!(
        tag(&ch.messages[0], true),
        "[K]",
        "a count names no second chat"
    );
    told(&mut ch, "k1", "s-1", 1);
    assert_eq!(tag(&ch.messages[0], true), "[K]");
}

#[test]
fn a_line_born_after_the_server_counted_two_legs_wears_the_one_chat_it_was_seen_in() {
    let mut ch = Channel::new("ex_p5", Platform::Kick, 100);
    told(&mut ch, "k1", "s-1", 2);
    let row = ch
        .meet(plain(Platform::Kick, "k1"))
        .expect("a row of its own");
    assert_eq!(tag(&row, true), "[K]");
}

/// a dm or a group dm line lives on heatsync alone: no platform said it, so a merged chat tab that shows a copy of it
/// draws no `[T]`, and the nowhere-drawn `[H]` is not back either. a twitch whisper happened on twitch and keeps its
/// mark. the mentions tab's one mark (its own platform tag) stays one mark.
#[test]
fn a_dm_or_group_line_wears_no_platform_mark_in_a_merged_tab() {
    use heatsync_core::TagKind;
    let row = |kind| {
        crate::special::row(
            Platform::Twitch,
            "bob",
            &None,
            "hi",
            vec![heatsync_core::Tag::new("", kind)],
            0.0,
            None,
            None,
        )
    };
    for kind in [TagKind::Dm, TagKind::Group] {
        let text = first_row(&row(kind), true).0;
        assert!(
            !text.contains("[T]") && !text.contains("[H]"),
            "{kind:?}: {text:?}"
        );
        assert!(text.starts_with("bob"), "{kind:?}: {text:?}");
    }
    // a send folded from two legs is not a dm: it keeps wearing each chat's mark
    assert_eq!(
        first_row(&row(TagKind::Whisper), true).0,
        "[T] bob ► you: hi"
    );
    let mut m = row(TagKind::Dm);
    m.extra.sent = Some(heatsync_core::sendfold::Sent {
        id: "s".into(),
        legs: vec![Platform::Twitch, Platform::Kick],
        copies: Vec::new(),
        told: 0,
        named: 0,
    });
    let text = first_row(&m, true).0;
    assert!(!text.contains("[T]") && !text.contains("[K]"), "{text:?}");
}
