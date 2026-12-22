//! an emote the message box draws as a picture is one position of its vi mode, driven through the real key
//! path on the pretend console: hh lands on it and it is framed, x takes it whole (its overlays with it, its
//! space stays), backspace after it takes it whole. with no picture it is plain words.

use crate::app::{App, InputMode};
use crate::input::handle_key;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::emote::{Emote, EmoteSet};
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::Terminal;

fn keys(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let k = match c {
            '\u{1b}' => KeyCode::Esc,
            '\u{8}' => KeyCode::Backspace,
            c => KeyCode::Char(c),
        };
        handle_key(app, KeyEvent::new(k, KeyModifiers::NONE));
    }
}

#[cfg(target_os = "linux")]
mod console_tests {
    use super::keys;
    use crate::boxemoji_tests::{console, draft_col, row, Console, BOX, COLS};
    use heatsync_core::emote::{stack_ranges, EmoteSet};
    use image::{Rgba, RgbaImage};
    use ratatui::buffer::Buffer;
    use ratatui::style::Modifier;

    /// `hsFire` (3 cells) is ready, and so is the stack `hsFire fog0` when `stack` is asked for.
    fn ready(c: &Console, stack: bool) {
        let img = RgbaImage::from_pixel(24, 32, Rgba([255, 0, 0, 255]));
        c.fb().test_ready(&c.fmt, "mock:hsFire", 3, &img);
        if stack {
            let text = c.app.line.text();
            let set = &c.app.emotes[0];
            let key = stack_ranges(&text, set, &EmoteSet::new())[0].1.key();
            c.fb().test_ready(&c.fmt, &key, 3, &img);
        }
    }

