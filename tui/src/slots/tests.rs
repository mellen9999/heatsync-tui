use super::*;
use crate::special::tests::app;
use std::sync::mpsc::{channel, Receiver};

fn rig() -> (App, Receiver<net::Outbound>) {
    let mut a = app();
    let (tx, rx) = channel();
    a.out = Some(tx);
    a.manage_cursor = 0;
    (a, rx)
}

fn add(a: &mut App, text: &str) {
    a.input = text.into();
    apply(a, Slot::New);
}

fn names(a: &App) -> Vec<String> {
    a.channels[0]
        .subs()
        .map(|(p, n)| format!("{}:{n}", p.id()))
        .collect()
}

fn sent(rx: &Receiver<net::Outbound>) -> Vec<String> {
    rx.try_iter()
        .map(|o| match o {
            net::Outbound::Join { platform, channel } => {
                format!("join {}:{channel}", platform.id())
            }
            net::Outbound::Part { platform, channel } => {
                format!("part {}:{channel}", platform.id())
            }
            _ => "other".into(),
        })
        .collect()
}

#[test]
fn plus_adds_a_second_channel_of_the_same_platform_and_joins_it() {
    let (mut a, rx) = rig();
    add(&mut a, "poke");
    assert_eq!(names(&a), ["twitch:xqc", "twitch:poke"]);
    assert_eq!(sent(&rx), ["join twitch:poke"]);
    // the tab names them apart now
    assert_eq!(a.channels[0].leg_tag(Platform::Twitch, "xqc"), "T1");
    assert_eq!(a.channels[0].leg_tag(Platform::Twitch, "poke"), "T2");
    assert_eq!(a.mode, InputMode::Manage);
}

#[test]
fn plus_takes_the_join_prompts_words_for_the_other_platforms() {
    let (mut a, rx) = rig();
    add(&mut a, "kick:amy");
    add(&mut a, "youtube:@lofi");
    assert_eq!(names(&a), ["twitch:xqc", "kick:amy", "youtube:@lofi"]);
    assert_eq!(sent(&rx), ["join kick:amy", "join youtube:@lofi"]);
}

#[test]
fn a_channel_already_in_the_tab_or_open_in_another_is_not_added_twice() {
    let (mut a, rx) = rig();
    add(&mut a, "XQC");
    assert_eq!(names(&a), ["twitch:xqc"]);
    assert!(a
        .status
        .as_deref()
        .is_some_and(|s| s.contains("twitch:XQC")));
    a.status = None;
    add(&mut a, "kick:kripp");
    assert_eq!(names(&a), ["twitch:xqc"], "kripp is open in the second tab");
    assert!(a.status.is_some());
    assert!(sent(&rx).is_empty());
}

#[test]
fn a_tab_stops_at_six_channels_and_says_so() {
    let (mut a, rx) = rig();
    for n in ["a", "b", "c", "d", "e"] {
        add(&mut a, n);
    }
    assert_eq!(a.channels[0].subs().count(), 6);
    sent(&rx);
    a.status = None;
    add(&mut a, "f");
    assert_eq!(a.channels[0].subs().count(), 6);
    assert!(a.status.as_deref().is_some_and(|s| s.contains('6')));
    assert!(sent(&rx).is_empty(), "nothing joined");
    // and `+` does not even open the prompt
    a.mode = InputMode::SlotPick;
    pick_key(&mut a, KeyEvent::from(KeyCode::Char('+')));
    assert_eq!(a.mode, InputMode::SlotPick);
}

#[test]
fn a_tab_takes_two_youtube_channels_not_three() {
    let (mut a, rx) = rig();
    add(&mut a, "youtube:@one");
    add(&mut a, "youtube:@two");
    sent(&rx);
    a.status = None;
    add(&mut a, "youtube:@three");
    assert_eq!(a.channels[0].subs().count(), 3);
    assert!(a.status.as_deref().is_some_and(|s| s.contains('2')));
    assert!(sent(&rx).is_empty());
    // a twitch one still fits
    add(&mut a, "poke");
    assert_eq!(a.channels[0].subs().count(), 4);
}

