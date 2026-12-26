//! the whole screen draws at every small size, in every mode a key opens, without a panic: a
//! terminal can be dragged down to one cell, and a panic there leaves it raw.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::Platform;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use crate::app::App;
use crate::config::TabPos;

fn filled() -> App {
    let mut a = crate::special::tests::app();
    let said = [
        "hello there",
        "a much longer line that has to wrap at every one of these widths, word after word after word",
        "日本語のテキストと絵文字 🎉 and a https://example.com/a/very/long/link/that/never/breaks",
    ];
    for (i, text) in said.iter().enumerate() {
        let m = crate::sendmark::stand_in(
            Platform::Twitch,
            "x_7",
            &format!("user{i}"),
            text,
            i as u64 + 1,
        );
        a.channels[0].record(m, 1);
    }
    a
}

fn press(a: &mut App, keys: &str) {
    for c in keys.chars() {
        let k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        let _ = crate::input::handle_key(a, k);
    }
}

#[test]
fn every_mode_draws_at_every_small_size() {
    use crate::app::InputMode as M;
    // normal, typing, the picker, managing tabs, the keys page, the settings screen, the message cursor, a card, a search
    type Opened = fn(M) -> bool;
    let opens: [(&str, Opened); 9] = [
        ("", |m| m == M::Normal),
        ("idraft", |m| m == M::Insert),
        ("o", |m| m == M::Pick),
        ("m", |m| m == M::Manage),
        ("?", |m| matches!(m, M::Keys(_))),
        ("s", |m| m == M::Settings),
        ("v", |m| m == M::Cursor),
        ("vc", |m| m == M::Card),
        ("/he", |m| m == M::Search),
    ];
    // the edges, one cell, and a spread up to a usable size
    let widths = [0, 1, 2, 3, 4, 5, 7, 9, 12, 16, 22, 30, 36];
    let heights = [0, 1, 2, 3, 4, 5, 6, 8, 10];
    for (pos, side) in [
        (TabPos::Top, "top"),
        (TabPos::Bottom, "bottom"),
        (TabPos::Left, "left"),
        (TabPos::Right, "right"),
    ] {
        for (keys, opened) in opens {
            let mut a = filled();
            a.tab_pos = pos;
            press(&mut a, keys);
            assert!(opened(a.mode), "{keys:?} opens its mode, not {:?}", a.mode);
            for w in widths {
                for h in heights {
                    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                    t.draw(|f| crate::draw::ui(f, &a))
                        .unwrap_or_else(|e| panic!("{side} {keys:?} at {w}x{h}: {e}"));
                }
            }
        }
    }
}

#[test]
fn every_mode_draws_on_a_screen_far_bigger_than_any_window() {
    use crate::app::InputMode as M;
    type Opened = fn(M) -> bool;
    let opens: [(&str, Opened); 6] = [
        ("", |m| m == M::Normal),
        ("idraft", |m| m == M::Insert),
        ("m", |m| m == M::Manage),
        ("?", |m| matches!(m, M::Keys(_))),
        ("s", |m| m == M::Settings),
        ("vc", |m| m == M::Card),
    ];
    for (keys, opened) in opens {
        let mut a = filled();
        press(&mut a, keys);
        assert!(opened(a.mode), "{keys:?} opens its mode, not {:?}", a.mode);
        for (w, h) in [(300, 100), (1000, 300), (4000, 40), (60, 1000), (9000, 2)] {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| crate::draw::ui(f, &a))
                .unwrap_or_else(|e| panic!("{keys:?} at {w}x{h}: {e}"));
        }
    }
}
