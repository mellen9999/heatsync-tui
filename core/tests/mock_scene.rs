//! `--mock` shows every kind of row the terminal can draw, so a sweep sees them with no network.

use heatsync_core::emote::{segments, EmoteSet, Segment};
use heatsync_core::people::People;
use heatsync_core::rules::{Rules, Verdict};
use heatsync_core::{chain, mock, Channel};

fn scene() -> Channel {
    let mut c = mock::channels();
    mock::scene(&mut c);
    c.into_iter()
        .find(|c| c.name == "scene")
        .expect("the scene tab")
}

#[test]
fn the_scene_is_a_merged_tab_and_a_youtube_channel_that_is_not_live_follows_it() {
    let mut c = mock::channels();
    mock::scene(&mut c);
    assert!(c.iter().find(|c| c.name == "scene").unwrap().merged());
    let yt = c.last().unwrap();
    assert_eq!(yt.name, "@quietlofi");
    assert_eq!(yt.messages.len(), 1);
    assert!(
        yt.messages[0].note.is_some(),
        "one line saying it is not live"
    );
}

#[test]
fn a_run_of_timeouts_is_one_folded_row() {
    let c = scene();
    let runs: Vec<_> = c
        .messages
        .iter()
        .filter_map(|m| m.extra.run.as_deref())
        .collect();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].many());
}

#[test]
fn the_thread_is_a_chain_of_three() {
    let c = scene();
    assert_eq!(chain::members(&c.messages, "t1").len(), 3);
}

#[test]
fn the_pictures_are_in_the_demo_set_and_words_in_a_line_turn_into_them() {
    let set = EmoteSet::from_list(mock::scene_emotes());
    let segs = segments("MockSquare MockWide MockSpin", &set);
    let pics = segs
        .iter()
        .filter(|s| matches!(s, Segment::Stack(_)))
        .count();
    assert_eq!(pics, 3);
}

#[test]
fn a_person_is_muted_and_every_colour_of_word_rule_lights_a_line() {
    let p = People::parse(&mock::people_text());
    assert!(p.muted("twitch:mutedguy", 1));
    let rules = Rules::parse(p.rules_text()).expect("the rules read");
    let c = scene();
    let mut inks = std::collections::BTreeSet::new();
    let mut hidden = 0;
    for m in c.messages.iter().filter(|m| m.user == "ruler") {
        let j = rules.judge(m, "");
        match j.verdict {
            Verdict::Mark => {
                inks.insert(j.ink);
            }
            Verdict::Hide => hidden += 1,
            Verdict::Pass => {}
        }
    }
    assert_eq!(inks.len(), 7, "seven lines, seven colours: {inks:?}");
    assert_eq!(hidden, 1, "one line a rule hides");
}

#[test]
fn the_scene_has_a_named_and_an_unnamed_shared_copy() {
    use heatsync_core::sharedroom;
    let sc = scene();
    let tags: Vec<_> = sc
        .messages
        .iter()
        .filter(|m| !m.extra.shared.is_empty())
        .map(|m| sharedroom::label(&m.extra.shared))
        .collect();
    assert_eq!(tags, ["[shared:otherchan]", "[shared]"]);
}

#[test]
fn the_demo_feed_never_puts_chat_in_a_virtual_tab() {
    use heatsync_core::TabKind;
    let mut chans = vec![
        Channel::special(TabKind::ModLog, 50),
        Channel::special(TabKind::Whispers, 50),
    ];
    chans.extend(mock::channels());
    let mut d = mock::Driver::new();
    for _ in 0..200 {
        d.tick(&mut chans);
    }
    assert!(chans[0].messages.is_empty() && chans[1].messages.is_empty());
    assert!(
        chans[2..].iter().any(|c| !c.messages.is_empty()),
        "real rooms still talk"
    );
}

#[test]
fn the_mock_has_a_room_with_a_wide_name_and_wide_lines() {
    let mut c = mock::channels();
    mock::scene(&mut c);
    let w = c
        .iter()
        .find(|c| c.name == "配信者のへや")
        .expect("the wide room");
    assert_eq!(w.messages.len(), 4);
}

#[test]
fn the_overlays_room_stacks_an_overlay_on_an_emote_and_on_an_emoji_with_no_word_left() {
    let mut c = mock::channels();
    mock::scene(&mut c);
    let room = c.iter().find(|c| c.name == "overlays").expect("the room");
    let set = EmoteSet::from_list(mock::scene_emotes());
    let read = |i: usize| segments(&room.messages[i].text, &set);
    // an emote and its overlay: one stack of two layers
    let [Segment::Stack(s)] = &read(0)[..] else {
        panic!("one stack")
    };
    assert_eq!(s.layers.len(), 2);
    // the emoji: text before it, the emote, then the emoji with both overlays on it (`MockBand0` too)
    let segs = read(1);
    assert_eq!(segs.len(), 3, "{segs:?}");
    assert!(matches!(&segs[0], Segment::Text(t) if t.ends_with("promised land")));
    assert!(matches!(&segs[1], Segment::Stack(s) if s.layers.len() == 1));
    let Segment::Stack(on_emoji) = &segs[2] else {
        panic!("the emoji stack")
    };
    assert_eq!(on_emoji.layers.len(), 3, "emoji, MockBand, MockBand0");
    assert!(heatsync_core::emoji::layer_cluster(&on_emoji.layers[0].url).is_some());
    // an emoji with no overlay is text
    assert!(read(2).iter().all(|s| matches!(s, Segment::Text(_))));
}
