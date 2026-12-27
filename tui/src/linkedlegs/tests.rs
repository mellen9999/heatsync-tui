use super::*;
use crate::special::tests::app;
use heatsync_core::Channel;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn zack() -> Accounts {
    Accounts {
        twitch: Some("z_strm_01".into()),
        kick: Some("a_strm_01".into()),
        youtube: Some("@a_strm_01".into()),
    }
}

/// what the route would answer: a_strm_01 on both, a streamer with no links, a name nobody knows.
fn stub(p: Platform, n: &str) -> Option<Accounts> {
    match (p, n) {
        (Platform::Twitch, "z_strm_01")
        | (Platform::Kick, "a_strm_01")
        | (Platform::Youtube, "a_strm_01") => Some(zack()),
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
fn z_strm_01_opens_at_once_with_the_picked_leg_then_gains_kick_and_youtube() {
    let mut a = rig();
    crate::openchan::open(&mut a, "z_strm_01");
    // the tab is there before any answer
    assert_eq!(a.channels.len(), 1);
    assert_eq!(legs(&a.channels[0]), ["twitch:z_strm_01"]);
    settle(&mut a);
    assert_eq!(a.channels.len(), 1, "one tab, never a twin");
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:z_strm_01", "kick:a_strm_01", "youtube:@a_strm_01"]
    );
    assert_eq!(a.emotes.len(), 1);
}

#[test]
fn a_kick_pick_asks_by_the_kick_name_and_fills_the_twitch_and_youtube_legs() {
    let mut a = rig();
    crate::openchan::open(&mut a, "kick:a_strm_01");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["kick:a_strm_01", "twitch:z_strm_01", "youtube:@a_strm_01"]
    );
}

#[test]
fn a_join_by_name_is_the_same_as_a_pick() {
    let mut a = rig();
    crate::openchan::join(&mut a, "z_strm_01");
    settle(&mut a);
    assert_eq!(legs(&a.channels[0]).len(), 3);
}

#[test]
fn an_open_kick_tab_gains_the_twitch_leg_instead_of_a_twin() {
    let mut a = rig();
    crate::input::open_channel(&mut a, "kick:a_strm_01");
    crate::input::open_channel(&mut a, "other");
    a.focus = 1;
    crate::openchan::open(&mut a, "z_strm_01");
    assert_eq!(a.channels.len(), 3, "opened at once");
    settle(&mut a);
    assert_eq!(
        a.channels.len(),
        2,
        "the twitch-only tab went into the kick tab"
    );
    assert_eq!(
        legs(&a.channels[0]),
        ["kick:a_strm_01", "twitch:z_strm_01", "youtube:@a_strm_01"]
    );
    assert_eq!(legs(&a.channels[1]), ["twitch:other"]);
    assert_eq!(a.focus, 0, "the tab that holds the streamer is in front");
    assert_eq!((a.emotes.len(), a.channels.len()), (2, 2));
}

#[test]
fn a_tab_open_for_one_leg_is_focused_and_filled_never_duplicated() {
    let mut a = rig();
    crate::input::open_channel(&mut a, "z_strm_01");
    crate::input::open_channel(&mut a, "other");
    assert_eq!(a.focus, 1);
    crate::openchan::open(&mut a, "z_strm_01");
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
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    assert_eq!(legs(&a.channels[0]), ["twitch:z_strm_01"]);
    crate::openchan::open(&mut a, "z_strm_01");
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
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    crate::openchan::open(&mut a, "z_strm_01");
    // the second pick is answered from memory, in the same breath
    assert!(a.linked.asking.is_empty());
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn a_leg_taken_out_by_hand_does_not_come_back() {
    let mut a = rig();
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    // m, e, k, empty, enter: the kick leg out
    a.manage_cursor = 0;
    a.input.clear();
    crate::slots::apply_for_test(&mut a, Platform::Kick);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:z_strm_01", "youtube:@a_strm_01"]
    );
    // picked again (answered from memory) and picked after a fresh ask: still out
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    a.linked.known.clear();
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:z_strm_01", "youtube:@a_strm_01"]
    );
    assert_eq!(a.channels.len(), 1);
}

#[test]
fn a_platform_the_tab_holds_is_its_own_and_is_never_swapped_or_doubled() {
    let mut a = rig();
    crate::input::open_channel(&mut a, "z_strm_01+kick:mine");
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:z_strm_01", "kick:mine", "youtube:@a_strm_01"]
    );
}

