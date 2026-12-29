//! a heatsync name paint in motion and with its scene, on the screen the app draws: the gradient and its
//! breath change from one step of the paint clock to the next, the plate and the weather are the cells
//! behind the name, the switches put it all back to a still plain look, and no paint work is done by a key.
//! the spec is the shape `/api/paints` answers with for a member whose paint breathes over a graveyard
//! with embers.

use heatsync_core::Platform;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

use crate::app::{App, InputMode};
use crate::paints::UserLook;

const ID: &str = "73";
const COLS: u16 = 80;
/// a step of the paint clock, far from 0 (0 is the rest frame).
const T0: u64 = 1_800_000_000_000;
const STEP: u64 = crate::paintclock::STEP_MS;

fn scene_paint() -> Value {
    json!({"paints": {ID: {"v": 2,
        "base": {"type": "linear", "angle": 45, "stops": [{"pos": 0, "color": "#ffb000"}]},
        "fill": {"hue": null, "angle": 45,
            "layers": [{"kind": "linear", "tilt": 0, "stops": [{"pos": 0, "color": "#ffb000"}], "motion": null}],
            "breathe": {"depth": 0.5, "speed": 1}},
        "glow": null,
        "scene": {
            "weather": {"id": "embers", "tint": "#ff000a", "speed": 1, "density": 1},
            "backdrop": {"id": "graveyard", "tint": "#808080", "speed": 1}},
        "effects": [{"id": "glitch", "speed": 1}, {"id": "swing", "speed": 0.85}, {"id": "pulse", "speed": 1}]}},
        "plus": {}, "colors": {}, "badges": {}})
}

fn sliding_paint() -> Value {
    json!({"paints": {ID: {"v": 2,
        "base": {"type": "linear", "angle": 90, "stops": [{"pos": 0, "color": "#ff0000"}, {"pos": 100, "color": "#0000ff"}]},
        "fill": {"angle": 90, "layers": [{"kind": "linear", "repeat": true, "tile": {"unit": "name", "size": 1},
            "stops": [{"pos": 0, "color": "#ff0000"}, {"pos": 50, "color": "#0000ff"}, {"pos": 100, "color": "#ff0000"}],
            "motion": {"type": "flow", "speed": 1, "reverse": false, "loop": "wrap"}}]},
        "effects": []}}, "plus": {}, "colors": {}, "badges": {}})
}

fn still_paint() -> Value {
    json!({"paints": {ID: {"v": 2,
        "base": {"type": "linear", "angle": 90, "stops": [{"pos": 0, "color": "#ff0000"}, {"pos": 100, "color": "#0000ff"}]},
        "fill": {"angle": 90, "layers": [{"kind": "linear",
            "stops": [{"pos": 0, "color": "#ff0000"}, {"pos": 100, "color": "#0000ff"}], "motion": null}],
            "hue": null, "breathe": null},
        "effects": []}}, "plus": {}, "colors": {}, "badges": {}})
}

fn look(hs: &Value) -> UserLook {
    let ids = vec![ID.to_string()];
    crate::paints::resolve(
        &ids,
        hs,
        &json!({"cosmetics": {ID: {"paint": null, "badge": null}}}),
    )[ID]
        .clone()
}

fn app_with(hs: &Value) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Normal;
    crate::layout::pretend_colorterm(true);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "hello there", 1);
    m.extra.send = None;
    m.extra.mine = false;
    m.uid = Some(ID.into());
    a.channels[0].record(m, 1);
    a.paints.insert_for_test(ID, look(hs));
    a
}

