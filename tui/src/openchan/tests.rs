use super::*;
use crate::persisted;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;

fn press(a: &mut App, c: KeyCode) {
    crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
}

#[test]
fn open_adds_a_saved_tab_focuses_it_and_it_reaches_the_save_file() {
    let mut a = app();
    open(&mut a, "forsen");
    assert_eq!((a.channels.len(), a.emotes.len(), a.focus), (3, 3, 2));
    let saved = persisted(&a).channels;
    assert_eq!(saved.len(), 3, "the config would hold it");
    assert!(saved.iter().flatten().any(|(_, n)| n == "forsen"));
}

#[test]
fn a_second_open_keeps_the_first() {
    let mut a = app();
    open(&mut a, "forsen");
    open(&mut a, "kick:trainwreckstv");
    assert_eq!(a.channels.len(), 4);
    assert_eq!(a.channels[2].name, "forsen");
    assert_eq!(a.channels[3].name, "trainwreckstv");
    assert_eq!(a.channels[3].platform, Platform::Kick);
    assert_eq!((a.focus, persisted(&a).channels.len()), (3, 4));
}

#[test]
fn a_covered_channel_only_selects_its_tab() {
    let mut a = app();
    open(&mut a, "xqc");
    assert_eq!((a.focus, a.channels.len()), (0, 2));
    open(&mut a, "kick:kripp");
    assert_eq!((a.focus, a.channels.len()), (1, 2));
    // same name, other platform, is a different channel
    open(&mut a, "kripp");
    assert_eq!(a.channels.len(), 3);
}

#[test]
fn a_merged_token_opens_one_tab_with_every_feed_and_a_bad_one_opens_nothing() {
    let mut a = app();
    let tabs = a.channels.len();
    open(&mut a, "forsen+kick:forsen2+yt:abcdefghijk");
    assert_eq!(a.channels.len(), tabs + 1);
    let ch = &a.channels[a.focus];
    assert!(ch.merged());
    assert_eq!(ch.subs().count(), 3);
    for bad in ["a+kick:", "kick:", "  "] {
        a.status = None;
        open(&mut a, bad);
        assert_eq!(a.channels.len(), tabs + 1, "{bad:?}");
        assert!(
            a.status
                .as_deref()
                .is_some_and(|s| s.starts_with("not a channel")),
            "{bad:?}"
        );
    }
}

#[test]
fn s_opens_settings_and_keep_is_no_command_and_x_closes_the_tab() {
    let mut a = app();
    open(&mut a, "forsen");
    a.focus = 0;
    a.mode = crate::app::InputMode::Normal;
    press(&mut a, KeyCode::Char('s'));
    assert_eq!(
        (a.channels.len(), a.mode),
        (3, crate::app::InputMode::Settings)
    );
    press(&mut a, KeyCode::Esc);
    assert!(matches!(
        heatsync_core::slash::parse("/keep"),
        heatsync_core::slash::Cmd::Unknown(_)
    ));
    a.focus = 2;
    press(&mut a, KeyCode::Char('x'));
    assert_eq!(a.channels.len(), 2);
}

// ---- a live youtube row lands on the tab you already have for that channel ----

const UC: &str = "UClFe5TPbW1MVrOPpbNHTDoQ";
const OTHER_UC: &str = "UCabcdefghijklmnopqrstuv";
const VID: &str = "EnqVvJ6PExE";

/// press enter on the one live row `extra` makes, in the real `o` box.
fn pick_row(a: &mut App, extra: serde_json::Value) {
    let mut v = serde_json::json!({"username": "u", "platform": "youtube", "viewerCount": 1});
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let row: crate::http::LiveStream = serde_json::from_value(v).unwrap();
    let f = crate::picker::Fetched {
        entries: vec![crate::picker::entry_of(&row).unwrap()],
        error: None,
    };
    a.picker = Some(crate::picker::Picker::new(Some(f), false));
    a.mode = crate::app::InputMode::Pick;
    press(a, KeyCode::Enter);
}

/// two twitch/kick tabs + a youtube tab `held`, focus on the first.
fn held(name: &str) -> App {
    let mut a = app();
    open(&mut a, &format!("yt:{name}"));
    assert_eq!((a.channels.len(), a.focus), (3, 2));
    a.focus = 0;
    a
}

#[test]
fn a_live_row_lands_on_the_tab_kept_by_its_channel_id() {
    let mut a = held(UC);
    pick_row(&mut a, serde_json::json!({"videoId": VID, "channelId": UC}));
    assert_eq!((a.channels.len(), a.focus), (3, 2));
    assert_eq!(a.channels[2].name, UC);
}

#[test]
fn a_live_row_lands_on_the_tab_kept_by_its_handle() {
    let mut a = held("@streamer");
    pick_row(
        &mut a,
        serde_json::json!({"videoId": VID, "channelId": UC, "handle": "Streamer"}),
    );
    assert_eq!(
        (a.channels.len(), a.focus),
        (3, 2),
        "case never splits a channel"
    );
    // a row with no video: named by its channel id, still the same channel by its handle
    let mut a = held("@streamer");
    pick_row(
        &mut a,
        serde_json::json!({"channelId": UC, "handle": "streamer"}),
    );
    assert_eq!((a.channels.len(), a.focus), (3, 2));
}

#[test]
fn a_live_row_lands_on_the_tab_kept_by_its_video() {
    let mut a = held(VID);
    pick_row(&mut a, serde_json::json!({"videoId": VID, "channelId": UC}));
    assert_eq!((a.channels.len(), a.focus), (3, 2));
}

#[test]
fn a_live_row_of_a_channel_you_do_not_have_opens_a_new_tab() {
    // no handle, and the kept tab is another channel's id
    let mut a = held(OTHER_UC);
    pick_row(&mut a, serde_json::json!({"videoId": VID, "channelId": UC}));
    assert_eq!((a.channels.len(), a.focus), (4, 3));
    assert_eq!(a.channels[3].name, VID);
    // a kept handle that is not this row's handle
    let mut a = held("@someoneelse");
    pick_row(
        &mut a,
        serde_json::json!({"videoId": VID, "channelId": UC, "handle": "streamer"}),
    );
    assert_eq!((a.channels.len(), a.focus), (4, 3));
}

#[test]
fn a_handle_that_is_no_handle_names_no_tab() {
    // a "handle" shaped like another channel's id must not pull that channel's tab
    let mut a = held(OTHER_UC);
    pick_row(
        &mut a,
        serde_json::json!({"videoId": VID, "channelId": UC, "handle": OTHER_UC}),
    );
    assert_eq!((a.channels.len(), a.focus), (4, 3));
    for bad in ["a b", "x/y", ""] {
        let mut a = held("@streamer");
        pick_row(
            &mut a,
            serde_json::json!({"videoId": VID, "channelId": UC, "handle": bad}),
        );
        assert_eq!(a.channels.len(), 4, "{bad:?}");
    }
}

#[test]
fn a_twitch_row_still_matches_by_its_login_only() {
    let mut a = app();
    let row: crate::http::LiveStream = serde_json::from_value(
        serde_json::json!({"username": "XQC", "platform": "twitch", "viewerCount": 1}),
    )
    .unwrap();
    let f = crate::picker::Fetched {
        entries: vec![crate::picker::entry_of(&row).unwrap()],
        error: None,
    };
    a.focus = 1;
    a.picker = Some(crate::picker::Picker::new(Some(f), false));
    a.mode = crate::app::InputMode::Pick;
    press(&mut a, KeyCode::Enter);
    assert_eq!((a.channels.len(), a.focus), (2, 0));
}
