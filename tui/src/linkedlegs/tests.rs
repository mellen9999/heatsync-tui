use super::*;
use crate::special::tests::app;
use heatsync_core::Channel;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn zack() -> Accounts {
    Accounts {
        twitch: Some("zackrawrr".into()),
        kick: Some("asmongold".into()),
        youtube: Some("@asmongold".into()),
    }
}

/// what the route would answer: asmongold on both, a streamer with no links, a name nobody knows.
fn stub(p: Platform, n: &str) -> Option<Accounts> {
    match (p, n) {
        (Platform::Twitch, "zackrawrr")
        | (Platform::Kick, "asmongold")
        | (Platform::Youtube, "asmongold") => Some(zack()),
        (_, "lone") => Some(Accounts::default()),
        _ => None,
    }
}

fn rig() -> App {
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    a.linked.fetch = Some(stub);
    a
}

fn legs(c: &Channel) -> Vec<String> {
    c.subs().map(|(p, n)| format!("{}:{n}", p.id())).collect()
}

/// let the asked-off-thread answers land (never more than two seconds).
fn settle(a: &mut App) {
    let end = Instant::now() + Duration::from_secs(2);
    while !a.linked.asking.is_empty() && Instant::now() < end {
        drain(a);
        std::thread::sleep(Duration::from_millis(2));
    }
    drain(a);
}

#[test]
fn zackrawrr_opens_at_once_with_the_picked_leg_then_gains_kick_and_youtube() {
    let mut a = rig();
    crate::openchan::open(&mut a, "zackrawrr");
    // the tab is there before any answer
    assert_eq!(a.channels.len(), 1);
    assert_eq!(legs(&a.channels[0]), ["twitch:zackrawrr"]);
    settle(&mut a);
    assert_eq!(a.channels.len(), 1, "one tab, never a twin");
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:zackrawrr", "kick:asmongold", "youtube:@asmongold"]
    );
    assert_eq!(a.emotes.len(), 1);
}

#[test]
fn a_kick_pick_asks_by_the_kick_name_and_fills_the_twitch_and_youtube_legs() {
    let mut a = rig();
    crate::openchan::open(&mut a, "kick:asmongold");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["kick:asmongold", "twitch:zackrawrr", "youtube:@asmongold"]
    );
}

#[test]
fn a_join_by_name_is_the_same_as_a_pick() {
    let mut a = rig();
    crate::openchan::join(&mut a, "zackrawrr");
    settle(&mut a);
    assert_eq!(legs(&a.channels[0]).len(), 3);
}

#[test]
fn an_open_kick_tab_gains_the_twitch_leg_instead_of_a_twin() {
    let mut a = rig();
    crate::input::open_channel(&mut a, "kick:asmongold");
    crate::input::open_channel(&mut a, "other");
    a.focus = 1;
    crate::openchan::open(&mut a, "zackrawrr");
    assert_eq!(a.channels.len(), 3, "opened at once");
    settle(&mut a);
    assert_eq!(
        a.channels.len(),
        2,
        "the twitch-only tab went into the kick tab"
    );
    assert_eq!(
        legs(&a.channels[0]),
        ["kick:asmongold", "twitch:zackrawrr", "youtube:@asmongold"]
    );
    assert_eq!(legs(&a.channels[1]), ["twitch:other"]);
    assert_eq!(a.focus, 0, "the tab that holds the streamer is in front");
    assert_eq!((a.emotes.len(), a.channels.len()), (2, 2));
}

#[test]
fn a_tab_open_for_one_leg_is_focused_and_filled_never_duplicated() {
    let mut a = rig();
    crate::input::open_channel(&mut a, "zackrawrr");
    crate::input::open_channel(&mut a, "other");
    assert_eq!(a.focus, 1);
    crate::openchan::open(&mut a, "zackrawrr");
    assert_eq!((a.focus, a.channels.len()), (0, 2));
    settle(&mut a);
    assert_eq!(a.channels.len(), 2);
    assert_eq!(legs(&a.channels[0]).len(), 3);
}

