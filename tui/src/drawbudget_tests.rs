//! inside tmux one cap counts every picture a frame shows: the draft being typed takes its
//! pictures first (the box, then the `:` list), the chat what is left.

use super::*;
use crate::emote::render::EmoteStore;
use crate::picbudget::TMUX;
use heatsync_core::emote::Emote;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn kappa() -> Emote {
    Emote {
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
    }
}

fn typing(text: &str) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([kappa()]).into();
    a.line.replace_range(0, 0, text);
    a
}

fn tmux_store() -> EmoteStore {
    let mut s = EmoteStore::test_store(8, 16).test_in_tmux();
    s.test_ready_sixel("u/Kappa", &[60]);
    s.test_ready_sixel(&crate::emote::render::badge_key("u/Kappa"), &[60]);
    s.begin_frame();
    s
}

fn kappas(n: usize) -> String {
    vec!["Kappa"; n].join(" ")
}

#[test]
fn the_box_takes_its_pictures_first_and_the_chat_gets_the_rest() {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let mut b = budget(mode);
    let pics = crate::boxpics::pictures(&typing(&kappas(3)), mode, &mut b);
    assert_eq!(pics.len(), 3, "three fit");
    assert!(b.take(TMUX - 3), "the chat has the rest");
    assert!(!b.open(), "and no more");
}

#[test]
fn a_box_too_full_for_the_cap_shows_words_and_takes_nothing() {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let mut b = budget(mode);
    assert!(crate::boxpics::pictures(&typing(&kappas(TMUX + 1)), mode, &mut b).is_empty());
    assert!(b.take(TMUX), "the chat keeps the whole cap");
}

#[test]
fn outside_tmux_nothing_is_counted() {
    let mut store = EmoteStore::test_store(8, 16).test_flattening();
    store.test_ready_sixel("u/Kappa", &[60]);
    store.begin_frame();
    let mode = EmoteMode::Term(&store);
    let pics = crate::boxpics::pictures(&typing(&kappas(TMUX + 1)), mode, &mut budget(mode));
    assert_eq!(pics.len(), TMUX + 1);
}

/// the `:` list drawn with what is left: its rows' pictures when they all fit, else none.
fn pick(left: usize) -> (bool, usize) {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let set = EmoteSet::from_list([kappa()]);
    let p = crate::tablist::Pick::open_colon(":ka", 3, 0, Default::default(), |_, _| {
        heatsync_core::complete::Ranked {
            first: vec!["Kappa".into()],
            rest: Vec::new(),
            glyphs: Vec::new(),
            alts: Vec::new(),
        }
    })
    .unwrap();
    let mut b = budget(mode);
    assert!(b.take(TMUX - left));
    let mut t = Terminal::new(TestBackend::new(30, 1)).unwrap();
    t.draw(|f| {
        draw_pick(
            f,
            f.area(),
            &p,
            &set,
            mode,
            &mut b,
            &Said {
                mark: &|_| None,
                source: &|_| None,
            },
        )
    })
    .unwrap();
    let pictured = t.backend().buffer()[(1, 0)].symbol() == "\u{a0}";
    let mut rest = 0;
    while b.claim(1) {
        rest += 1;
    }
    (pictured, rest)
}

#[test]
fn the_list_shows_its_pictures_only_when_the_cap_has_room() {
    assert_eq!(pick(4), (true, 3), "one row, one picture taken");
    assert_eq!(pick(0), (false, 0), "no room: the names alone");
}

/// the tab list (not the `:` list) wears its pictures too: someone cycling emotes sees how each looks.
#[test]
fn the_tab_list_wears_its_pictures_like_the_colon_list() {
    let store = tmux_store();
    let mode = EmoteMode::Term(&store);
    let set = EmoteSet::from_list([kappa()]);
    let p = crate::tablist::Pick::open("Ka", 2, 0, |_, _| heatsync_core::complete::Ranked {
        first: vec!["Kappa".into()],
        rest: Vec::new(),
        glyphs: Vec::new(),
        alts: Vec::new(),
    })
    .unwrap();
    assert!(!p.is_colon());
    let mut t = Terminal::new(TestBackend::new(30, 1)).unwrap();
    t.draw(|f| {
        draw_pick(
            f,
            f.area(),
            &p,
            &set,
            mode,
            &mut budget(mode),
            &Said {
                mark: &|_| None,
                source: &|_| None,
            },
        )
    })
    .unwrap();
    assert_eq!(
        t.backend().buffer()[(1, 0)].symbol(),
        "\u{a0}",
        "a picture's cells"
    );
}

/// each emote row of the tab list says where it comes from, dim at its right end, when it has room.
#[test]
fn a_tab_list_row_carries_its_source_when_it_has_room() {
    let p = crate::tablist::Pick::open("Ka", 2, 0, |_, _| heatsync_core::complete::Ranked {
        first: vec!["Kappa".into()],
        rest: Vec::new(),
        glyphs: Vec::new(),
        alts: Vec::new(),
    })
    .unwrap();
    let row = |w: u16| -> String {
        let said = |_: usize| Some("twitch global".to_string());
        p.lines_with(w, 0, &|_| None, &said)[0]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    };
    assert_eq!(row(30), " Kappa           twitch global");
    assert_eq!(row(14), " Kappa", "no room: the name alone");
}
