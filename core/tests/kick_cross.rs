//! kick against twitch and kick against youtube, the part with no login in it: which legs a line reaches, what a reply
//! to a line of the other platform does, what one composer counts, and which of your names ping. the same rules the
//! site, the extension and the desktop app run (`send-targets.vectors.json`, `mention-match.vectors.json`), read here
//! through the public door of the core, as a person with no heatsync account meets them.

use heatsync_core::mention::names_any;
use heatsync_core::sendto::{answered, cost, over_at, too_long, Targets};
use heatsync_core::{Channel, Platform};

fn on(
    t: &Targets,
    linked: &[&str],
    skip: &[&str],
    live: &[&str],
    reply: Option<&str>,
) -> Vec<String> {
    t.resolve(linked, skip, live, reply)
}

fn tab(extra: Vec<(Platform, &str)>) -> Channel {
    let mut c = Channel::new("x_7", Platform::Twitch, 50);
    c.extra = extra.into_iter().map(|(p, n)| (p, n.to_string())).collect();
    c
}

#[test]
fn an_untouched_kick_twitch_tab_sends_to_one_leg_the_live_one() {
    let t = Targets::default();
    let l = ["twitch", "kick"];
    assert_eq!(on(&t, &l, &[], &[], None), ["twitch"]);
    assert_eq!(on(&t, &l, &[], &["kick"], None), ["kick"]);
    assert_eq!(on(&t, &l, &[], &["twitch", "kick"], None), ["twitch"]);
}

#[test]
fn an_untouched_kick_youtube_tab_goes_to_kick_unless_only_youtube_is_live() {
    let t = Targets::default();
    let l = ["kick", "youtube"];
    assert_eq!(on(&t, &l, &[], &[], None), ["kick"]);
    assert_eq!(on(&t, &l, &[], &["youtube"], None), ["youtube"]);
}

#[test]
fn both_chosen_reaches_both_and_a_signed_out_leg_sits_out_while_the_other_carries_it() {
    let l = ["twitch", "kick"];
    let both = Targets::only(&l, "twitch")
        .toggled(&l, &[], &[], "kick", true)
        .unwrap();
    assert_eq!(on(&both, &l, &[], &[], None), ["twitch", "kick"]);
    assert_eq!(on(&both, &l, &["kick"], &[], None), ["twitch"]);
    assert_eq!(on(&both, &l, &["twitch"], &[], None), ["kick"]);
}

#[test]
fn a_reply_to_the_other_platforms_line_goes_where_that_line_came_from() {
    let l = ["twitch", "kick"];
    let t = Targets::only(&l, "twitch");
    // answering a kick line: kick joins the chosen twitch, so the reply threads on kick
    assert_eq!(on(&t, &l, &[], &[], Some("kick")), ["twitch", "kick"]);
    // answering a twitch line from a kick-only choice: twitch joins
    let k = Targets::only(&l, "kick");
    assert_eq!(on(&k, &l, &[], &[], Some("twitch")), ["twitch", "kick"]);
}

#[test]
fn a_reply_to_a_kick_line_while_signed_out_of_kick_steps_aside_and_the_other_leg_carries_it() {
    let l = ["twitch", "kick"];
    let t = Targets::default();
    assert_eq!(
        answered(&l, &["kick"], Some("kick")),
        None,
        "the answered leg steps aside"
    );
    assert_eq!(on(&t, &l, &["kick"], &[], Some("kick")), ["twitch"]);
    // with no other leg to carry it, the answered leg stays and the send says how to link
    assert_eq!(answered(&["kick"], &["kick"], Some("kick")), Some("kick"));
}

#[test]
fn a_reply_to_a_youtube_line_in_a_kick_youtube_tab_reaches_youtube_beside_the_chosen_kick() {
    let l = ["kick", "youtube"];
    let t = Targets::only(&l, "kick");
    assert_eq!(on(&t, &l, &[], &[], Some("youtube")), ["kick", "youtube"]);
}

#[test]
fn the_tightest_cap_wins_one_line_two_platforms() {
    let line = "a".repeat(300);
    assert!(!too_long(Platform::Kick, &line));
    assert!(too_long(Platform::Youtube, &line));
    assert_eq!(over_at(&line, &[Platform::Kick, Platform::Twitch]), None);
    assert!(over_at(&line, &[Platform::Kick, Platform::Youtube]).is_some());
    // kick counts clusters, youtube characters: an e with its accent as a separate mark is one for kick, two for youtube
    assert_eq!(cost(Platform::Kick, "e\u{301}"), 1);
    assert_eq!(cost(Platform::Youtube, "e\u{301}"), 2);
}

#[test]
fn a_merged_tab_with_a_kick_channel_has_a_leg_each_and_a_choice_keeps_to_them() {
    let c = tab(vec![(Platform::Kick, "x_7")]);
    let ids: Vec<String> = c.legs().into_iter().map(|l| l.id).collect();
    assert_eq!(ids, ["twitch", "kick"]);
    let sent: Vec<Platform> = c
        .send_legs(&[], &|_, _| false, None)
        .iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(sent, [Platform::Twitch]);
    let kicked: Vec<Platform> = c
        .send_legs(&[], &|p, _| p == Platform::Kick, None)
        .iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(kicked, [Platform::Kick]);
    // a reply to a kick line (platform, room) reaches kick
    let r: Vec<Platform> = c
        .send_legs(&[], &|_, _| false, Some((Platform::Kick, "x_7")))
        .iter()
        .map(|l| l.0)
        .collect();
    assert!(r.contains(&Platform::Kick), "{r:?}");
}

#[test]
fn a_name_you_signed_in_with_pings_from_any_platforms_line_as_a_whole_word_only() {
    let me = vec!["kickme".to_string(), "@twme".to_string()];
    for line in ["gg @kickme", "KICKME!", "yo twme, hi", "(kickme)"] {
        assert!(names_any(line, &me), "{line}");
    }
    for line in ["kickmeister", "xtwme", "twme_2", "nothing"] {
        assert!(!names_any(line, &me), "{line}");
    }
}