#[test]
fn a_number_picks_one_channel_to_retype_in_place() {
    let (mut a, rx) = rig();
    add(&mut a, "poke");
    add(&mut a, "kick:amy");
    sent(&rx);
    a.mode = InputMode::SlotPick;
    pick_key(&mut a, KeyEvent::from(KeyCode::Char('2')));
    assert_eq!(a.mode, InputMode::SlotEdit(Slot::At(1)));
    assert_eq!(a.input, "poke", "prefilled with its name");
    a.input = "pokimane".into();
    apply(&mut a, Slot::At(1));
    assert_eq!(names(&a), ["twitch:xqc", "twitch:pokimane", "kick:amy"]);
    assert_eq!(sent(&rx), ["part twitch:poke", "join twitch:pokimane"]);
}

#[test]
fn empty_takes_the_picked_channel_out_and_the_rest_keep_their_place() {
    let (mut a, rx) = rig();
    add(&mut a, "poke");
    add(&mut a, "kick:amy");
    sent(&rx);
    a.input = String::new();
    apply(&mut a, Slot::At(1));
    assert_eq!(names(&a), ["twitch:xqc", "kick:amy"]);
    assert_eq!(sent(&rx), ["part twitch:poke"]);
    // the primary can go too: the next one leads
    apply(&mut a, Slot::At(0));
    assert_eq!(names(&a), ["kick:amy"]);
    assert_eq!(
        (a.channels[0].platform, a.channels[0].name.as_str()),
        (Platform::Kick, "amy")
    );
    assert_eq!(sent(&rx), ["part twitch:xqc"]);
}

#[test]
fn the_last_channel_stays() {
    let (mut a, rx) = rig();
    a.input = String::new();
    apply(&mut a, Slot::At(0));
    assert_eq!(names(&a), ["twitch:xqc"]);
    assert!(a.status.is_some());
    assert!(sent(&rx).is_empty());
}

#[test]
fn a_platform_key_still_edits_the_first_channel_of_that_platform() {
    let (mut a, rx) = rig();
    add(&mut a, "poke");
    sent(&rx);
    a.mode = InputMode::SlotPick;
    pick_key(&mut a, KeyEvent::from(KeyCode::Char('t')));
    assert_eq!(a.input, "xqc");
    a.input = "forsen".into();
    apply(&mut a, Slot::Of(Platform::Twitch));
    assert_eq!(names(&a), ["twitch:forsen", "twitch:poke"]);
    // a platform with none yet gets one
    a.input = "amy".into();
    apply(&mut a, Slot::Of(Platform::Kick));
    assert_eq!(names(&a), ["twitch:forsen", "twitch:poke", "kick:amy"]);
}

#[test]
fn a_number_the_tab_has_no_channel_for_opens_nothing() {
    let (mut a, _rx) = rig();
    a.mode = InputMode::SlotPick;
    pick_key(&mut a, KeyEvent::from(KeyCode::Char('4')));
    assert_eq!(a.mode, InputMode::SlotPick);
}

#[test]
fn a_slot_takes_its_platforms_name_or_address_and_refuses_anything_else() {
    let tw = |r: &str| slot_name(Platform::Twitch, r);
    assert_eq!(tw("forsen").as_deref(), Some("forsen"));
    assert_eq!(tw("#forsen").as_deref(), Some("forsen"));
    assert_eq!(tw("twitch:forsen").as_deref(), Some("forsen"));
    assert_eq!(
        tw("https://www.twitch.tv/forsen?x=a+b").as_deref(),
        Some("forsen")
    );
    for bad in [
        "xqchttps://www.twitch.tv/forsen",
        "https://kick.com/xqc",
        "xqc!",
        "twitch.tv/directory",
    ] {
        assert_eq!(tw(bad), None, "{bad}");
    }
    assert_eq!(
        slot_name(Platform::Kick, "https://kick.com/xqc").as_deref(),
        Some("xqc")
    );
    assert_eq!(
        slot_name(Platform::Kick, "kick:a-b").as_deref(),
        Some("a-b")
    );
    assert_eq!(slot_name(Platform::Youtube, "not a video!"), None);
}

#[test]
fn a_renamed_slot_takes_a_pasted_address_and_refuses_what_is_no_channel() {
    let (mut a, rx) = rig();
    sent(&rx);
    a.input = "https://www.twitch.tv/forsen".into();
    apply(&mut a, Slot::Of(Platform::Twitch));
    assert_eq!(names(&a), ["twitch:forsen"]);
    a.input = "forsenhttps://www.twitch.tv/xqc".into();
    apply(&mut a, Slot::Of(Platform::Twitch));
    assert_eq!(names(&a), ["twitch:forsen"], "the tab is unchanged");
    assert!(a
        .status
        .as_deref()
        .is_some_and(|s| s.contains("forsenhttps")));
}