fn screen(a: &App) -> Buffer {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(COLS, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

/// one frame at `ms` of the paint clock: the (fg, bg) of each cell of `word`.
fn frame(a: &App, ms: u64, word: &str) -> Vec<(Color, Color)> {
    crate::paintclock::begin_frame_at(ms);
    let b = screen(a);
    crate::paintclock::end_frame();
    for y in 0..24 {
        let row: String = (0..COLS).map(|x| b[(x, y)].symbol()).collect();
        if let Some(at) = row.find(word) {
            return (at as u16..at as u16 + word.chars().count() as u16)
                .map(|x| (b[(x, y)].fg, b[(x, y)].bg))
                .collect();
        }
    }
    panic!("{word:?} is not on screen");
}

fn end(a: App) {
    drop(a);
    crate::layout::pretend_colorterm(false);
    crate::paintclock::begin_frame_at(0);
    crate::paintclock::set_off(false);
}

#[test]
fn a_gradient_that_slides_is_another_colour_at_each_step_and_comes_home_after_its_period() {
    let a = app_with(&sliding_paint());
    let f0 = frame(&a, T0, "mellen");
    let f1 = frame(&a, T0 + 5 * STEP, "mellen");
    let f2 = frame(&a, T0 + 11 * STEP, "mellen");
    assert_ne!(f0, f1, "the colours moved");
    assert_ne!(f1, f2);
    // one tile of one name takes 2.5s: 20 steps
    let home = frame(&a, T0 + 20 * STEP, "mellen");
    assert_eq!(f0, home, "a whole tile later it is where it began");
    // a name is one colour at a time in a frame no matter how many are drawn: the same instant, the same cells
    assert_eq!(
        frame(&a, T0 + 3, "mellen"),
        f0,
        "the instant is held to a step"
    );
    end(a);
}

#[test]
fn the_breath_dims_the_names_colour_and_brings_it_back() {
    let a = app_with(&scene_paint());
    let top = frame(&a, T0, "mellen");
    // the breath is 2.4s: its bottom is the middle of the period
    let low = frame(&a, T0 + 1200 - 1200 % STEP, "mellen");
    let rgb = |c: Color| match c {
        Color::Rgb(r, g, b) => r as u32 + g as u32 + b as u32,
        other => panic!("{other:?}"),
    };
    assert!(
        rgb(low[0].0) < rgb(top[0].0),
        "dimmer at the bottom of the breath"
    );
    end(a);
}

#[test]
fn the_scene_is_the_cells_behind_the_name_and_the_weather_twinkles_there() {
    let a = app_with(&scene_paint());
    let one = frame(&a, T0, "mellen");
    let two = frame(&a, T0 + 7 * STEP, "mellen");
    assert!(
        one.iter().all(|c| matches!(c.1, Color::Rgb(..))),
        "a plate under every letter: {one:?}"
    );
    let plate = Color::Rgb(0x20, 0x20, 0x20);
    assert!(
        one.iter().chain(&two).filter(|c| c.1 == plate).count() >= 4,
        "the graveyard's dark grey is the plate: {one:?}"
    );
    assert!(
        one.iter()
            .chain(&two)
            .any(|c| matches!(c.1, Color::Rgb(r, g, _) if r > 0x60 && g < 0x40)),
        "an ember cell is lit red over it"
    );
    let lit = |f: &[(Color, Color)]| f.iter().map(|c| c.1 != plate).collect::<Vec<_>>();
    // a few seconds of frames: the lit cells are not the same ones every time
    let seen: std::collections::HashSet<Vec<bool>> = (0..12)
        .map(|k| lit(&frame(&a, T0 + k * 8 * STEP, "mellen")))
        .collect();
    assert!(
        seen.len() > 1,
        "the embers move from one moment to the next: {seen:?}"
    );
    // the words after the name keep the row's own background
    crate::paintclock::begin_frame_at(T0);
    let b = screen(&a);
    let row = (0..24)
        .find(|&y| {
            (0..COLS)
                .map(|x| b[(x, y)].symbol())
                .collect::<String>()
                .contains("hello there")
        })
        .unwrap();
    let text_at = (0..COLS)
        .map(|x| b[(x, row)].symbol())
        .collect::<String>()
        .find("hello")
        .unwrap();
    assert_ne!(
        b[(text_at as u16, row)].bg,
        plate,
        "the plate stops with the name"
    );
    end(a);
}

#[test]
fn a_paint_that_holds_still_is_cut_once_and_never_asks_for_a_frame() {
    let a = app_with(&still_paint());
    frame(&a, T0, "mellen");
    assert_eq!(
        crate::paintclock::next_in(),
        None,
        "nothing on screen moves: the loop sleeps"
    );
    let before = crate::paintruns::made();
    for k in 1..6 {
        frame(&a, T0 + k * STEP, "mellen");
    }
    assert_eq!(
        crate::paintruns::made(),
        before,
        "five steps on, no new cut"
    );
    end(a);
}

#[test]
fn a_moving_paint_on_screen_asks_for_the_next_step_and_the_one_scrolled_away_does_not() {
    let mut a = app_with(&sliding_paint());
    frame(&a, T0, "mellen");
    assert!(crate::paintclock::next_in().is_some_and(|d| d <= Duration::from_millis(STEP)));
    // the chatter loses the paint: the next frame holds nothing that moves
    a.paints.insert_for_test(ID, look(&still_paint()));
    frame(&a, T0 + STEP, "mellen");
    assert_eq!(crate::paintclock::next_in(), None);
    end(a);
}

#[test]
fn an_unfocused_window_is_asked_for_nothing() {
    let a = app_with(&sliding_paint());
    frame(&a, T0, "mellen");
    crate::paintclock::set_away(true);
    assert_eq!(crate::paintclock::next_in(), None);
    assert!(!crate::paintclock::due());
    crate::paintclock::set_away(false);
    end(a);
}

#[test]
fn with_motion_off_the_paint_sits_at_its_rest_frame_with_its_plate_and_asks_for_nothing() {
    crate::paintclock::set_off(true);
    let a = app_with(&scene_paint());
    let one = frame(&a, T0, "mellen");
    let two = frame(&a, T0 + 9 * STEP, "mellen");
    assert_eq!(one, two, "the same cells at every moment");
    assert!(
        one.iter().all(|c| matches!(c.1, Color::Rgb(..))),
        "the plate stays: the scene at its rest"
    );
    assert_eq!(crate::paintclock::next_in(), None);
    assert!(!crate::paintclock::due());
    end(a);
}

#[test]
fn the_emotes_held_still_hold_the_paints_too() {
    let a = app_with(&sliding_paint());
    crate::emote::switch::set_still(true);
    let one = frame(&a, T0, "mellen");
    let two = frame(&a, T0 + 5 * STEP, "mellen");
    crate::emote::switch::set_still(false);
    assert_eq!(one, two);
    end(a);
}

#[test]
fn a_hidden_paint_is_a_plain_name_with_no_plate() {
    let mut a = app_with(&scene_paint());
    a.hidden_paints.insert(ID.to_string());
    let f = frame(&a, T0, "mellen");
    assert!(
        f.iter().all(|c| !matches!(c.1, Color::Rgb(..))),
        "no plate: {f:?}"
    );
    assert!(f.windows(2).all(|w| w[0].0 == w[1].0), "one colour");
    end(a);
}

#[test]
fn a_cutout_row_keeps_its_black_cutout_not_the_plate() {
    let run = crate::paintruns::runs(&look(&scene_paint()).paint.unwrap(), "mellen", true);
    assert!(run.iter().all(|r| r.bg.is_some()));
    let cut = crate::fill::cutout(ratatui::style::Style::default());
    for r in run.iter() {
        assert_eq!(
            r.dress(cut).bg,
            cut.bg,
            "the cutout is the name's own ground there"
        );
        assert_eq!(r.dress(cut).fg, Some(r.fg));
    }
}

#[test]
fn a_key_does_no_paint_work_and_its_redraw_in_the_same_step_makes_no_new_cut() {
    let mut a = app_with(&scene_paint());
    a.mode = InputMode::Insert;
    frame(&a, T0, "mellen");
    let cuts = crate::paintruns::made();
    for c in "hello".chars() {
        crate::input::handle_key(
            &mut a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char(c),
                crossterm::event::KeyModifiers::NONE,
            ),
        );
    }
    assert_eq!(
        crate::paintruns::made(),
        cuts,
        "five keys, no paint cut: nothing runs on a keystroke"
    );
    // the screen those keys ask for, in the same step, draws from the held cuts
    frame(&a, T0 + 7, "mellen");
    assert_eq!(
        crate::paintruns::made(),
        cuts,
        "the redraw reads what the step already made"
    );
    end(a);
}

/// the whole of what a key costs while paints move: the key, then the frame it asks for. the frame reads the
/// cuts the step already made, so forty moving names cost what forty still ones do.
#[test]
fn a_key_while_forty_names_move_costs_what_it_does_with_forty_still_ones() {
    fn many(hs: &Value) -> App {
        let mut a = app_with(hs);
        for n in 0..40 {
            let id = format!("{}", 1000 + n);
            let mut m = crate::sendmark::stand_in(
                Platform::Twitch,
                "x_7",
                &format!("name{n:02}"),
                "words go here",
                2 + n,
            );
            m.extra.send = None;
            m.extra.mine = false;
            m.uid = Some(id.clone());
            a.channels[0].record(m, 2 + n);
            a.paints.insert_for_test(&id, look(hs));
        }
        a.mode = InputMode::Insert;
        a
    }
    /// one key and the frame it asks for. `ms` is the clock: it moves 40ms a key, so over the run the paint
    /// step would move on if the redraw were let to.
    fn one_key_and_its_frame(a: &mut App, ms: u64) -> Duration {
        crate::paintclock::note_key_at(ms);
        crate::paintclock::begin_at(ms, false);
        let t = Instant::now();
        crate::input::handle_key(
            a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('x'),
                crossterm::event::KeyModifiers::NONE,
            ),
        );
        let b = screen(a);
        let took = t.elapsed();
        crate::paintclock::end_frame();
        assert!(b.area.width > 0);
        took
    }
    let median = |hs: &Value| {
        let mut a = many(hs);
        // the paint's own frame was drawn first, as the loop does: this is the step the keys land in
        crate::paintclock::begin_frame_at(T0);
        drop(screen(&a));
        crate::paintclock::end_frame();
        let cuts = crate::paintruns::made();
        let mut v: Vec<Duration> = (0..200)
            .map(|k| one_key_and_its_frame(&mut a, T0 + 5 + k * 40))
            .collect();
        // 200 keys over 8 seconds, and not one new cut: the redraws kept the step
        assert_eq!(crate::paintruns::made(), cuts, "a key's redraw made a cut");
        v.sort();
        v[v.len() / 2]
    };
    let moving = median(&scene_paint());
    let still = median(&still_paint());
    // for the record: the same keys with the redraw let to move the step on (every key a fresh step, so
    // forty names are cut again each time): what a key cost before it kept the step
    let fresh = {
        let mut a = many(&scene_paint());
        let mut v: Vec<Duration> = (0..200)
            .map(|k| {
                let ms = T0 + k * STEP;
                crate::paintclock::begin_frame_at(ms);
                let t = Instant::now();
                drop(screen(&a));
                let took = t.elapsed();
                crate::paintclock::end_frame();
                a.mode = InputMode::Insert;
                took
            })
            .collect();
        v.sort();
        v[v.len() / 2]
    };
    eprintln!("(a redraw on a fresh step, forty names cut again: {fresh:?})");
    eprintln!(
        "a key and its frame, forty names, median of 200: moving {moving:?}, still {still:?}"
    );
    assert!(moving < Duration::from_millis(33), "moving: {moving:?}");
    // the same work, within noise (the plate puts a background on each name's cells)
    assert!(
        moving < still + still / 4 + Duration::from_micros(150),
        "moving {moving:?} vs still {still:?}"
    );
    crate::layout::pretend_colorterm(false);
    crate::paintclock::begin_frame_at(0);
}

