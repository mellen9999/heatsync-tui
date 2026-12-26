use super::*;
use crate::special::tests::app;

#[test]
fn a_link_with_extras_opens_one_tab_holding_every_channel_in_order() {
    let mut a = app();
    open(&mut a, "t:a,k:c,t2:b,k2:d");
    let ch = a.channels.last().unwrap();
    let subs: Vec<String> = ch.subs().map(|(p, n)| format!("{}:{n}", p.id())).collect();
    assert_eq!(subs, ["twitch:a", "kick:c", "twitch:b", "kick:d"]);
    assert_eq!(ch.leg_tag(Platform::Twitch, "b"), "T2");
    assert_eq!(ch.leg_tag(Platform::Kick, "d"), "K2");
}

#[test]
fn a_tab_with_extras_shares_as_the_same_link() {
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    open(&mut a, "t:a,k:c,t2:b,k2:d+t:solo");
    assert_eq!(layout_of(&a), "t:a,k:c,t2:b,k2:d+t:solo");
}

#[test]
fn an_older_link_still_opens_and_shares_unchanged() {
    let mut a = app();
    a.channels.clear();
    a.emotes.clear();
    open(&mut a, "t:x_7,k:x_7+t:f_one1");
    assert_eq!(layout_of(&a), "t:x_7,k:x_7+t:f_one1");
}

#[test]
fn youtube_extras_are_counted_as_left_out_not_opened() {
    let mut a = app();
    let before = a.channels.len();
    open(&mut a, "t:a,y2:lofi");
    assert_eq!(a.channels.len(), before + 1);
    assert_eq!(a.channels.last().unwrap().subs().count(), 1);
    assert!(
        a.status.as_deref().is_some_and(|s| s.contains('1')),
        "{:?}",
        a.status
    );
}
