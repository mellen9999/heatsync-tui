//! a 7tv picture paint that moves (an animated webp under `url`: 115 of the catalogue's 145 picture paints)
//! moves on a name in the terminal. the paint is a real `/api/cosmetics/batch` row and its real picture
//! (a white bar sweeping over a clear 64x32 webp: 23 frames of 20ms, then a clear second): the name wears its own colour where
//! the bar is not, the bar crosses it on the paint clock, motion off leaves it at rest, and a frame asks for
//! the next only while the name is on screen.

use heatsync_core::paint::Paint;
use ratatui::style::Color;
use serde_json::Value;

use crate::paintmotion_tests::{app_with_look, end, frame, ID, STEP, T0};
use crate::paints::{resolve, UserLook};
use crate::paintswatch;

const FILE: &[u8] = include_bytes!("../tests/fixtures/paint-animated.webp");
const ROW: &str = include_str!("../tests/fixtures/stv-paint-animated-url.json");
/// the loop of the file: 23 frames of 20ms and a second. `LOOP0` is an instant the loop starts at that is also a
/// whole step of the paint clock (lcm of 1460 and 125), so the steps after it are the frames at 0, 125, 250, 375ms
const LOOP: u64 = 36_500;
const LOOP0: u64 = T0 - T0 % LOOP;
const STILL: &str = "https://cdn.7tv.app/paint/01FQB6K5T0000BDD0YMN21KEXX/layer/01JAMR1DWJ14HBYADTC6Q634WR/1x_static.webp";

fn moving() -> Paint {
    match paintswatch::of_bytes(FILE) {
        paintswatch::Read::Got(p) => p,
        other => panic!("{other:?}"),
    }
}

fn wearing(p: Paint) -> UserLook {
    UserLook {
        paint: Some(p),
        stv: true,
        ..Default::default()
    }
}

/// the colour the name wears with no paint at all.
fn own() -> Color {
    let a = app_with_look(UserLook::default());
    let c = frame(&a, T0, "mellen")[0].0;
    end(a);
    c
}

#[test]
fn the_row_names_its_still_and_the_picture_is_read_as_a_film_not_a_strip() {
    let row: Value = serde_json::from_str(ROW).unwrap();
    let ids = vec![ID.to_string()];
    let stv = serde_json::json!({"cosmetics": {ID: {"paint": row, "badge": null}}});
    let got = &resolve(&ids, &serde_json::json!({}), &stv)[ID];
    assert!(got.paint.is_none() && got.stv, "a picture waits to be read");
    assert_eq!(got.swatch.as_deref(), Some(STILL));
    let frames = paintswatch::film(FILE).expect("an animated webp has frames");
    assert_eq!(frames.len(), 24);
    // 23 steps of the shine at 20ms, then a clear second before it comes round again
    assert!(frames[..23].iter().all(|f| f.0 == 20));
    assert_eq!(frames[23].0, 1000);
    assert!(frames.iter().all(|f| f.1.len() == 16));
    // frame 0 is clear (the bar has not come in), a later one has it opaque somewhere
    assert!(frames[0].1.iter().all(|c| c[3] < 40), "{:?}", frames[0].1);
    assert!(frames
        .iter()
        .any(|f| f.1.iter().any(|c| c[3] > 200 && c[0] > 200)));
    let p = moving();
    assert!(p.animated() && p.film.is_some());
    // the old read of the same file (its first frame, as a strip) never moved: the bug this is the fix for
    let old = paintswatch::strip(FILE).and_then(|c| Paint::from_strip(&c));
    assert!(old.is_none_or(|p| !p.animated()));
    // a picture that does not move is still the old strip, no film
    let still = paintswatch::of_bytes(include_bytes!("../tests/fixtures/paint-lossy.webp"));
    assert!(matches!(still, paintswatch::Read::Got(p) if p.film.is_none() && !p.animated()));
}

