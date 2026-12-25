//! the pictures a tab press shows are asked of the loader on the keys before it: the room's first five for the
//! word under the caret, drawn on the next frame after they finish, and a loop that looks closely while one is on
//! its way. no test here calls out: the store has no loader behind it, `test_asked` says what it was asked for.

use crate::app::{App, Feed, InputMode};
use crate::emote::render::EmoteStore;
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet, RefKind};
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
fn a_room_emote_no_row_drew_is_asked_of_the_loader_on_the_key_that_names_it() {
    let mut a = app(&["Zorkle", "PogU"]);
    keys(&mut a, "hi Z");
    assert!(!asked(&a, "Zorkle"), "one letter offers nothing");
    keys(&mut a, "o");
    assert!(asked(&a, "Zorkle"), "tab would offer it: it is loading");
    assert!(!asked(&a, "PogU"), "and only what tab would offer");
}

#[test]
fn the_first_five_candidates_tab_offers_load_and_no_more() {
    let names: Vec<String> = (0..8).map(|i| format!("Zq{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut a = app(&refs);
    keys(&mut a, "hi Zq");
    let mut walk = crate::input::local_walk(&a).expect("tab offers them");
    let order: Vec<String> = walk.items().to_vec();
    assert_eq!(order.len(), 8);
    let loading: Vec<&String> = order.iter().filter(|n| asked(&a, n)).collect();
    assert_eq!(loading, order.iter().take(5).collect::<Vec<_>>());
    // and tab's first step is the first of them
    let (_, _, first) = walk.advance(1);
    assert_eq!(first, order[0]);
}

#[test]
fn a_word_the_room_holds_back_is_not_asked_for() {
    let mut a = app(&["Zorkle"]);
    let mut gone = em("Zonked");
    gone.kind = RefKind::Gone;
    a.emotes[0] = EmoteSet::from_list([em("Zorkle"), gone]).into();
    keys(&mut a, "hi Zo");
    assert!(asked(&a, "Zorkle"));
    assert!(
        !asked(&a, "Zonked"),
        "a hidden pick is a word, not a picture"
    );
}

#[test]
fn a_key_that_leaves_the_word_as_it_was_asks_nothing_new() {
    let mut a = app(&["Zorkle"]);
    keys(&mut a, "hi Zo");
    assert_eq!(a.found.room_word, Some((0, "Zo".to_string())));
    handle_key(&mut a, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    handle_key(&mut a, KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert_eq!(
        a.found.room_word,
        Some((0, "Zo".to_string())),
        "the same word: its pictures are not asked again"
    );
    keys(&mut a, "r");
    assert_eq!(a.found.room_word, Some((0, "Zor".to_string())));
    keys(&mut a, " ");
    assert_eq!(a.found.room_word, None, "no word under the caret");
}

#[test]
fn typing_in_normal_mode_or_in_another_box_warms_nothing() {
    let mut a = app(&["Zorkle"]);
    a.mode = InputMode::Normal;
    a.line.replace_range(0, 0, "hi Zo");
    crate::tabwarm::on_key(&mut a);
    assert!(!asked(&a, "Zorkle"));
}

#[test]
fn a_finished_picture_is_drawn_at_once_while_the_box_is_open_and_waits_for_the_tick_elsewhere() {
    let mut a = app(&[]);
    assert!(crate::tabwarm::draws(&a, true));
    assert!(!crate::tabwarm::draws(&a, false), "nothing finished");
    a.mode = InputMode::Normal;
    assert!(!crate::tabwarm::draws(&a, true), "chat loads ride the tick");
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