#[test]
fn an_answer_for_a_tab_that_closed_adds_nothing() {
    let mut a = rig();
    crate::openchan::open(&mut a, "z_strm_01");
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
    let a = anchor_of("kick:A_strm_01", &[]).unwrap();
    assert_eq!(a.ask, (Platform::Kick, "a_strm_01".to_string()));
    // a youtube row: the tab is its video, the streamer is asked by the channel's handle
    let y = anchor_of(
        "yt:dQw4w9WgXcQ",
        &["UCexample-00000000000003".into(), "@A_strm_01".into()],
    )
    .unwrap();
    assert_eq!(y.sub, (Platform::Youtube, "dQw4w9WgXcQ".to_string()));
    assert_eq!(y.ask, (Platform::Youtube, "a_strm_01".to_string()));
}

#[test]
fn the_demo_and_a_tab_with_no_way_to_ask_never_wait() {
    let mut a = app();
    assert!(a.linked.fetch.is_none());
    crate::openchan::open(&mut a, "z_strm_01");
    assert!(a.linked.asking.is_empty());
}

#[test]
fn a_youtube_row_keeps_its_stream_and_gains_the_twitch_and_kick_legs() {
    let mut a = rig();
    crate::openchan::open_row(&mut a, "yt:dQw4w9WgXcQ", &["@A_strm_01".to_string()]);
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["youtube:dQw4w9WgXcQ", "twitch:z_strm_01", "kick:a_strm_01"]
    );
}

fn entry(v: serde_json::Value) -> heatsync_core::tabwrite::Raw {
    v.as_object().unwrap().clone()
}

#[test]
fn a_chat_the_account_says_was_taken_out_is_never_filled_in() {
    let mut a = rig();
    // another device took kick out of this tab; the list says so and opens the tab here
    let list = vec![entry(
        serde_json::json!({"id": "z_strm_01", "twitch": "z_strm_01", "kick": "", "youtube": "",
            "legsOff": ["kick"]}),
    )];
    crate::input::open_channel(&mut a, "z_strm_01");
    learn(&mut a, &list);
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    assert_eq!(
        legs(&a.channels[0]),
        ["twitch:z_strm_01", "youtube:@a_strm_01"],
        "youtube is filled in, kick stays out"
    );
    // a pick after a fresh ask: still out
    a.linked.known.clear();
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    assert_eq!(legs(&a.channels[0]).len(), 2);
}

#[test]
fn naming_a_chat_again_clears_it() {
    let mut a = rig();
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    a.manage_cursor = 0;
    a.input.clear();
    crate::slots::apply_for_test(&mut a, Platform::Kick);
    assert_eq!(legs(&a.channels[0]).len(), 2);
    // typed back in the kick slot
    a.manage_cursor = 0;
    a.input = "a_strm_01".into();
    crate::slots::apply_for_test(&mut a, Platform::Kick);
    assert_eq!(legs(&a.channels[0]).len(), 3);
    assert!(
        !a.linked
            .off
            .iter()
            .any(|(_, _, taken)| *taken == Platform::Kick),
        "kick is not a chat taken out any more"
    );
    // taken out and the tab picked again after a restart-like clear: the heal may fill it
    a.channels[0].remove_source(2);
    a.linked.known.clear();
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    assert!(legs(&a.channels[0]).contains(&"kick:a_strm_01".to_string()));
}

#[test]
fn a_chat_taken_out_stays_out_after_a_restart_with_no_login_at_all() {
    let mut a = rig();
    crate::openchan::open(&mut a, "z_strm_01");
    settle(&mut a);
    a.manage_cursor = 0;
    a.input.clear();
    crate::slots::apply_for_test(&mut a, Platform::Kick);
    assert_eq!(legs(&a.channels[0]).len(), 2);
    // what the config keeps, written and read back
    let saved = crate::config::parse(&crate::config::render(&crate::persisted(&a)));
    assert_eq!(saved.legs_off.len(), 2, "{:?}", saved.legs_off);
    let tab = saved.channels[0]
        .iter()
        .map(|(p, n)| {
            format!(
                "{}:{n}",
                if *p == Platform::Youtube {
                    "yt"
                } else {
                    p.id()
                }
            )
        })
        .collect::<Vec<_>>()
        .join("+");
    // a restart without the memory fills kick again on the next pick: that is the gap
    let mut control = rig();
    crate::input::open_channel(&mut control, &tab);
    crate::openchan::open(&mut control, "z_strm_01");
    settle(&mut control);
    assert_eq!(legs(&control.channels[0]).len(), 3);
    // with it, kick stays out
    let mut b = rig();
    crate::input::open_channel(&mut b, &tab);
    restore(&mut b, &saved.legs_off);
    crate::openchan::open(&mut b, "z_strm_01");
    settle(&mut b);
    assert_eq!(
        legs(&b.channels[0]),
        ["twitch:z_strm_01", "youtube:@a_strm_01"]
    );
    // naming it again is saved too: nothing is kept for it
    b.manage_cursor = 0;
    b.input = "a_strm_01".into();
    crate::slots::apply_for_test(&mut b, Platform::Kick);
    assert!(crate::persisted(&b).legs_off.is_empty());
}
