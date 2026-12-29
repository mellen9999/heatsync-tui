use super::*;
use crate::badgepics::{BadgePics, BadgeView};
use crate::layout::{layout_message, RowPlan};
use crate::paints::UserLook;
use heatsync_core::emote::EmoteSet;
use heatsync_core::plustenure::MONTH_SECS;
use heatsync_core::{Channel, Message, Platform};
use ratatui::style::{Color, Modifier};

fn msg() -> Message {
    Message {
        platform: Platform::Twitch,
        user: "bob".into(),
        text: "hi".into(),
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note: None,
        extra: Default::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

fn now() -> i64 {
    i64::try_from(crate::clock::now_secs()).unwrap()
}

/// a member whose plus began this many months and a minute ago (the minute is the margin against the
/// clock moving while the test runs).
fn member(months: i64) -> UserLook {
    UserLook {
        plus: Some(now() - months * MONTH_SECS - 60),
        ..Default::default()
    }
}

fn rows(user: &UserLook, mode: EmoteMode, view: Option<BadgeView>) -> Vec<RowPlan> {
    let look = Look {
        user: Some(user),
        badges: view,
        ..Look::default()
    };
    layout_message(&msg(), EmoteSet::none(), mode, 40, &look)
}

fn text(r: &[RowPlan]) -> String {
    r[0].line.spans.iter().map(|s| s.content.as_ref()).collect()
}

fn plus_style(r: &[RowPlan]) -> Option<(Option<Color>, bool)> {
    r[0].line.spans.iter().find(|s| s.content == "H").map(|s| {
        let m = s.style.add_modifier;
        // bold and reverse come together on the last step and nowhere else
        assert_eq!(m.contains(Modifier::BOLD), m.contains(Modifier::REVERSED));
        (s.style.fg, m.contains(Modifier::REVERSED))
    })
}

#[test]
fn a_text_terminal_shows_a_plus_after_the_name_in_the_colour_of_the_steps_globe() {
    for (months, ink, ultimate) in [
        (0, Color::Cyan, false),
        (11, Color::Cyan, false),
        (12, Color::White, false),
        (23, Color::White, false),
        (24, Color::Green, false),
        (36, Color::Blue, false),
        (48, Color::Red, false),
        (59, Color::Red, false),
        (60, Color::Yellow, false),
        (72, Color::Magenta, false),
        (84, Color::Blue, false),
        (96, Color::Red, false),
        (108, Color::Green, false),
        (119, Color::Green, false),
        (120, Color::White, true),
        (999, Color::White, true),
    ] {
        let r = rows(&member(months), EmoteMode::Text, None);
        assert_eq!(text(&r), "H bob: hi", "{months}");
        assert_eq!(
            plus_style(&r),
            Some((Some(ink), ultimate)),
            "{months} months in"
        );
    }
    // the first day is already a member
    let first = UserLook {
        plus: Some(now()),
        ..Default::default()
    };
    assert_eq!(text(&rows(&first, EmoteMode::Text, None)), "H bob: hi");
    // a date in the future is no invented tenure: the first step
    let ahead = UserLook {
        plus: Some(now() + 10 * MONTH_SECS),
        ..Default::default()
    };
    assert_eq!(
        plus_style(&rows(&ahead, EmoteMode::Text, None)),
        Some((Some(Color::Cyan), false))
    );
}

#[test]
fn only_an_active_member_wears_it() {
    let none = UserLook::default();
    assert_eq!(text(&rows(&none, EmoteMode::Text, None)), "bob: hi");
    // a name colour or a paint is not a plus
    let painted = UserLook {
        color: Some("#ff0000".into()),
        ..Default::default()
    };
    assert_eq!(text(&rows(&painted, EmoteMode::Text, None)), "bob: hi");
}

#[test]
fn a_plus_mark_replaces_a_picked_badge_and_a_picked_badge_stands_alone_without_one() {
    let picked = |plus| UserLook {
        badge: heatsync_core::hsbadge::by_id("ember"),
        plus,
        ..Default::default()
    };
    let both = rows(
        &picked(Some(now() - 40 * MONTH_SECS)),
        EmoteMode::Text,
        None,
    );
    assert_eq!(text(&both), "H bob: hi", "one heatsync mark per name");
    let alone = rows(&picked(None), EmoteMode::Text, None);
    assert_eq!(text(&alone), "bob ▲: hi");
}

fn view<'a>(pics: &'a BadgePics, ch: &'a Channel, held: bool) -> BadgeView<'a> {
    BadgeView { pics, ch, held }
}

#[test]
fn the_art_is_heatsync_orgs_own_36px_still_named_by_the_step() {
    assert_eq!(
        url(0),
        "https://heatsync.org/assets/badges/sub/sub-000-36.png"
    );
    assert_eq!(
        url(59),
        "https://heatsync.org/assets/badges/sub/sub-048-36.png"
    );
    assert_eq!(
        url(120),
        "https://heatsync.org/assets/badges/sub/sub-120-36.png"
    );
    assert_eq!(url(u32::MAX), url(120));
}

#[test]
fn a_picture_tier_holds_the_slot_with_the_plus_then_draws_the_art_without_moving_a_cell() {
    let (pics, ch) = (
        BadgePics::new(true),
        Channel::new("room", Platform::Twitch, 10),
    );
    let user = member(13);
    let key = badge_key(&url(12));
    let waiting = EmoteStore::test_store(8, 16);
    let w = rows(
        &user,
        EmoteMode::Term(&waiting),
        Some(view(&pics, &ch, false)),
    );
    assert!(w[0].places.is_empty());
    assert_eq!(text(&w), "H  bob: hi", "the H holds the slot's first cell");
    let mut built = EmoteStore::test_store(8, 16);
    built.test_ready(&key, 2, &[100]);
    let r = rows(
        &user,
        EmoteMode::Term(&built),
        Some(view(&pics, &ch, false)),
    );
    assert_eq!(r[0].places.len(), 1);
    assert_eq!((r[0].places[0].col, r[0].places[0].w), (0, 2));
    assert_eq!(r[0].places[0].key, key);
    assert_eq!(
        r[0].line.width(),
        w[0].line.width(),
        "a landing picture moves nothing"
    );
    // another step's art is another picture: this one's is not ready
    let other = rows(
        &member(61),
        EmoteMode::Term(&built),
        Some(view(&pics, &ch, false)),
    );
    assert!(other[0].places.is_empty());
}

#[test]
fn letters_and_a_busy_picture_budget_keep_the_one_cell_plus() {
    let (pics, ch) = (
        BadgePics::new(true),
        Channel::new("room", Platform::Twitch, 10),
    );
    let user = member(13);
    let mut built = EmoteStore::test_store(8, 16);
    built.test_ready(&badge_key(&url(12)), 2, &[100]);
    // badges=letters: no view, a plain H
    let letters = rows(&user, EmoteMode::Term(&built), None);
    assert!(letters[0].places.is_empty());
    assert_eq!(text(&letters), "H bob: hi");
    // held (the budget has none left): the H alone, no blank kept for a picture that is not coming
    let held = rows(&user, EmoteMode::Term(&built), Some(view(&pics, &ch, true)));
    assert!(held[0].places.is_empty());
    assert_eq!(text(&held), "H bob: hi");
}

#[test]
fn a_picture_tier_asks_for_the_art_unless_letters_are_on() {
    let key = badge_key(&url(30));
    let none: Option<FbEmotes> = None;
    let mut st = Some(EmoteStore::test_store(8, 16));
    request(&mut st, &none, true, crate::zebra::Under::default(), 30);
    assert!(st.as_ref().unwrap().test_asked(&key));
    let mut off = Some(EmoteStore::test_store(8, 16));
    request(&mut off, &none, false, crate::zebra::Under::default(), 30);
    assert!(!off.as_ref().unwrap().test_asked(&key));
    // no loader at all (text only): nothing to ask
    let mut nothing = None;
    request(
        &mut nothing,
        &none,
        true,
        crate::zebra::Under::default(),
        30,
    );
}
