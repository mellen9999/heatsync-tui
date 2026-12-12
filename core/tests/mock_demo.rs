//! what a stranger sees in `heatsync-tui --mock`: invented rooms and people, one merged tab on all
//! three platforms, chat that keeps coming, and the demo's own emotes drawn as pictures.

use heatsync_core::emote::{segments, EmoteSet, Segment};
use heatsync_core::{mock, Channel, NoteKind, Platform};
use std::collections::HashSet;

/// every real streamer, channel or product the old demo or a careless line could name.
const REAL: &[&str] = &[
    "xqc",
    "forsen",
    "nymn",
    "pajlada",
    "supibot",
    "hasanabi",
    "trainwreck",
    "adin",
    "vedal",
    "neuro",
    "lofigirl",
    "lofi girl",
    "ninja",
    "shroud",
    "pokimane",
    "kkona",
    "kappa",
    "pepe",
    "kekw",
    "omegalul",
    "gigachad",
    "monka",
    "copium",
    "twitch.tv",
    "youtube.com",
    "kick.com",
    "elden",
];

fn run(ticks: usize) -> Vec<Channel> {
    let mut c = mock::channels();
    let mut d = mock::Driver::new();
    for _ in 0..ticks {
        d.tick(&mut c);
    }
    c
}

#[test]
fn the_demo_opens_on_one_merged_room_then_a_twitch_room_then_a_kick_room() {
    let c = mock::channels();
    assert_eq!(c.len(), 3);
    assert!(c[0].merged());
    let legs: HashSet<_> = std::iter::once(c[0].platform)
        .chain(c[0].extra.iter().map(|e| e.0))
        .collect();
    assert_eq!(
        legs,
        HashSet::from([Platform::Twitch, Platform::Kick, Platform::Youtube])
    );
    assert!(!c[1].merged() && c[1].platform == Platform::Twitch);
    assert!(!c[2].merged() && c[2].platform == Platform::Kick);
}

#[test]
fn the_first_screen_is_already_talking_on_every_source_of_the_merged_room() {
    let c = mock::channels();
    for ch in &c {
        assert!(ch.messages.len() >= 20, "{} opens full", ch.name);
    }
    let seen: HashSet<_> = c[0].messages.iter().map(|m| m.platform).collect();
    assert_eq!(seen.len(), 3, "a twitch, a kick and a youtube row up front");
    let first: HashSet<_> = c[0].messages.iter().take(3).map(|m| m.platform).collect();
    assert_eq!(first.len(), 3);
}

#[test]
fn the_backlog_and_the_live_chat_name_no_real_person_place_or_emote() {
    let mut all = String::new();
    for ch in run(3000) {
        all.push_str(&ch.name);
        for e in &ch.extra {
            all.push_str(&e.1);
        }
        for m in &ch.messages {
            all.push_str(&format!(
                "{} {} {:?} {}\n",
                m.user,
                m.text,
                m.reply_to,
                m.note.as_ref().map_or("", |n| &n.what)
            ));
        }
    }
    let all = all.to_lowercase();
    for bad in REAL {
        assert!(!all.contains(bad), "the demo names {bad}");
    }
}

#[test]
fn chat_keeps_arriving_at_a_believable_pace() {
    let before = mock::channels();
    // one minute of the demo clock = about 170 ticks of 350ms
    let after = run(170);
    let said = |c: &[Channel], i: usize| c[i].messages.len();
    let first_room_new = after[0].messages.len().min(200) - said(&before, 0);
    assert!(
        (30..=140).contains(&first_room_new),
        "the lead room says {first_room_new} lines a minute"
    );
    for i in 1..3 {
        assert!(
            after[i].messages.len() > before[i].messages.len(),
            "room {i} is quiet"
        );
    }
}

#[test]
fn the_demo_has_replies_a_mention_of_the_viewer_and_event_rows() {
    let c = run(4000);
    let msgs: Vec<_> = c.iter().flat_map(|c| c.messages.iter()).collect();
    assert!(msgs.iter().any(|m| m.reply_to.is_some()), "a reply");
    let at = format!("@{}", mock::VIEWER);
    assert!(
        msgs.iter().any(|m| m.text.contains(&at)),
        "the viewer is named"
    );
    let kinds: HashSet<_> = msgs
        .iter()
        .filter_map(|m| m.note.as_ref())
        .map(|n| matches!(n.kind, NoteKind::Sub | NoteKind::Raid | NoteKind::Redeem))
        .collect();
    assert_eq!(
        kinds,
        HashSet::from([true]),
        "only sub, raid and redeem rows"
    );
    let open = mock::channels();
    assert!(
        open[0].messages.iter().any(|m| m.note.is_some()),
        "an event on the first screen"
    );
    assert!(
        open.iter()
            .all(|c| c.messages.iter().any(|m| m.text.contains(&at))),
        "every room names the viewer on the first screen"
    );
}

#[test]
fn every_demo_emote_word_turns_into_a_picture_and_three_move() {
    let set = EmoteSet::from_list(mock::emotes());
    let list = mock::emotes();
    assert_eq!(list.len(), 10);
    assert_eq!(list.iter().filter(|e| e.animated).count(), 3);
    for e in &list {
        let pics = segments(&e.name, &set)
            .iter()
            .filter(|s| matches!(s, Segment::Stack(_)))
            .count();
        assert_eq!(pics, 1, "{} is a picture", e.name);
        assert!(
            e.url.starts_with("mock:"),
            "{} never leaves the machine",
            e.name
        );
    }
}

#[test]
fn the_demo_emotes_are_invented_names_in_the_hs_family() {
    for e in mock::emotes() {
        assert!(e.name.starts_with("hs"), "{}", e.name);
    }
}

#[test]
fn the_backlog_and_the_drive_are_the_same_every_run() {
    let a: Vec<String> = run(200)[0]
        .messages
        .iter()
        .map(|m| m.text.clone())
        .collect();
    let b: Vec<String> = run(200)[0]
        .messages
        .iter()
        .map(|m| m.text.clone())
        .collect();
    assert_eq!(a, b);
}