#[test]
fn the_bar_crosses_the_name_on_the_paint_clock_and_the_rest_keeps_the_names_own_colour() {
    let own = own();
    let a = app_with_look(wearing(moving()));
    // the loop is 480ms and a step 125: T0 is a whole number of loops, so a step is its own slice of one
    let frames: Vec<_> = (0..4)
        .map(|k| frame(&a, LOOP0 + k * STEP, "mellen"))
        .collect();
    assert!(
        frames.iter().any(|f| f.iter().any(|c| c.0 != own)),
        "the bar is on the name in some frame: {frames:?}"
    );
    assert!(
        frames.iter().any(|f| f.iter().any(|c| c.0 == own)),
        "the name's own colour shows where the bar is not: want {own:?} in {frames:?}"
    );
    let moved = (1..4).filter(|k| frames[*k] != frames[0]).count();
    assert!(
        moved >= 2,
        "it is another picture at most steps: {frames:?}"
    );
    // the same instant is the same cells, and the loop comes round
    assert_eq!(frame(&a, LOOP0 + 3, "mellen"), frames[0]);
    assert_eq!(frame(&a, LOOP0 + LOOP, "mellen"), frames[0]);
    end(a);
}

#[test]
fn it_asks_for_frames_only_while_on_screen_and_holds_the_rest_frame_with_motion_off() {
    let own = own();
    let a = app_with_look(wearing(moving()));
    frame(&a, T0 + STEP, "mellen");
    assert!(
        crate::paintclock::next_in().is_some(),
        "a moving name asks for the next step"
    );
    // a frame is cut once per step, however many times it is drawn
    let before = crate::paintruns::made();
    frame(&a, T0 + 2 * STEP, "mellen");
    frame(&a, T0 + 2 * STEP + 5, "mellen");
    assert_eq!(crate::paintruns::made() - before, 1);
    crate::paintclock::set_off(true);
    let rest = frame(&a, T0 + 2 * STEP, "mellen");
    assert_eq!(
        crate::paintclock::next_in(),
        None,
        "motion off asks for nothing"
    );
    assert_eq!(
        rest,
        frame(&a, T0 + 5 * STEP, "mellen"),
        "held at its first frame"
    );
    assert!(
        rest.iter().filter(|c| c.0 != own).count() <= 1,
        "the bar is not in the first frame: {rest:?}"
    );
    // the chatter loses the paint: nothing on screen moves
    crate::paintclock::set_off(false);
    let b = app_with_look(UserLook::default());
    frame(&b, T0 + STEP, "mellen");
    assert_eq!(crate::paintclock::next_in(), None);
    end(b);
    end(a);
}

#[test]
fn a_256_colour_terminal_cuts_it_in_indexes_and_a_hostile_picture_is_nothing() {
    let a = app_with_look(wearing(moving()));
    crate::layout::pretend_colorterm(false);
    let f = frame(&a, T0, "mellen");
    assert!(f.iter().all(|c| matches!(c.0, Color::Indexed(_))), "{f:?}");
    end(a);
    // not a picture, a truncated one, and a picture of nothing
    for junk in [&b"<html>no</html>"[..], &FILE[..FILE.len() / 2], &[]] {
        assert!(paintswatch::film(junk).is_none_or(|f| f.len() < 24));
    }
}

/// what a moving picture paint costs the hands and an idle window, against the same names wearing a picture paint
/// that holds still (what a picture paint was before): the keys and scrolling of the latency rig with every name on
/// screen painted, the A and B runs interleaved in pairs, then the cpu of 30 idle seconds with the names on
/// screen. a report, not a gate (the numbers are the machine's): `cargo test --release -p heatsync-tui
/// paintfilm_ab -- --ignored --nocapture`
#[cfg(unix)]
mod ab {
    use super::*;
    use crate::latency_tests::{rig, Rig};
    use crate::paintclock;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::time::{Duration, Instant};

    const NAMES: u32 = 23;

    fn still() -> Paint {
        Paint::from_strip(&[[240, 240, 240], [200, 210, 220], [240, 240, 240]]).unwrap()
    }

    fn dressed(film: bool) -> Rig {
        let mut r = rig();
        crate::layout::pretend_colorterm(true);
        let look = wearing(if film { moving() } else { still() });
        for u in 0..NAMES {
            r.app.paints.insert_for_test(&u.to_string(), look.clone());
        }
        paintclock::begin_frame_at(T0);
        r.term.draw(|f| crate::draw::ui(f, &r.app)).unwrap();
        paintclock::end_frame();
        r
    }

    /// one key and the frame it asks for: ms
    fn timed(r: &mut Rig, at: &mut u64, code: KeyCode) -> f64 {
        *at += 40;
        paintclock::note_key_at(*at);
        paintclock::begin_at(*at, false);
        let t = Instant::now();
        crate::input::handle_key(&mut r.app, KeyEvent::new(code, KeyModifiers::NONE));
        r.term.draw(|f| crate::draw::ui(f, &r.app)).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1e3;
        paintclock::end_frame();
        ms
    }

