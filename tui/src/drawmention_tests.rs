//! a line that said your name wears the red fill, the name on its black cutout and a plain white `:`
//! after it. a blue `▌` there read as a purple rectangle (blue is whatever the terminal makes of
//! ansi 4) where the colon should be.

use super::*;
use crate::special::tests::app;
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

fn row_of(a: &App) -> Vec<ratatui::buffer::Cell> {
    let mut t = Terminal::new(TestBackend::new(40, 3)).unwrap();
    t.draw(|f| {
        let mode = emote_mode(a);
        draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let b = t.backend().buffer();
    let y = (0..3)
        .find(|y| (0..40).any(|x| b[(x, *y)].symbol() == "h"))
        .expect("the line is on screen");
    (0..40).map(|x| b[(x, y)].clone()).collect()
}

fn pinged_app() -> App {
    let mut a = app();
    a.focus = 0;
    a.me = vec!["me".into()];
    a.channels[0].messages.clear();
    let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "amy", "hi @me", 1);
    m.extra.send = None;
    m.extra.sent = None;
    m.extra.mine = false;
    a.channels[0].record(m, 1);
    a
}

#[test]
fn the_colon_after_the_name_on_a_line_for_you_is_a_plain_white_colon_on_the_red_fill() {
    let cells = row_of(&pinged_app());
    let text: String = cells.iter().map(|c| c.symbol()).collect();
    assert!(!text.contains('▌'), "no bar where the colon goes: {text:?}");
    let at = text.find(':').expect("a colon after the name");
    let colon = &cells[text[..at].chars().count()];
    assert_eq!(colon.fg, Color::White, "{text:?}");
    assert_eq!(colon.bg, crate::palette::FILL_RED, "{text:?}");
    assert!(!colon.modifier.contains(Modifier::REVERSED));
    // the name sits on its black cutout, the colon does not
    let name = &cells[text.find("amy").unwrap()];
    assert_eq!(name.bg, Color::Black);
}
