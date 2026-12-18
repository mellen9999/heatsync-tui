//! the prediction row sits under the heat bar (and the pin), keeps its clock at the right edge
//! at any width, and is gone when there is nothing to show.

use crate::app::App;
use crate::special::tests::app;
use heatsync_core::pred::{Outcome, Pred, State};
use heatsync_core::{Pin, Platform};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use unicode_width::UnicodeWidthStr;

fn pred(state: State, ended: i64) -> Pred {
    let now = crate::clock::now_secs() as i64;
    Pred {
        id: "1".into(),
        title: "clutch it?".into(),
        state,
        opened: now - 20,
        ended,
        window: 120,
        outcomes: [("yes", 3), ("no", 1)]
            .map(|(t, p)| Outcome {
                title: t.into(),
                points: p,
                won: false,
            })
            .to_vec(),
    }
}

fn with(p: Pred) -> App {
    let mut a = app();
    a.focus = 0;
    let login = crate::prednet::login_of(&a.channels[0]).expect("a twitch tab");
    a.preds = crate::prednet::Preds::seeded(vec![(login, p)]);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "chatter", "hello there", 1);
    m.extra.send = None;
    a.channels[0].record(m, 1);
    a
}

fn screen(a: &App, w: u16, h: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| {
        let mode = crate::draw::emote_mode(a);
        crate::draw::draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let b = t.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

#[test]
fn an_open_one_is_one_row_under_the_heat_bar_with_the_clock_at_the_right_edge() {
    let rows = screen(&with(pred(State::Active, 0)), 60, 6);
    assert!(
        rows[1].starts_with("prediction clutch it? · yes 75% vs no 25%"),
        "{rows:?}"
    );
    assert!(rows[1].trim_end().ends_with("1:40"), "{rows:?}");
    assert_eq!(rows[1].width(), 60);
    assert!(
        rows[5].contains("hello there"),
        "chat still sits at the bottom: {rows:?}"
    );
}

#[test]
fn the_prediction_switch_off_takes_the_row_away_and_the_chat_gets_the_room() {
    let mut a = with(pred(State::Active, 0));
    assert!(screen(&a, 60, 6)[1].starts_with("prediction"));
    a.events.set(heatsync_core::events::Switch::Pred, false);
    let rows = screen(&a, 60, 6);
    assert!(rows.iter().all(|r| !r.contains("prediction")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("hello there")), "{rows:?}");
}

#[test]
fn a_pin_stays_above_it() {
    let mut a = with(pred(State::Locked, 0));
    a.channels[0].set_pin(Some(Pin {
        id: "p".into(),
        user: "mod".into(),
        text: "read the rules".into(),
    }));
    let rows = screen(&a, 60, 6);
    assert!(rows[1].contains("read the rules"), "{rows:?}");
    assert!(rows[2].starts_with("prediction"), "{rows:?}");
    assert!(rows[2].trim_end().ends_with("locked"), "{rows:?}");
}

#[test]
fn nothing_open_means_no_row_and_the_chat_gets_the_room() {
    let now = crate::clock::now_secs() as i64;
    // ended six minutes ago: gone
    let rows = screen(&with(pred(State::Resolved, now - 360)), 60, 6);
    assert!(rows.iter().all(|r| !r.contains("prediction")), "{rows:?}");
    // never had one
    let mut a = app();
    a.focus = 0;
    assert!(screen(&a, 60, 6).iter().all(|r| !r.contains("prediction")));
}

#[test]
fn a_narrow_pane_cuts_the_words_never_the_clock() {
    let rows = screen(&with(pred(State::Active, 0)), 24, 4);
    assert!(rows[1].trim_end().ends_with("1:40"), "{rows:?}");
    assert!(rows[1].width() <= 24, "{rows:?}");
}
