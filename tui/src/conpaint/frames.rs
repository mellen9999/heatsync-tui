//! the console law over whole frames: every row kind and overlay the client draws, each as a finished
//! frame, settled the way main settles it, then held to the same law as the row tests (no cell its own
//! backdrop, nothing left for the kernel to fold) in BOTH colour modes the console has.

use super::tests::{assert_settled, TIERS};
use super::*;
use crate::app::{App, InputMode};
use crate::input::handle_key;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::{mock, Pin, Platform};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn press(a: &mut App, code: KeyCode) {
    handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_in(a: &mut App, text: &str) {
    for c in text.chars() {
        press(a, KeyCode::Char(c));
    }
}

fn say(a: &mut App, user: &str, text: &str) {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", user, text, 1);
    m.extra.send = None;
    m.uid = Some("7".into());
    a.channels[0].record(m, 1);
}

/// the frame as main hands it to the terminal: drawn, then settled.
fn settled(a: &App, tier: Tier) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(100, 30)).unwrap();
    t.draw(|f| {
        crate::draw::ui(f, a);
        settle_in(f.buffer_mut(), tier);
    })
    .unwrap();
    t.backend().buffer().clone()
}

fn busy() -> App {
    let mut a = app();
    a.focus = 0;
    mock::showcase(&mut a.channels[..1]);
    for i in 0..12 {
        say(
            &mut a,
            if i % 3 == 0 { "pogger" } else { "u" },
            &format!("POG line {i} @mel"),
        );
    }
    a.channels[1].record(
        crate::sendmark::stand_in(Platform::Kick, "ex_p5", "x", "unread in the other tab", 1),
        1,
    );
    a
}

fn emotes(a: &mut App) {
    use heatsync_core::emote::{Emote, EmoteSet};
    let em = |n: &str| Emote {
        name: n.into(),
        url: format!("u/{n}"),
        provider: "7tv".into(),
        id: n.into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    };
    a.emotes[0] = EmoteSet::from_list([em("PogU"), em("PogO"), em("PogChamp")]).into();
}

/// the demo's `scene` tab as the focused one: a folded run, a muted line, a line of every word-rule colour.
fn scene() -> App {
    let mut a = app();
    let mut c = Vec::new();
    mock::scene(&mut c);
    a.channels.push(c.remove(0));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    a.people = heatsync_core::people::People::parse(&mock::people_text());
    a.rules = crate::rulecmd::load(&a.people);
    crate::filters::refilter(&mut a);
    a.focus = a.channels.len() - 1;
    a
}

/// every row kind and overlay, each as an app ready to draw.
pub(crate) fn cases() -> Vec<(&'static str, App)> {
    let mut cases: Vec<(&'static str, App)> = Vec::new();
    cases.push(("busy tab, unread tab, showcase rows", busy()));

    let mut a = busy();
    a.channels[0].set_pin(Some(Pin {
        id: "p".into(),
        user: "mod".into(),
        text: "read the rules".into(),
    }));
    cases.push(("pin banner", a));

    let mut a = busy();
    a.mode = InputMode::Insert;
    type_in(&mut a, "/ti");
    assert!(a.tab_pick.as_ref().is_some_and(|p| p.is_cmds()));
    cases.push(("/ command list", a));

    let mut a = busy();
    emotes(&mut a);
    a.mode = InputMode::Insert;
    type_in(&mut a, "hi :po");
    assert!(a.tab_pick.as_ref().is_some_and(|p| p.is_colon()));
    cases.push((": emote list", a));

    let mut a = busy();
    press(&mut a, KeyCode::Char('/'));
    type_in(&mut a, "POG");
    cases.push(("search with hits", a));

    let mut a = busy();
    press(&mut a, KeyCode::Char('v'));
    press(&mut a, KeyCode::Char('c'));
    assert!(a.mode == InputMode::Card, "the card opened");
    cases.push(("user card", a));

    let mut a = busy();
    a.mode = InputMode::Keys(0);
    cases.push(("key help", a));

    let mut a = busy();
    press(&mut a, KeyCode::Char('v'));
    cases.push(("cursor + read line", a));

    cases.push(("scene: word rules, muted line, folded run", scene()));

    // a prediction up (and a pin above it): the live one's clock, the locked word, the closed one
    for (name, i) in [
        ("prediction taking bets", 0),
        ("prediction locked", 1),
        ("prediction closed", 2),
    ] {
        let mut a = busy();
        let now = crate::clock::now_secs() as i64;
        let p = mock::predictions(now).remove(i).1;
        a.preds = crate::prednet::Preds::seeded(vec![("x_7".into(), p)]);
        a.channels[0].set_pin(Some(Pin {
            id: "p".into(),
            user: "mod".into(),
            text: "read the rules".into(),
        }));
        cases.push((name, a));
    }

    let mut a = scene();
    press(&mut a, KeyCode::Char('v'));
    for _ in 0..3 {
        press(&mut a, KeyCode::Char('k'));
    }
    press(&mut a, KeyCode::Enter);
    cases.push(("scene: a folded run opened under the cursor", a));

    let mut a = busy();
    press(&mut a, KeyCode::Char('s'));
    assert!(a.mode == InputMode::Settings, "the settings opened");
    cases.push(("settings", a));

    let mut a = busy();
    press(&mut a, KeyCode::Char('m'));
    assert!(a.mode == InputMode::Manage, "the tab list opened");
    cases.push(("tab list", a));

    let mut a = busy();
    a.status = Some("couldn't send".into());
    cases.push(("an error in the footer", a));

    let mut a = busy();
    press(&mut a, KeyCode::Char('o'));
    cases.push(("channel picker", a));

    cases
}

#[test]
fn every_row_kind_and_overlay_keeps_the_law_as_a_whole_frame() {
    for (label, a) in &cases() {
        for t in TIERS {
            assert_settled(label, &settled(a, t), false, t);
        }
    }
}
