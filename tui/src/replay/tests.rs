use super::*;
use heatsync_core::replay::bucket_start;
use serde_json::json;

fn press(a: &mut App, c: char) -> bool {
    key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

const START: i64 = 1_798_000_200_000;

fn vod() -> Vod {
    Vod {
        id: "42".into(),
        channel: "forsen".into(),
        start: START,
        duration: 3_600_000,
        broadcast: true,
    }
}

/// a tab waiting on its vod, as `/vod 42` leaves it (the demo asks nothing, so it is made here).
fn waiting(a: &mut App) {
    let mut ch = Channel::new("42", Platform::Twitch, CAP);
    ch.kind = TabKind::Replay;
    a.channels.push(ch);
    a.emotes.push(a.globals.clone().into());
    a.focus = a.channels.len() - 1;
}

#[test]
fn a_replay_draws_the_vods_lines_and_takes_no_live_one() {
    let mut a = crate::special::tests::app();
    waiting(&mut a);
    landed(
        &mut a,
        Msg::Vod {
            id: "42".into(),
            at: 10,
            res: Ok(vod()),
        },
    );
    let i = a.focus;
    assert!(!a.channels[i].matches(Platform::Twitch, "forsen"));
    let v = json!({"v": 1, "saved": {"day": true},
        "lines": [[START + 1000, "bob", "Bob", null, [], "hi", null, null, 0, "a"]]});
    let got = heatsync_core::replay::parse_bucket(&v, "forsen", START);
    let r = a.channels[i].replay.as_mut().expect("the vod landed");
    r.landed(bucket_start(START), got, now());
    pump(&mut a);
    let ch = &a.channels[i];
    assert_eq!(ch.messages.len(), 1);
    assert_eq!(ch.messages[0].tags[0].text, "0:01");
    assert!(ch.owner.starts_with("▶ replay forsen 0:10"), "{}", ch.owner);
    assert!(press(&mut a, ' '));
    assert!(a.channels[i].owner.ends_with("paused"));
    assert!(press(&mut a, '.'));
    assert!(
        a.channels[i].owner.contains("0:15"),
        "{}",
        a.channels[i].owner
    );
    command(&mut a, "1:00");
    assert!(a.channels[i].owner.contains("1:00"));
    assert!(!press(&mut a, 'j'), "the chat keys stay the chat's");
}

#[test]
fn a_vod_with_no_chat_closes_its_tab_and_says_why() {
    let mut a = crate::special::tests::app();
    let tabs = a.channels.len();
    waiting(&mut a);
    landed(
        &mut a,
        Msg::Vod {
            id: "42".into(),
            at: 0,
            res: Err(404),
        },
    );
    assert_eq!((a.channels.len(), a.emotes.len()), (tabs, tabs));
    assert_eq!(a.status.as_deref(), Some(tr("replay.gone")));
    command(&mut a, "not-a-vod");
    assert_eq!(a.status.as_deref(), Some(tr("replay.usage")));
}

#[test]
fn keys_are_only_a_replay_tabs() {
    let mut a = crate::special::tests::app();
    a.focus = 0;
    assert!(!press(&mut a, ' '));
}
