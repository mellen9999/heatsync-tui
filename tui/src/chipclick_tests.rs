//! a mouse click on a send chip: a plain click sends to that channel alone, ctrl or shift + click adds it (or takes
//! it out), never the last one out; a struck chip switches as it always did; the keys that pick channels are
//! unchanged. the chips are click targets only with the mouse on.

use crate::app::{App, InputMode};
use crate::input::handle_key;
use crate::mouse::What;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;

/// one tab, one channel on each of twitch, kick and youtube: `[T] [K] [Y]`, the line going to twitch.
fn tab() -> App {
    let mut a = app();
    a.channels[0].extra = vec![
        (Platform::Kick, "x_7".into()),
        (Platform::Youtube, "x7live".into()),
    ];
    a.channels[0].send = Default::default();
    a.focus = 0;
    a.mouse = true;
    a.mode = InputMode::Insert;
    a
}

fn drawn(a: &App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 8)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..8)
        .map(|y| (0..60).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

/// the cell of chip `i`, from the click map the draw fills.
fn cell(a: &App, i: usize) -> (u16, u16) {
    drawn(a);
    let h = a.hits.borrow();
    let hit = h
        .iter()
        .find(|h| h.what == What::Chip(i))
        .expect("the chip is a target");
    (hit.x0 + 1, hit.y)
}

fn click(a: &mut App, i: usize, mods: KeyModifiers) {
    let (x, y) = cell(a, i);
    crate::mouse::click_with(a, x, y, mods);
}

/// the platforms the line goes to now, in the tab's order.
fn goes_to(a: &App) -> Vec<Platform> {
    a.channels[0]
        .send_legs(&[], &|_, _| false, None)
        .iter()
        .map(|l| l.0)
        .collect()
}

use Platform::{Kick as K, Twitch as T, Youtube as Y};

#[test]
fn the_chips_are_click_targets_in_the_tabs_order_only_with_the_mouse_on() {
    let mut a = tab();
    let rows = drawn(&a);
    assert!(rows.iter().any(|r| r.contains("[T] [K] [Y]")), "{rows:?}");
    let h = a.hits.borrow();
    let chips: Vec<_> = h
        .iter()
        .filter_map(|h| match h.what {
            What::Chip(i) => Some((
                i,
                rows[h.y as usize]
                    .chars()
                    .skip(h.x0 as usize)
                    .take((h.x1 - h.x0) as usize)
                    .collect::<String>(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        chips,
        [(0, "[T]".into()), (1, "[K]".into()), (2, "[Y]".into())],
        "each target is exactly the cells of its chip"
    );
    drop(h);
    a.mouse = false;
    drawn(&a);
    assert!(a.hits.borrow().is_empty(), "no mouse: no targets");
}

#[test]
fn a_plain_click_sends_to_that_channel_alone() {
    let mut a = tab();
    click(&mut a, 1, KeyModifiers::NONE);
    assert_eq!(goes_to(&a), [K], "kick alone, twitch out");
    click(&mut a, 2, KeyModifiers::NONE);
    assert_eq!(goes_to(&a), [Y]);
    // two on, a plain click on one of them: the other leaves
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('!'), KeyModifiers::ALT | KeyModifiers::SHIFT),
    );
    assert_eq!(goes_to(&a), [T, Y]);
    click(&mut a, 0, KeyModifiers::NONE);
    assert_eq!(goes_to(&a), [T]);
    // the only one on, clicked again: nothing moves, nothing is said
    click(&mut a, 0, KeyModifiers::NONE);
    assert_eq!(goes_to(&a), [T]);
    assert!(a.status.is_none());
}

#[test]
fn ctrl_or_shift_click_adds_a_second_chat_and_takes_it_out_never_the_last() {
    let mut a = tab();
    click(&mut a, 1, KeyModifiers::CONTROL);
    assert_eq!(goes_to(&a), [T, K]);
    click(&mut a, 2, KeyModifiers::SHIFT);
    assert_eq!(goes_to(&a), [T, K, Y]);
    click(&mut a, 1, KeyModifiers::SHIFT);
    assert_eq!(goes_to(&a), [T, Y]);
    click(&mut a, 0, KeyModifiers::CONTROL);
    assert_eq!(goes_to(&a), [Y]);
    click(&mut a, 2, KeyModifiers::CONTROL);
    assert_eq!(goes_to(&a), [Y], "never the last one out");
    assert!(a.status.is_some(), "it says why");
}

#[test]
fn the_keys_still_pick_chats_as_before() {
    let mut a = tab();
    // alt+shift+2: kick joins (the add path); ctrl-n steps to the next one alone
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::ALT | KeyModifiers::SHIFT),
    );
    assert_eq!(goes_to(&a), [T, K]);
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL),
    );
    assert_eq!(goes_to(&a).len(), 1);
}

