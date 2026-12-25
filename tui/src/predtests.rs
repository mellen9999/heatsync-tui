//! the prediction row sits at the top of the chat (under the pin), keeps its clock at the right edge
//! at any width, ends in a × that closes it (a click, or `X`), and is gone when there is nothing to show.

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
fn an_open_one_is_one_row_at_the_top_with_the_clock_at_the_right_edge() {
    let rows = screen(&with(pred(State::Active, 0)), 60, 6);
    assert!(
        rows[0].starts_with("prediction clutch it? · yes 75% vs no 25%"),
        "{rows:?}"
    );
    assert!(rows[0].trim_end().ends_with("1:40 ×"), "{rows:?}");
    assert_eq!(rows[0].width(), 60);
    assert!(
        rows[5].contains("hello there"),
        "chat still sits at the bottom: {rows:?}"
    );
}

#[test]
fn the_prediction_switch_off_takes_the_row_away_and_the_chat_gets_the_room() {
    let mut a = with(pred(State::Active, 0));
    assert!(screen(&a, 60, 6)[0].starts_with("prediction"));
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
    assert!(rows[0].contains("read the rules"), "{rows:?}");
    assert!(rows[1].starts_with("prediction"), "{rows:?}");
    assert!(rows[1].trim_end().ends_with("locked ×"), "{rows:?}");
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
    assert!(rows[0].trim_end().ends_with("1:40 ×"), "{rows:?}");
    assert!(rows[0].width() <= 24, "{rows:?}");
}

fn press(a: &mut App, c: char) {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    crate::input::handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

/// the app drawn whole once (the click map is filled while drawing), the screen's rows as text.
fn whole(a: &App) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(60, 8)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let b = t.backend().buffer();
    (0..8)
        .map(|y| (0..60).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect()
}

#[test]
fn the_x_sits_on_the_last_cell_of_the_row_and_is_a_click_target_only_with_the_mouse_on() {
    let mut a = with(pred(State::Active, 0));
    a.mouse = true;
    let rows = whole(&a);
    let at = rows
        .iter()
        .position(|r| r.starts_with("prediction"))
        .unwrap();
    assert!(rows[at].ends_with('×'), "{rows:?}");
    let h = a.hits.borrow();
    let hit = h
        .iter()
        .find(|h| matches!(h.what, crate::mouse::What::ClosePred(_)))
        .expect("the × is a target");
    assert_eq!((hit.y as usize, hit.x0, hit.x1), (at, 58, 60));
    drop(h);
    a.mouse = false;
    whole(&a);
    assert!(a.hits.borrow().is_empty(), "no mouse: no targets");
}

#[test]
fn a_click_on_the_x_closes_that_prediction_and_a_click_beside_it_does_not() {
    let mut a = with(pred(State::Active, 0));
    a.mouse = true;
    a.mode = crate::app::InputMode::Normal;
    let rows = whole(&a);
    let y = rows
        .iter()
        .position(|r| r.starts_with("prediction"))
        .unwrap() as u16;
    crate::mouse::click(&mut a, 40, y);
    assert!(
        whole(&a)[y as usize].starts_with("prediction"),
        "beside the ×"
    );
    crate::mouse::click(&mut a, 59, y);
    let rows = whole(&a);
    assert!(rows.iter().all(|r| !r.contains("prediction")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("hello there")), "{rows:?}");
}

#[test]
fn x_closes_it_says_so_and_a_prediction_with_a_new_id_shows_again() {
    let mut a = with(pred(State::Active, 0));
    a.mode = crate::app::InputMode::Normal;
    press(&mut a, 'X');
    assert_eq!(a.status.as_deref(), Some("prediction hidden"));
    assert!(whole(&a).iter().all(|r| !r.contains("clutch it?")));
    // nothing showing now: X says so and changes nothing
    press(&mut a, 'X');
    assert_eq!(a.status.as_deref(), Some("no prediction here"));
    // twitch opens another one (its own id): it shows
    let mut next = pred(State::Active, 0);
    next.id = "2".into();
    next.title = "second one?".into();
    let login = crate::prednet::login_of(&a.channels[0]).unwrap();
    a.preds.hold(&login, next);
    assert!(whole(&a).iter().any(|r| r.contains("second one?")));
}

#[test]
fn x_with_the_prediction_switch_off_or_no_prediction_hides_nothing() {
    let mut a = with(pred(State::Active, 0));
    a.mode = crate::app::InputMode::Normal;
    a.events.set(heatsync_core::events::Switch::Pred, false);
    press(&mut a, 'X');
    assert_eq!(a.status.as_deref(), Some("no prediction here"));
    // switched back on, the row was never closed
    a.events.set(heatsync_core::events::Switch::Pred, true);
    assert!(screen(&a, 60, 6)[0].starts_with("prediction"));
}