#[test]
fn input_waiting_always_goes_before_an_animation_frame_and_typing_or_a_window_away_hold_all_motion()
{
    use crate::sched::{animation_frame, moving_ok};
    assert!(animation_frame(true, false));
    assert!(
        !animation_frame(true, true),
        "a key waits: it is read first"
    );
    assert!(
        !animation_frame(false, false),
        "nothing wanted, nothing drawn"
    );
    assert!(moving_ok(false, false));
    assert!(!moving_ok(true, false), "a window nobody looks at");
    assert!(!moving_ok(false, true), "someone is typing");
}

/// cpu seconds this process has used, user and system.
#[cfg(unix)]
fn cpu_secs() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes only into the timespec handed to it.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// the cost of a screenful of moving names against the same screen held still, drawn the way the loop draws
/// it (one frame a step, escape codes written to a sink): `cargo test --profile fasttest -p heatsync-tui
/// paint_idle_cpu -- --ignored --nocapture`. a report, not a gate: the numbers depend on the machine.
#[cfg(unix)]
#[test]
#[ignore = "a measurement, run by hand"]
fn paint_idle_cpu_report() {
    let hs = scene_paint();
    let mut a = app_with(&hs);
    for n in 0..22 {
        let id = format!("{}", 1000 + n);
        let mut m = crate::sendmark::stand_in(
            Platform::Twitch,
            "x_7",
            &format!("chatter{n:02}"),
            "a line of chat",
            2 + n,
        );
        m.extra.send = None;
        m.extra.mine = false;
        m.uid = Some(id.clone());
        a.channels[0].record(m, 2 + n);
        a.paints.insert_for_test(&id, look(&hs));
    }
    let mut term =
        ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(std::io::sink())).unwrap();
    term.resize(ratatui::layout::Rect::new(0, 0, 120, 40))
        .unwrap();
    let run = |a: &App, term: &mut ratatui::Terminal<_>| {
        let secs = 6;
        let (c0, t0) = (cpu_secs(), Instant::now());
        let mut frames = 0u32;
        let mut ms = T0;
        while t0.elapsed() < Duration::from_secs(secs) {
            // the loop draws a frame when something changed or a moving paint wants one, never otherwise
            if frames == 0 || crate::paintclock::next_in().is_some() {
                crate::paintclock::begin_frame_at(ms);
                term.draw(|f| crate::draw::ui(f, a)).unwrap();
                crate::paintclock::end_frame();
                frames += 1;
            }
            let wait = crate::paintclock::next_in().unwrap_or(Duration::from_millis(200));
            std::thread::sleep(wait);
            ms += wait.as_millis().max(1) as u64;
        }
        let wall = t0.elapsed().as_secs_f64();
        (frames, (cpu_secs() - c0) / wall * 100.0)
    };
    crate::paintclock::set_off(true);
    let (f_off, cpu_off) = run(&a, &mut term);
    crate::paintclock::set_off(false);
    let (f_on, cpu_on) = run(&a, &mut term);
    eprintln!("names animating: 23 on screen; off: {f_off} frames, {cpu_off:.2}% cpu; on: {f_on} frames, {cpu_on:.2}% cpu");
    end(a);
}