    fn actions(film: bool) -> Vec<(&'static str, Vec<f64>)> {
        let mut at = T0 + 7;
        let mut send = Vec::new();
        for _ in 0..8 {
            let mut r = dressed(film);
            timed(&mut r, &mut at, KeyCode::Char('i'));
            for c in "hello chat this is a test message".chars() {
                timed(&mut r, &mut at, KeyCode::Char(c));
            }
            send.push(timed(&mut r, &mut at, KeyCode::Enter));
        }
        let mut tab = Vec::new();
        for _ in 0..6 {
            let mut r = dressed(film);
            timed(&mut r, &mut at, KeyCode::Char('i'));
            for c in "hello Po".chars() {
                timed(&mut r, &mut at, KeyCode::Char(c));
            }
            for _ in 0..12 {
                tab.push(timed(&mut r, &mut at, KeyCode::Tab));
            }
        }
        let mut scroll = Vec::new();
        for _ in 0..6 {
            let mut r = dressed(film);
            for _ in 0..10 {
                scroll.push(timed(&mut r, &mut at, KeyCode::PageUp));
            }
            for _ in 0..10 {
                scroll.push(timed(&mut r, &mut at, KeyCode::PageDown));
            }
        }
        paintclock::begin_frame_at(0);
        vec![
            ("send a line", send),
            ("tab-complete an emote", tab),
            ("scroll a long chat", scroll),
        ]
    }

    fn median(v: &mut [f64]) -> f64 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }

    fn cpu_secs() -> f64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime writes only into the timespec handed to it.
        unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
    }

    /// 30 seconds of the loop with the names on screen: a frame when the paint clock asks, otherwise asleep. cpu
    /// seconds, and the frames drawn
    fn idle(film: bool, secs: u64) -> (f64, u32) {
        let r = dressed(film);
        let mut term =
            ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(std::io::sink()))
                .unwrap();
        term.resize(ratatui::layout::Rect::new(0, 0, 120, 40))
            .unwrap();
        let (c0, t0) = (cpu_secs(), Instant::now());
        let (mut frames, mut ms) = (0u32, T0);
        while t0.elapsed() < Duration::from_secs(secs) {
            if frames == 0 || paintclock::next_in().is_some() {
                paintclock::begin_frame_at(ms);
                term.draw(|f| crate::draw::ui(f, &r.app)).unwrap();
                paintclock::end_frame();
                frames += 1;
            }
            let wait = paintclock::next_in().unwrap_or(Duration::from_millis(200));
            std::thread::sleep(wait);
            ms += wait.as_millis().max(1) as u64;
        }
        drop(r);
        (cpu_secs() - c0, frames)
    }

    #[test]
    #[ignore = "a measurement, run by hand"]
    fn paintfilm_ab() {
        let secs: u64 = std::env::var("HS_IDLE_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);
        let mut still_runs: Vec<Vec<(&str, Vec<f64>)>> = Vec::new();
        let mut film_runs = Vec::new();
        for pair in 0..6 {
            // the order alternates so a drifting machine favours neither
            if pair % 2 == 0 {
                still_runs.push(actions(false));
                film_runs.push(actions(true));
            } else {
                film_runs.push(actions(true));
                still_runs.push(actions(false));
            }
        }
        for i in 0..3 {
            let name = still_runs[0][i].0;
            let med = |runs: &[Vec<(&str, Vec<f64>)>]| -> Vec<f64> {
                runs.iter().map(|r| median(&mut r[i].1.clone())).collect()
            };
            let (mut a, mut b) = (med(&still_runs), med(&film_runs));
            let fmt = |v: &[f64]| {
                v.iter()
                    .map(|x| format!("{x:.3}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            println!(
                "PERF {name}: still pairs [{}] film pairs [{}]",
                fmt(&a),
                fmt(&b)
            );
            println!(
                "PERF {name}: median of pair medians, still {:.3}ms film {:.3}ms",
                median(&mut a),
                median(&mut b)
            );
        }
        let (a, fa) = idle(false, secs);
        let (b, fb) = idle(true, secs);
        println!(
            "PERF idle {secs}s, {NAMES} names on screen: still {fa} frames {a:.3} cpu-s; film {fb} frames {b:.3} cpu-s"
        );
        crate::layout::pretend_colorterm(false);
        paintclock::begin_frame_at(0);
    }
}
