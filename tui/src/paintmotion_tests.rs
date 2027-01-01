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

pub(crate) const ID: &str = "73";
const COLS: u16 = 80;
/// a step of the paint clock, far from 0 (0 is the rest frame).
pub(crate) const T0: u64 = 1_800_000_000_000;
pub(crate) const STEP: u64 = crate::paintclock::STEP_MS;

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
    app_with_look(look(hs))
}

pub(crate) fn app_with_look(look: UserLook) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Normal;
    crate::layout::pretend_colorterm(true);
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "hello there", 1);
    m.extra.send = None;
    m.extra.mine = false;
    m.uid = Some(ID.into());
    a.channels[0].record(m, 1);
    a.paints.insert_for_test(ID, look);
    a
}

fn screen(a: &App) -> Buffer {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(COLS, 24)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    t.backend().buffer().clone()
}

/// one frame at `ms` of the paint clock: the (fg, bg) of each cell of `word`.
pub(crate) fn frame(a: &App, ms: u64, word: &str) -> Vec<(Color, Color)> {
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

pub(crate) fn end(a: App) {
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
fn a_window_beside_the_one_in_front_still_asks_for_its_frames() {
    // a terminal cannot tell a window that is visible from one that is hidden: focus gates nothing. a frame
    // is asked for as long as a moving paint is on screen, the window in front or not
    let a = app_with(&sliding_paint());
    frame(&a, T0, "mellen");
    assert!(crate::paintclock::next_in().is_some());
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
    // the two scenes are timed key by key, side by side (moving first on one key, still first on the next),
    // so a runner that slows down or stalls partway slows both alike; each median is then of the same
    // conditions. two runs one after the other let a noisy stretch land on only one of them.
    let prime = |hs: &Value| {
        let a = many(hs);
        // the paint's own frame was drawn first, as the loop does: this is the step the keys land in
        crate::paintclock::begin_frame_at(T0);
        drop(screen(&a));
        crate::paintclock::end_frame();
        a
    };
    let mut am = prime(&scene_paint());
    let mut ast = prime(&still_paint());
    let cuts = crate::paintruns::made();
    let (mut mv, mut st): (Vec<Duration>, Vec<Duration>) = (Vec::new(), Vec::new());
    for k in 0..200u64 {
        let ms = T0 + 5 + k * 40;
        if k % 2 == 0 {
            mv.push(one_key_and_its_frame(&mut am, ms));
            st.push(one_key_and_its_frame(&mut ast, ms));
        } else {
            st.push(one_key_and_its_frame(&mut ast, ms));
            mv.push(one_key_and_its_frame(&mut am, ms));
        }
    }
    // 200 keys over 8 seconds, and not one new cut: the redraws kept the step
    assert_eq!(crate::paintruns::made(), cuts, "a key's redraw made a cut");
    let middle = |mut v: Vec<Duration>| {
        v.sort();
        v[v.len() / 2]
    };
    let moving = middle(mv);
    let still = middle(st);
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
fn input_waiting_always_goes_before_an_animation_frame_and_typing_holds_all_motion() {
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
    assert!(
        moving_ok(false),
        "a window beside the one in front moves too"
    );
    assert!(!moving_ok(true), "someone is typing");
}

#[test]
fn animation_resumes_by_itself_after_typing_and_never_stands_still_for_minutes_in_a_window_nobody_focuses(
) {
    // the stuck state the laptop showed: motion held for minutes. nothing but a key's own hold stops a frame,
    // and that hold ends by the clock: five minutes of steps, a key now and then, a window never in focus
    let mut gate = crate::sched::ChatGate::default();
    let t0 = Instant::now();
    let a = app_with(&sliding_paint());
    let mut stuck = 0;
    for k in 0..2400u64 {
        let now = t0 + Duration::from_millis(k * STEP);
        if k % 400 == 0 {
            gate.note_key(now); // a key
        }
        let ok = crate::sched::moving_ok(gate.typing(now));
        if k % 400 == 0 || k % 400 < (crate::sched::TYPING_HOLD.as_millis() as u64 / STEP) {
            assert!(!ok, "step {k}: typing holds motion");
        } else {
            assert!(ok, "step {k}: the hold is over, motion is let go");
        }
        frame(&a, T0 + k * STEP, "mellen");
        if crate::paintclock::next_in().is_none() {
            stuck += 1;
        }
    }
    assert_eq!(
        stuck, 0,
        "a moving paint on screen asks for its next frame at every step"
    );
    end(a);
}

/// a chat line from the painted name with a picture on it, and the terminal that draws it: a sixel store, inside
/// tmux that keeps the sixel itself (`tmux`), or bare.
fn pictured(hs: &Value, tmux: bool) -> App {
    let mut a = app_with(hs);
    let kappa = heatsync_core::emote::Emote {
        name: "Kappa".into(),
        url: "u/Kappa".into(),
        provider: "7tv".into(),
        id: "Kappa".into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    };
    a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([kappa]).into();
    let mut m =
        crate::sendmark::stand_in(Platform::Twitch, "x_7", "mellen", "hello Kappa Kappa", 2);
    m.extra.send = None;
    m.extra.mine = false;
    m.uid = Some(ID.into());
    a.channels[0].record(m, 2);
    let mut store = crate::emote::render::EmoteStore::test_store(8, 16);
    if tmux {
        store = store.test_in_tmux();
    } else {
        store = store.test_flattening();
    }
    store.test_ready_sixel("u/Kappa", &[60]);
    a.store = Some(store);
    a
}

/// one frame of the main loop's picture path at the paint instant `ms`, the way it runs: the tier says whether the
/// paints may move, the real draw is held, the cells it writes are told to the store, then the pictures go out
/// after the text. returns the bytes of picture written, and the cells the frame wrote.
fn picture_frame(
    a: &App,
    t: &mut ratatui::Terminal<crate::held::HeldBackend<Vec<u8>>>,
    ms: u64,
    follows_tier: bool,
) -> (usize, usize) {
    let store = a.store.as_ref().unwrap();
    // the loop sets this before every frame; a draw that did not would be the one before this fix
    crate::paintclock::follow_tier(follows_tier && crate::draw::emote_mode(a).keeps_pictures());
    store.begin_frame();
    crate::paintclock::begin_frame_at(ms);
    let drew = t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let area = drew.area;
    crate::paintclock::end_frame();
    let cells = t.backend().held_cells();
    store.cells_written(&cells);
    t.backend_mut().release().unwrap();
    let mut sent = Vec::new();
    store.blit(area, &mut sent).unwrap();
    (sent.len(), cells.len())
}

fn pictured_terminal() -> ratatui::Terminal<crate::held::HeldBackend<Vec<u8>>> {
    ratatui::Terminal::with_options(
        crate::held::HeldBackend::new(Vec::new()),
        ratatui::TerminalOptions {
            viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, COLS, 24)),
        },
    )
    .unwrap()
}

/// the pictures written by `steps` paint frames after the first (which writes them), and the cells those frames wrote.
fn pictures_over_paint_frames(
    tmux: bool,
    follows_tier: bool,
    hs: &Value,
    steps: u64,
) -> (usize, usize, usize) {
    let a = pictured(hs, tmux);
    let mut t = pictured_terminal();
    let (first, _) = picture_frame(&a, &mut t, T0, follows_tier);
    let (mut bytes, mut cells) = (0, 0);
    for k in 1..=steps {
        let (b, c) = picture_frame(&a, &mut t, T0 + k * STEP, follows_tier);
        bytes += b;
        cells += c;
    }
    end(a);
    (first, bytes, cells)
}

#[test]
fn a_paint_frame_writes_no_picture_in_a_bare_terminal_and_only_name_cells() {
    let (first, bytes, cells) = pictures_over_paint_frames(false, true, &scene_paint(), 12);
    assert!(first > 0, "the first frame writes the picture");
    assert!(cells > 0, "the name's cells did change: the paint moved");
    assert_eq!(
        bytes, 0,
        "no picture byte in 12 paint frames ({cells} cells written)"
    );
}

#[test]
fn a_paint_frame_writes_no_picture_in_tmux_that_keeps_the_sixel_either() {
    // tmux ends a frame by drawing every row it touched again from its own grid, and the pixels of every
    // picture on a row it touched go with it: a picture written per name cell changed is the flicker
    let (first, bytes, _) = pictures_over_paint_frames(true, true, &scene_paint(), 12);
    assert!(first > 0, "the first frame writes the picture");
    assert_eq!(bytes, 0, "no picture byte in 12 paint frames");
}

#[test]
fn the_flicker_was_tmux_drawing_the_rows_the_paint_wrote_again_and_every_picture_on_them_with_it() {
    // what a paint frame did before the tier held it: the same frames, the tier ignored
    let (first, bytes, cells) = pictures_over_paint_frames(true, false, &scene_paint(), 12);
    println!("tmux, paints let move: first {first} B, then {bytes} B of picture over 12 frames ({cells} cells)");
    assert!(
        bytes >= 12 * first / 2,
        "a picture written again per paint frame: {bytes} B over 12 frames"
    );
    // and the same frames in a bare terminal never touched a picture: the cells are the name's own
    let (_, bare, _) = pictures_over_paint_frames(false, false, &scene_paint(), 12);
    assert_eq!(bare, 0);
}

#[test]
fn the_paints_hold_still_where_tmux_keeps_the_pictures_and_move_where_it_does_not() {
    let moving = |tmux| {
        let a = pictured(&sliding_paint(), tmux);
        let mut t = pictured_terminal();
        picture_frame(&a, &mut t, T0, true);
        picture_frame(&a, &mut t, T0 + STEP, true);
        let asked = crate::paintclock::next_in().is_some();
        end(a);
        asked
    };
    assert!(moving(false), "a bare terminal asks for the paints' frames");
    assert!(!moving(true), "tmux keeping the sixel asks for none");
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