#[test]
fn a_streamer_with_no_links_opens_as_it_always_did() {
    let mut a = rig();
    crate::openchan::open(&mut a, "lone");
    settle(&mut a);
    assert_eq!(legs(&a.channels[0]), ["twitch:lone"]);
}

#[test]
fn a_failed_ask_leaves_the_tab_alone_and_is_asked_again_next_time() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn down(_: Platform, _: &str) -> Option<Accounts> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        None
    }
    let mut a = rig();
    a.linked.fetch = Some(down);
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    assert_eq!(legs(&a.channels[0]), ["twitch:zackrawrr"]);
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
}

#[test]
fn a_name_is_asked_once_a_session() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn counted(p: Platform, n: &str) -> Option<Accounts> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        stub(p, n)
    }
    let mut a = rig();
    a.linked.fetch = Some(counted);
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    crate::openchan::open(&mut a, "zackrawrr");
    // the second pick is answered from memory, in the same breath
    assert!(a.linked.asking.is_empty());
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn a_leg_taken_out_by_hand_does_not_come_back() {
    let mut a = rig();
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    // m, e, k, empty, enter: the kick leg out
    a.manage_cursor = 0;
    a.input.clear();
    crate::slots::apply_for_test(&mut a, Platform::Kick);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:zackrawrr", "youtube:@asmongold"]
    );
    // picked again (answered from memory) and picked after a fresh ask: still out
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    a.linked.known.clear();
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:zackrawrr", "youtube:@asmongold"]
    );
    assert_eq!(a.channels.len(), 1);
}

#[test]
fn a_platform_the_tab_holds_is_its_own_and_is_never_swapped_or_doubled() {
    let mut a = rig();
    crate::input::open_channel(&mut a, "zackrawrr+kick:mine");
    crate::openchan::open(&mut a, "zackrawrr");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:zackrawrr", "kick:mine", "youtube:@asmongold"]
    );
}

#[test]
fn an_answer_for_a_tab_that_closed_adds_nothing() {
    let mut a = rig();
    crate::openchan::open(&mut a, "zackrawrr");
    a.channels.clear();
    a.emotes.clear();
    settle(&mut a);
    assert!(a.channels.is_empty());
}

#[test]
fn only_one_named_channel_is_asked_about_a_merge_is_the_persons_own() {
    assert!(anchor_of("a+kick:b", &[]).is_none());
    assert!(
        anchor_of("yt:dQw4w9WgXcQ", &[]).is_none(),
        "a video names no streamer"
    );
    let a = anchor_of("kick:Asmongold", &[]).unwrap();
    assert_eq!(a.ask, (Platform::Kick, "asmongold".to_string()));
    // a youtube row: the tab is its video, the streamer is asked by the channel's handle
    let y = anchor_of(
        "yt:dQw4w9WgXcQ",
        &["UCeBMccz-PDZf6OB4aV6a3eA".into(), "@Asmongold".into()],
    )
    .unwrap();
    assert_eq!(y.sub, (Platform::Youtube, "dQw4w9WgXcQ".to_string()));
    assert_eq!(y.ask, (Platform::Youtube, "asmongold".to_string()));
}

#[test]
fn the_demo_and_a_tab_with_no_way_to_ask_never_wait() {
    let mut a = app();
    assert!(a.linked.fetch.is_none());
    crate::openchan::open(&mut a, "zackrawrr");
    assert!(a.linked.asking.is_empty());
}

#[test]
fn a_youtube_row_keeps_its_stream_and_gains_the_twitch_and_kick_legs() {
    let mut a = rig();
    crate::openchan::open_row(&mut a, "yt:dQw4w9WgXcQ", &["@Asmongold".to_string()]);
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["youtube:dQw4w9WgXcQ", "twitch:zackrawrr", "kick:asmongold"]
    );
}