#[test]
fn a_struck_chip_switches_in_and_out_on_a_plain_click_as_it_always_did() {
    // kick cannot be sent on: its chip is struck. a plain click flips it as alt+shift+2 does
    let mut a = tab();
    a.unlinked.insert(K);
    let mut keyed = tab();
    keyed.unlinked.insert(K);
    click(&mut a, 1, KeyModifiers::NONE);
    handle_key(
        &mut keyed,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::ALT | KeyModifiers::SHIFT),
    );
    assert_eq!(goes_to(&a), goes_to(&keyed));
    assert_eq!(goes_to(&a), [T, K], "in beside twitch, not alone");
}

#[test]
fn a_struck_chip_says_why_in_the_status_line_and_a_plain_one_says_nothing() {
    use heatsync_core::i18n::tr;
    let mut a = tab();
    a.unlinked.insert(K);
    a.live_tabs.mark_off_air("x7live", true);
    click(&mut a, 1, KeyModifiers::NONE);
    assert_eq!(a.status.as_deref(), Some(tr("input.status_no_login_kick")));
    a.status = None;
    click(&mut a, 2, KeyModifiers::NONE);
    assert_eq!(
        a.status.as_deref(),
        Some(tr("proto.yt_not_live")),
        "youtube off the air"
    );
    // the key says it as well
    a.status = None;
    handle_key(
        &mut a,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::ALT | KeyModifiers::SHIFT),
    );
    assert_eq!(a.status.as_deref(), Some(tr("input.status_no_login_kick")));
    // a plain chip: nothing said
    a.status = None;
    click(&mut a, 0, KeyModifiers::NONE);
    assert_eq!(a.status, None);
}

#[test]
fn a_click_that_is_not_on_a_chip_still_needs_no_modifier_for_the_other_targets() {
    // a link is opened by a plain click only: ctrl or shift on it does nothing new
    let mut a = tab();
    let before = goes_to(&a);
    crate::mouse::click_with(&mut a, 0, 0, KeyModifiers::CONTROL);
    assert_eq!(goes_to(&a), before);
}

/// a store that holds twitch's and kick's logos, built
fn logo_store() -> crate::emote::render::EmoteStore {
    use crate::emote::{logo, render::mark_key};
    let mut s = crate::emote::render::EmoteStore::test_store(8, 16);
    for p in [T, K] {
        s.test_ready(&mark_key(logo::url(p)), logo::cells(p, 8, 16), &[100]);
    }
    s
}

#[test]
fn the_twitch_and_kick_chips_are_their_logos_where_pictures_draw_and_youtube_keeps_its_letter() {
    let mut a = tab();
    a.store = Some(logo_store());
    let rows = drawn(&a);
    assert!(
        !rows.iter().any(|r| r.contains("[T]") || r.contains("[K]")),
        "the logos stand where the letters did: {rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.contains("[Y]")),
        "youtube's icon links to a video and a chip is no link: {rows:?}"
    );
    // the click map follows the logos' own width: two cells each, youtube's three letters
    let h = a.hits.borrow();
    let width = |i: usize| {
        h.iter()
            .find(|h| h.what == What::Chip(i))
            .map(|h| h.x1 - h.x0)
    };
    assert_eq!((width(0), width(1), width(2)), (Some(2), Some(2), Some(3)));
    drop(h);
    // pictures off (letters): the chips are what they were
    a.badges.set_on(false);
    let rows = drawn(&a);
    assert!(rows.iter().any(|r| r.contains("[T] [K] [Y]")), "{rows:?}");
}

/// inside tmux's own sixel the pictures are counted: the chips' logos draw, and take their pictures from the
/// frame's cap before the box or the chat does. a cap too short to hold them keeps the letters.
#[test]
fn inside_tmux_the_chips_are_their_logos_and_are_counted_first() {
    let mut a = tab();
    a.store = Some(logo_store().test_in_tmux());
    let rows = drawn(&a);
    assert!(
        !rows.iter().any(|r| r.contains("[T]") || r.contains("[K]")),
        "the logos stand where the letters did, inside tmux too: {rows:?}"
    );
    let mode = crate::draw::emote_mode(&a);
    let cap = crate::draw::budget(mode).left().expect("tmux counts");
    assert_eq!(
        crate::draw::frame_budget(&a, mode).left(),
        Some(cap - 2),
        "twitch's and kick's chips took one picture each"
    );
    // not typing: no chips, nothing taken
    a.mode = InputMode::Normal;
    let mode = crate::draw::emote_mode(&a);
    assert_eq!(crate::draw::frame_budget(&a, mode).left(), Some(cap));
    // a cap too short to hold the chips: the letters, and nothing taken
    let mut a = tab();
    a.store = Some(logo_store().test_in_tmux().test_capped_at(4));
    let rows = drawn(&a);
    assert!(rows.iter().any(|r| r.contains("[T] [K] [Y]")), "{rows:?}");
    let mode = crate::draw::emote_mode(&a);
    assert_eq!(crate::draw::frame_budget(&a, mode).left(), Some(4));
}
