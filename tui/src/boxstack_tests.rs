//! `Kappa fog0` typed in the box on the pictures-at-the-cursor tiers (sixel, iterm2): the stack is one
//! picture, and it never ends on the screen's last row. a terminal (and tmux, which draws sixel itself)
//! leaves the cursor on the row BELOW a picture it just drew, and makes that row by scrolling the whole
//! screen when the picture ends on the last one: the box's two-row picture did exactly that, on every
//! write, so the screen crept up a row each time (and tmux's grid and the terminal's drifted apart).

use crate::app::{App, InputMode};
use crate::emote::render::EmoteStore;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::key::{KeyCode, KeyEvent};
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;

const W: u16 = 40;
const H: u16 = 8;
const STACK: &str = "u/Kappa\nu/fog0";

fn emote(name: &str, zero: bool) -> Emote {
    Emote {
        name: name.into(),
        url: format!("u/{name}"),
        provider: "7tv".into(),
        id: name.into(),
        animated: false,
        zero_width: zero,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

fn app(draft: &str, store: EmoteStore) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    a.focus = 0;
    a.emotes[0] = EmoteSet::from_list([emote("Kappa", false), emote("fog0", true)]).into();
    a.line.focus();
    for c in draft.chars() {
        a.line.key(KeyEvent::bare(KeyCode::Char(c)));
    }
    a.store = Some(store);
    a
}

fn ready(mut s: EmoteStore) -> EmoteStore {
    s.test_ready_sixel(STACK, &[60]);
    // the words alone are no picture: only the stack is asked for, as the main loop does
    s.begin_frame();
    s
}

/// one frame of the main loop's picture path: the real draw, then the sixels written after the text.
/// returns the text rows and every picture written as (first row, rows, column), 0-based.
fn frame(a: &App) -> (Vec<String>, Vec<(u16, u16, u16)>) {
    let store = a.store.as_ref().unwrap();
    store.begin_frame();
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| crate::draw::ui(f, a)).unwrap();
    let mut out = Vec::new();
    store.blit(Rect::new(0, 0, W, H), &mut out).unwrap();
    let rows = (0..H)
        .map(|y| {
            (0..W)
                .map(|x| t.backend().buffer()[(x, y)].symbol().to_string())
                .collect()
        })
        .collect();
    (rows, placed(&out))
}

/// where the bytes put pictures: the cursor move before each sixel, and how many rows the sixel is tall
/// (its raster height over the 16px cells the test store lays out on).
fn placed(out: &[u8]) -> Vec<(u16, u16, u16)> {
    let text = String::from_utf8_lossy(out);
    let mut found = Vec::new();
    let mut rest: &str = &text;
    while let Some(at) = rest.find("\x1bP") {
        // the first cursor move since the last picture ended is where this one goes
        let (head, dcs) = rest.split_at(at);
        let mv = head.split("\x1b[").find_map(|c| {
            let (row, col) = c.split_once('H').map(|(m, _)| m)?.split_once(';')?;
            Some((row.parse::<u16>().ok()?, col.parse::<u16>().ok()?))
        });
        let (row, col) = mv.expect("a cursor move before the picture");
        let end = dcs.find("\x1b\\").expect("the picture ends");
        let tall = dcs[..end]
            .split('"')
            .nth(1)
            .unwrap()
            .split(';')
            .nth(3)
            .unwrap();
        let tall: u16 = tall.split('#').next().unwrap().parse().unwrap();
        found.push((row - 1, tall.div_ceil(16), col - 1));
        rest = &dcs[end + 2..];
    }
    found
}

#[test]
fn the_stack_is_one_picture_and_leaves_the_last_row_to_text() {
    for (name, store) in [
        ("sixel", EmoteStore::test_store(8, 16).test_flattening()),
        ("tmux", EmoteStore::test_store(8, 16).test_in_tmux()),
    ] {
        let a = app("Kappa fog0", ready(store));
        let (rows, pics) = frame(&a);
        assert_eq!(pics.len(), 1, "{name}: one picture for the stack, {pics:?}");
        let (row, tall, _) = pics[0];
        assert!(
            row + tall < H,
            "{name}: the picture ends on row {} of {H}, so the terminal scrolls the screen to put its cursor below it: {rows:#?}",
            row + tall
        );
        // the text row is the picture's bottom row: the box is still a two-row block, and the row
        // under it is the one blank row that is kept
        assert!(
            rows[usize::from(row + tall)].trim().is_empty(),
            "{name}: {rows:#?}"
        );
    }
}

#[test]
fn a_box_without_a_picture_writes_where_the_picture_box_writes() {
    let store = ready(EmoteStore::test_store(8, 16).test_flattening());
    let (rows, pics) = frame(&app("Kappa", store));
    assert!(pics.is_empty());
    assert!(rows[usize::from(H - 2)].contains("Kappa"), "{rows:#?}");
    assert!(rows[usize::from(H - 1)].trim().is_empty(), "{rows:#?}");
}

#[test]
fn tiers_that_draw_in_cells_keep_the_box_on_the_last_row() {
    // halfblocks (and kitty, whose picture is placeholder cells) never move the cursor
    let mut s = EmoteStore::test_store(8, 16);
    s.test_ready(STACK, 4, &[60]);
    s.begin_frame();
    let (rows, _) = frame(&app("Kappa fog0", s));
    // the box is the last row: the picture's cells (or the words) are on it, not a blank row
    assert!(
        rows[usize::from(H - 1)].chars().any(|c| c != ' '),
        "{rows:#?}"
    );
}

#[test]
fn the_box_is_as_tall_as_an_emote_before_one_is_typed_so_nothing_moves() {
    let row_of = |rows: &[String]| {
        rows.iter()
            .position(|r| r.contains("zq"))
            .expect("the draft") as u16
    };
    let (plain, none) = frame(&app(
        "zq ",
        ready(EmoteStore::test_store(8, 16).test_flattening()),
    ));
    assert!(none.is_empty(), "no picture in a draft of words");
    let (held, pics) = frame(&app(
        "zq Kappa fog0 ",
        ready(EmoteStore::test_store(8, 16).test_flattening()),
    ));
    let &(top, tall, _) = pics.first().expect("the stack is drawn");
    assert_eq!(
        tall,
        crate::emote::render::EMOTE_H,
        "the chat's emote height"
    );
    assert_eq!(
        row_of(&plain),
        row_of(&held),
        "the words stay where they were"
    );
    assert_eq!(
        top + tall - 1,
        row_of(&held),
        "whole, ending on the words' row"
    );
    assert!(top + tall < H, "never on the screen's last row");
}
