//! the label at the right end of the message box: where the emote under the cursor comes from, in core's
//! words (`emote::source`). the text wins: a box too narrow for both loses the label.

use crate::app::{App, InputMode};
use crate::draw::draw_footer;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::key::{KeyCode, KeyEvent};
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::Terminal;

fn emote(name: &str, provider: &str) -> Emote {
    Emote {
        name: name.into(),
        url: format!("https://cdn/{provider}/{name}"),
        provider: provider.into(),
        id: format!("{provider}-{name}"),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

fn app(draft: &str) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    a.focus = 0;
    let mut set = EmoteSet::from_list([
        emote("Pepe", "7tv"),
        emote("SubHype", "twitch"),
        emote("Pog", "bttv"),
        emote("Wob", "ffz"),
        emote("Rooms", "kick"),
        emote("Saved", "heatsync"),
    ]);
    set.merge(EmoteSet::from_global_list([
        emote("Kappa", "twitch"),
        emote("Wide", "7tv"),
        emote("BigPog", "bttv"),
    ]));
    a.emotes[0] = set.into();
    a.inventory = vec![emote("Saved", "heatsync")];
    a.line.focus();
    for c in draft.chars() {
        a.line.key(KeyEvent::bare(KeyCode::Char(c)));
    }
    a
}

fn footer(a: &App, w: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 1, &[])).unwrap();
    (0..w)
        .map(|x| t.backend().buffer()[(x, 0)].symbol())
        .collect()
}

#[test]
fn each_source_is_said_in_its_words_at_the_right_end_of_the_box() {
    for (word, said) in [
        ("Pepe", "7tv"),
        ("Wide", "7tv global"),
        ("Pog", "bttv"),
        ("BigPog", "bttv global"),
        ("Wob", "ffz"),
        ("SubHype", "twitch sub"),
        ("Kappa", "twitch global"),
        ("Rooms", "kick"),
        ("Saved", "yours"),
        ("\u{1F306}", "emoji"),
        // an overlay is said by the emote it lays on
        ("Pepe0", "7tv"),
    ] {
        let row = footer(&app(word), 60);
        assert!(row.trim_end().ends_with(said), "{word}: {row:?}");
        assert!(row.contains(word), "the text stays: {row:?}");
    }
}

#[test]
fn a_word_that_is_no_emote_and_a_caret_between_words_say_nothing() {
    for draft in ["hello", "Pepe ", "", "Pepe hello"] {
        let row = footer(&app(draft), 60);
        for w in ["7tv", "emoji", "yours", "global", "sub"] {
            assert!(!row.contains(w), "{draft:?}: {row:?}");
        }
    }
}

#[test]
fn a_box_too_narrow_for_the_text_and_the_label_keeps_the_text() {
    // the draft, its cursor cell and the label: 18 cells is the room the draft needs and no more
    let a = app("SubHype");
    let wide = footer(&a, 60);
    assert!(wide.trim_end().ends_with("twitch sub"));
    let narrow = footer(&a, 18);
    assert!(
        narrow.contains("SubHype") && !narrow.contains("twitch"),
        "{narrow:?}"
    );
}

#[test]
fn a_tab_walk_says_where_the_candidate_in_the_box_comes_from() {
    let mut a = app("Pe");
    crate::input::handle_key(
        &mut a,
        crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Tab,
            crossterm::event::KeyModifiers::NONE,
        ),
    );
    assert!(a.completion.is_some());
    let row = footer(&a, 60);
    // the walk put `Pepe ` in the line: the caret is after the space, the label is still the walk's word
    assert!(
        row.contains("Pepe") && row.trim_end().ends_with("7tv"),
        "{row:?}"
    );
}

/// the (fg, bg) of the last filled cell of the box's row: the label's padding, in the plate's own style.
fn plate_of(a: &App) -> (Color, Color) {
    let mut t = Terminal::new(TestBackend::new(60, 1)).unwrap();
    t.draw(|f| draw_footer(f, f.area(), a, 1, &[])).unwrap();
    let b = t.backend().buffer();
    let end = (0..60u16).rev().find(|x| b[(*x, 0)].bg != Color::Reset);
    let c = &b[(end.expect("a filled cell"), 0)];
    (c.fg, c.bg)
}

#[test]
fn each_source_label_is_a_plate_in_its_sources_colour_with_black_text() {
    use crate::palette::{HS_ORANGE, TWITCH};
    for (word, fill) in [
        ("Pepe", Color::Cyan),
        ("Wide", Color::Cyan),
        ("Pog", Color::Red),
        ("Wob", Color::Blue),
        ("SubHype", TWITCH),
        ("Kappa", TWITCH),
        ("Rooms", Color::Green),
        ("Saved", Color::White),
        ("\u{1F306}", Color::Yellow),
    ] {
        let (fg, bg) = plate_of(&app(word));
        assert_eq!((fg, bg), (Color::Black, fill), "{word}");
    }
    // a heatsync upload not in your own set is the brand orange, and youtube's own emote is white
    for (word, fill) in [("Up", HS_ORANGE), ("Tube", Color::White)] {
        let mut a = app(word);
        a.emotes[0] = EmoteSet::from_list([
            Emote {
                url: "https://cdn.heatsync.org/e/hs/up".into(),
                ..emote("Up", "heatsync")
            },
            emote("Tube", "youtube"),
        ])
        .into();
        assert_eq!(plate_of(&a), (Color::Black, fill), "{word}");
    }
}
