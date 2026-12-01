//! a filled row is a row: its colour runs to the pane's right edge on every row of the message,
//! the way a stripe does, not just as far as its text. the name stays on its black cutout.

use crate::app::App;
use crate::special::tests::app;
use heatsync_core::{Note, NoteKind, Platform};
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::Terminal;

const W: u16 = 60;

fn shown(a: &App, h: u16) -> ratatui::buffer::Buffer {
    let mut t = Terminal::new(TestBackend::new(W, h)).unwrap();
    t.draw(|f| {
        let mode = crate::draw::emote_mode(a);
        crate::draw::draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    t.backend().buffer().clone()
}

fn put(a: &mut App, m: heatsync_core::Message) {
    a.channels[0].record(m, 1);
}

fn line(user: &str, text: &str) -> heatsync_core::Message {
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
    m.extra.send = None;
    m
}

/// the bg of the last cell of the row holding `needle`
fn edge(b: &ratatui::buffer::Buffer, needle: &str) -> Option<Color> {
    (0..b.area.height).find_map(|y| {
        let row: String = (0..W).map(|x| b[(x, y)].symbol()).collect();
        row.contains(needle).then(|| b[(W - 1, y)].bg)
    })
}

#[test]
fn a_highlight_fill_runs_to_the_right_edge() {
    let mut a = app();
    let mut m = line("hl", "short");
    m.extra.highlight = true;
    put(&mut a, m);
    let b = shown(&a, 4);
    assert_eq!(edge(&b, "short"), Some(crate::palette::Fill::Teal.bg()));
}

#[test]
fn an_event_row_fills_to_the_edge_on_every_row_of_a_wrapped_message() {
    let mut a = app();
    let mut m = line("gifter", &"word ".repeat(30));
    m.note = Some(Note {
        kind: NoteKind::Sub,
        what: "subscribed".into(),
    });
    put(&mut a, m);
    let b = shown(&a, 8);
    let navy = crate::palette::Fill::Navy.bg();
    let filled: Vec<u16> = (0..8).filter(|&y| b[(W - 1, y)].bg == navy).collect();
    assert!(filled.len() >= 3, "every wrapped row is filled: {filled:?}");
}

#[test]
fn the_name_keeps_its_black_cutout_on_a_filled_row() {
    let mut a = app();
    let mut m = line("namer", "hi");
    m.extra.highlight = true;
    put(&mut a, m);
    let b = shown(&a, 4);
    let y = (0..4)
        .find(|&y| {
            (0..W)
                .map(|x| b[(x, y)].symbol())
                .collect::<String>()
                .contains("namer")
        })
        .unwrap();
    let x = (0..W).find(|&x| b[(x, y)].symbol() == "n").unwrap();
    assert_eq!(b[(x, y)].bg, Color::Black);
}
