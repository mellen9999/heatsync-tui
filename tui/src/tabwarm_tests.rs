//! the pictures a tab press shows are asked of the loader when the press makes them (a key asks for nothing),
//! drawn on the next frame after they finish, and a loop that looks closely while one is on its way. no test here
//! calls out: the store has no loader behind it, `test_asked` says what it was asked for.

use crate::app::{App, Feed, InputMode};
use crate::emote::render::EmoteStore;
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet};
use std::sync::mpsc::channel;
use std::time::Instant;

fn em(n: &str) -> Emote {
    let mut e =
        heatsync_core::emote::msg_ref(n, &format!("https://cdn/{n}.webp"), "7tv", false).unwrap();
    e.id = n.into();
    e
}

/// a live twitch tab in the box, its room holding `names`, a store that records what it is asked for
fn app(names: &[&str]) -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] = EmoteSet::from_list(names.iter().map(|n| em(n))).into();
    a.store = Some(EmoteStore::test_store(8, 16));
    a.focus = 0;
    a.mode = InputMode::Insert;
    a
}

fn keys(a: &mut App, text: &str) {
    for c in text.chars() {
        handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

fn asked(a: &App, name: &str) -> bool {
    a.store
        .as_ref()
        .unwrap()
        .test_asked(&format!("https://cdn/{name}.webp"))
}

#[test]
fn a_burst_of_keys_searches_no_emotes_and_loads_no_picture_and_tab_still_completes_and_draws() {
    let names: Vec<String> = (0..8).map(|i| format!("Zorkle{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut a = app(&refs);
    for typed in ["hi Z", "o", "r", "k"] {
        keys(&mut a, typed);
        crate::tabwarm::wake(&mut a);
    }
    assert!(
        names.iter().all(|n| !asked(&a, n)),
        "no picture is asked for by a key"
    );
    assert!(a.completion.is_none(), "no walk is built by a key");
    assert!(
        a.found.asked_words().is_empty(),
        "no search leaves on a key"
    );
    handle_key(&mut a, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert!(a.completion.is_some(), "tab reads the list when pressed");
    assert!(
        a.line.text().starts_with("hi Zorkle"),
        "and completes: {}",
        a.line.text()
    );
    crate::tabwarm::wake(&mut a);
    assert!(
        names.iter().any(|n| asked(&a, n)),
        "the picture it landed on is drawn from"
    );
}

#[test]
fn a_finished_picture_or_a_changed_box_is_drawn_on_the_pass_that_took_it() {
    assert!(crate::tabwarm::redraw(false, true), "a picture finished");
    assert!(crate::tabwarm::redraw(true, false), "the box changed");
    assert!(!crate::tabwarm::redraw(false, false), "nothing came");
}

#[test]
fn the_loop_looks_closely_while_the_box_waits_on_a_rest_or_an_answer() {
    let mut a = app(&[]);
    assert_eq!(crate::tabwarm::poll_wait(&a), crate::sched::POLL);
    keys(&mut a, "a 4s");
    assert!(a.found.asking(), "the rest in typing is about to ask");
    assert_eq!(crate::tabwarm::poll_wait(&a), crate::sched::HOT);
    crate::found::warm_tick(
        &mut a,
        Instant::now() + std::time::Duration::from_millis(600),
    );
    assert_eq!(a.found.asked_words(), ["4s"]);
    assert_eq!(
        crate::tabwarm::poll_wait(&a),
        crate::sched::HOT,
        "its answer is on its way"
    );
    a.mode = InputMode::Normal;
    assert_eq!(crate::tabwarm::poll_wait(&a), crate::sched::POLL);
    a.mode = InputMode::Insert;
    a.found.answer("4s", Some(Vec::new()));
    crate::found::pump(&mut a);
    assert_eq!(crate::tabwarm::poll_wait(&a), crate::sched::POLL);
}

#[test]
fn a_first_tab_press_in_a_big_room_answers_in_a_few_ms() {
    let mut a = app(&[]);
    let mut set = EmoteSet::from_list((0..2500).map(|i| em(&format!("Po{i:04}Room"))));
    set.merge(EmoteSet::from_global_list(
        (0..1500).map(|i| em(&format!("Gl{i:04}Kappa"))),
    ));
    a.emotes[0] = set.into();
    let mut times = Vec::new();
    for word in ["po", "gl", "kap", "roo", "po0", "gl1"] {
        a.line.replace_range(0, a.line.text().chars().count(), word);
        a.completion = None;
        let t0 = Instant::now();
        handle_key(&mut a, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        assert!(a.completion.is_some(), "{word}: tab built a walk");
    }
    let best = times.iter().copied().fold(f64::MAX, f64::min);
    println!("first tab press, 1.5k globals + 2.5k room: best {best:.1}ms of {times:.1?}");
    // a debug build on a loaded box (packaged-test, ci) runs this many times slower; the once-per-candidate walk it
    // guards against costs a tenth of a second in release and seconds in debug, so either ceiling still catches it
    let ceiling = if cfg!(debug_assertions) { 400.0 } else { 40.0 };
    assert!(best < ceiling, "{times:.1?}");
}