    /// the cells in the box's rows (at or right of `from`) that are in reverse video.
    fn reversed(b: &Buffer, from: usize) -> Vec<(usize, usize)> {
        (BOX - 1..=BOX)
            .flat_map(|y| (from..usize::from(COLS)).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                b[(x as u16, y as u16)]
                    .modifier
                    .contains(Modifier::REVERSED)
            })
            .collect()
    }

    #[test]
    fn hh_lands_on_the_picture_and_its_block_is_framed() {
        let mut c = console("hi hsFire bye");
        ready(&c, false);
        keys(&mut c.app, "\u{1b}");
        assert_eq!(c.app.line.cursor(), 12);
        let shown = c.frame();
        // the cursor is a block on the last letter: no picture lit yet, the picture is drawn
        let draft = draft_col(&shown);
        assert_eq!(c.lit_cells().len(), 6);
        keys(&mut c.app, "hh");
        assert_eq!(c.app.line.cursor(), 10, "the b of bye");
        keys(&mut c.app, "hh");
        assert_eq!(
            c.app.line.cursor(),
            3,
            "two more: the space, then the whole picture"
        );
        let shown = c.frame();
        // the picture is still drawn, where it was
        let lit = c.lit_cells();
        assert_eq!(lit.len(), 6, "{lit:?}");
        // and framed: the cells just left and right of its block, on both rows of the box, are reversed
        assert_eq!(
            reversed(&shown, draft),
            [
                (draft + 2, BOX - 1),
                (draft + 6, BOX - 1),
                (draft + 2, BOX),
                (draft + 6, BOX),
            ]
        );
        // the frame hugs the picture's own cells
        let pic: Vec<usize> = lit.iter().map(|p| p.0).collect();
        assert_eq!(pic.iter().min(), Some(&(draft + 3)));
        assert_eq!(pic.iter().max(), Some(&(draft + 5)));
        // leaving it takes the frame away
        keys(&mut c.app, "l");
        let shown = c.frame();
        assert!(!reversed(&shown, draft).contains(&(draft + 2, BOX)));
    }

    #[test]
    fn x_takes_the_picture_and_a_second_x_the_space() {
        let mut c = console("hi hsFire bye");
        ready(&c, false);
        keys(&mut c.app, "\u{1b}hhhh");
        assert_eq!(c.app.line.cursor(), 3);
        keys(&mut c.app, "x");
        assert_eq!(c.app.line.text(), "hi  bye");
        let shown = c.frame();
        assert!(c.lit_cells().is_empty());
        assert_eq!(row(&shown, BOX - 1).trim(), "", "the box is one row again");
        keys(&mut c.app, "x");
        assert_eq!(c.app.line.text(), "hi bye");
        // u brings both back
        keys(&mut c.app, "uu");
        assert_eq!(c.app.line.text(), "hi hsFire bye");
    }

    #[test]
    fn x_takes_an_overlay_stack_whole() {
        let mut c = console("hi hsFire fog0 bye");
        ready(&c, true);
        keys(&mut c.app, "\u{1b}");
        c.frame();
        assert_eq!(c.lit_cells().len(), 6, "one picture for the stack");
        // from the b of bye: the space, then the stack (not its second word)
        keys(&mut c.app, "hhhh");
        assert_eq!(c.app.line.cursor(), 3);
        keys(&mut c.app, "x");
        assert_eq!(c.app.line.text(), "hi  bye");
    }

    #[test]
    fn backspace_right_after_the_picture_removes_the_unit_and_only_the_unit() {
        let mut c = console("hi hsFire");
        ready(&c, false);
        c.frame();
        assert_eq!(c.lit_cells().len(), 6);
        keys(&mut c.app, "\u{8}");
        assert_eq!(c.app.line.text(), "hi ");
        // the stack of two words goes in one press too
        let mut c = console("hi hsFire fog0 ");
        ready(&c, true);
        c.frame();
        keys(&mut c.app, "\u{8}");
        assert_eq!(
            c.app.line.text(),
            "hi hsFire fog0",
            "the space typed after it goes first"
        );
        keys(&mut c.app, "\u{8}");
        assert_eq!(c.app.line.text(), "hi ");
    }

    #[test]
    fn a_picture_not_built_yet_is_plain_words_to_every_key() {
        let mut c = console("hi hsFire bye");
        // nothing ready: the words are what is drawn, so the keys move over letters
        c.frame();
        keys(&mut c.app, "\u{1b}hhhh");
        assert_eq!(c.app.line.cursor(), 8, "a letter of the word");
        keys(&mut c.app, "x");
        assert_eq!(c.app.line.text(), "hi hsFir bye");
    }
}

fn text_app(draft: &str) -> App {
    let mut a = crate::special::tests::app();
    a.mode = InputMode::Insert;
    let kappa = Emote {
        name: "Kappa".into(),
        url: "https://cdn/kappa".into(),
        provider: "twitch".into(),
        id: "k".into(),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    };
    a.emotes[0] = EmoteSet::from_list([kappa]).into();
    a.line.focus();
    keys(&mut a, draft);
    a
}

#[test]
fn on_a_text_screen_the_emote_word_is_lit_whole_and_moves_stay_plain() {
    let mut a = text_app("hi Kappa bye");
    keys(&mut a, "\u{1b}hhhh");
    // plain vi: the cursor is on a letter of the word (c, h's step by char)
    assert_eq!(a.line.cursor(), 7);
    let mut t = Terminal::new(TestBackend::new(60, 1)).unwrap();
    t.draw(|f| crate::draw::draw_footer(f, f.area(), &a, 1, &[]))
        .unwrap();
    let b = t.backend().buffer();
    let on: String = (0..60)
        .filter(|&x| b[(x, 0)].modifier.contains(Modifier::REVERSED))
        .map(|x| b[(x, 0)].symbol().to_string())
        .collect();
    // the tag is reversed too: the word is lit after it
    assert!(on.ends_with("Kappa"), "{on:?}");
    // not just the one letter
    keys(&mut a, "x");
    assert_eq!(a.line.text(), "hi Kapp bye");
}
