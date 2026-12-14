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
