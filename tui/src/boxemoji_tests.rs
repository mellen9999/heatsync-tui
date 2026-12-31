//! an emoji typed in the message box, on the bare console, end to end on a pretend framebuffer: the real
//! `ui`, the real seal, the painter's pixels. the box is text, and the console's font has no emoji, so
//! the emoji is a picture laid on the box's own row, in the two cells its text takes. an overlay emote
//! typed after it lays on it, as it does on an emote: one stack in the preview strip above. a lone emoji is as
//! tall as an emote's block, as in a chat row (`emoji_size=1x` takes it back to the text's one row).

use std::sync::Arc;

use crate::app::App;
use crate::app::InputMode;
use crate::emote::emojikey;
use crate::emote::fb::FbEmotes;
use crate::emote::fbdev::{Dev, MemDev};
use crate::emote::fbpack::{test_format, Format};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::key::{KeyCode, KeyEvent};
use image::{Rgba, RgbaImage};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;

pub(crate) const CW: usize = 8;
const CH: usize = 16;
pub(crate) const COLS: u16 = 60;
pub(crate) const ROWS: u16 = 10;
/// the box is the last row of the screen
pub(crate) const BOX: usize = ROWS as usize - 1;

pub(crate) struct Console {
    pub(crate) dev: Arc<MemDev>,
    pub(crate) fmt: Format,
    pub(crate) app: App,
    pub(crate) term: Terminal<TestBackend>,
}

pub(crate) fn console(draft: &str) -> Console {
    let fmt = Format {
        xres: usize::from(COLS) * CW,
        yres: usize::from(ROWS) * CH,
        line_len: usize::from(COLS) * CW * 4,
        ..test_format(4)
    };
    let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
    let mut app = crate::special::tests::app();
    app.fb = Some(FbEmotes::test(
        dev.clone(),
        fmt.clone(),
        CW as u32,
        CH as u32,
    ));
    app.mode = InputMode::Insert;
    let fog = Emote {
        name: "fog0".into(),
        url: "https://cdn/fog0.webp".into(),
        provider: "7tv".into(),
        id: "fog0".into(),
        animated: false,
        zero_width: true,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    };
    let fire = Emote {
        name: "hsFire".into(),
        url: "mock:hsFire".into(),
        zero_width: false,
        ..fog.clone()
    };
    app.emotes[0] = EmoteSet::from_list([fog, fire]).into();
    app.line.focus();
    for c in draft.chars() {
        app.line.key(KeyEvent::bare(KeyCode::Char(c)));
    }
    let term = Terminal::new(TestBackend::new(COLS, ROWS)).unwrap();
    Console {
        dev,
        fmt,
        app,
        term,
    }
}

impl Console {
    pub(crate) fn fb(&self) -> &FbEmotes {
        self.app.fb.as_ref().unwrap()
    }

    /// `emoji` has a picture of its own colour, as tall as the box draws it by default (the emotes' two rows).
    fn ready_emoji(&self, emoji: &str, ink: [u8; 3]) {
        self.ready_emoji_rows(emoji, ink, emojikey::BODY_SCALE);
    }

    /// the same, `rows` tall.
    fn ready_emoji_rows(&self, emoji: &str, ink: [u8; 3], rows: u16) {
        self.fb().test_ready_emoji(
            &self.fmt,
            &emojikey::key(emoji, rows),
            RgbaImage::from_pixel(
                u32::from(emojikey::width(rows)) * CW as u32 + 1,
                u32::from(rows) * CH as u32,
                Rgba([ink[0], ink[1], ink[2], 255]),
            ),
        );
    }

    /// one frame of the main loop's console path: the real draw, the seal, the painter.
    pub(crate) fn frame(&mut self) -> Buffer {
        let mut out = Buffer::empty(ratatui::layout::Rect::new(0, 0, COLS, ROWS));
        let fb = self.app.fb.as_mut().unwrap();
        fb.pump();
        fb.tick();
        let app = &self.app;
        self.term
            .draw(|f| {
                crate::draw::ui(f, app);
                crate::conemoji::stand_in(f.buffer_mut());
                app.fb.as_ref().unwrap().seal(f.buffer_mut());
                out = f.buffer_mut().clone();
            })
            .unwrap();
        self.fb().paint();
        out
    }

    fn lit(&self, col: usize, row: usize) -> bool {
        let mut px = vec![0u8; CW * 4];
        (0..CH).any(|y| {
            self.dev
                .read_at(&mut px, self.fmt.offset(col * CW, row * CH + y))
                .unwrap();
            px.iter().any(|b| *b != 0)
        })
    }

    /// the cells with a picture's pixels in them, as (col, row).
    pub(crate) fn lit_cells(&self) -> Vec<(usize, usize)> {
        (0..usize::from(ROWS))
            .flat_map(|r| (0..usize::from(COLS)).map(move |c| (c, r)))
            .filter(|&(c, r)| self.lit(c, r))
            .collect()
    }
}

pub(crate) fn row(b: &Buffer, y: usize) -> String {
    (0..COLS).map(|x| b[(x, y as u16)].symbol()).collect()
}

#[test]
fn an_emoji_picked_from_the_list_is_drawn_in_the_box_row_not_above_it() {
    let mut c = console("hi \u{1F306}");
    c.ready_emoji("\u{1F306}", [255, 120, 0]);
    let shown = c.frame();
    let lit = c.lit_cells();
    assert_eq!(
        lit.len(),
        8,
        "one emoji, four cells by the box's two rows: {lit:?}"
    );
    assert!(
        lit.iter().all(|&(_, r)| r >= BOX - 1),
        "the picture stands on the box's text row ({BOX}) and the one above: {lit:?}"
    );
    assert_eq!(lit[1].0, lit[0].0 + 1, "its cells touch: {lit:?}");
    // its cells are where the text put the emoji: after the prompt and `hi `
    let text = row(&shown, BOX);
    let before: String = text.chars().take(lit[0].0).collect();
    assert!(
        before.trim_end().ends_with("hi") && !text.contains("::"),
        "{text:?}"
    );
    // and no strip above the box: the box already shows it
    assert_eq!(
        row(&shown, BOX - 2).trim(),
        "",
        "{:?}",
        row(&shown, BOX - 2)
    );
}

#[test]
fn an_emoji_still_loading_holds_its_cells_blank_and_one_with_no_picture_is_the_stand_in() {
    let mut c = console("a \u{1F306} b");
    let shown = c.frame();
    let text = row(&shown, BOX);
    assert!(
        !text.contains('\u{1F306}') && !text.contains("::") && text.contains("a      b"),
        "held blank: {text:?}"
    );
    assert!(c.lit_cells().is_empty());
    // the font has none for it: the dim `::` the console always showed
    let mut c = console("a \u{1F1EF}\u{1F1EF} b");
    let key = emojikey::key("\u{1F1EF}\u{1F1EF}", emojikey::BODY_SCALE);
    c.app.fb.as_mut().unwrap().test_settle(&key);
    let shown = c.frame();
    assert!(
        row(&shown, BOX).contains("a :: b"),
        "{:?}",
        row(&shown, BOX)
    );
    assert!(c.lit_cells().is_empty());
}

#[test]
fn the_emoji_under_the_cursor_stays_text() {
    let mut c = console("a \u{1F306}");
    c.ready_emoji("\u{1F306}", [255, 120, 0]);
    // normal mode: the block cursor sits on the emoji
    c.app.line.key(KeyEvent::bare(KeyCode::Esc));
    let shown = c.frame();
    assert!(c.lit_cells().is_empty(), "{:?}", c.lit_cells());
    assert!(row(&shown, BOX).contains("::"), "{:?}", row(&shown, BOX));
}

/// the draft's first cell: column 0, or after vi's dim `NORMAL ` while the box is in normal mode, read
/// off the drawn row so a wider or narrower lead moves it, not these tests
pub(crate) fn draft_col(shown: &ratatui::prelude::Buffer) -> usize {
    let text = row(shown, BOX);
    let normal = heatsync_core::i18n::tr("draw.normal");
    if text.starts_with(normal) {
        normal.chars().count() + 1
    } else {
        0
    }
}

#[test]
fn an_overlay_emote_after_an_emoji_is_one_stack_on_it_in_the_box() {
    let mut c = console("\u{1F306} fog0");
    // the stack's own picture: the emoji with the overlay laid on it
    let key = format!(
        "{}\nhttps://cdn/fog0.webp",
        heatsync_core::emoji::layer_url("\u{1F306}")
    );
    c.fb().test_ready(
        &c.fmt,
        &key,
        2,
        &RgbaImage::from_pixel(32, 32, Rgba([0, 200, 255, 255])),
    );
    let shown = c.frame();
    let draft = draft_col(&shown);
    // one picture, two cells by the box's two rows, where the draft's words stand: no strip, no second picture
    assert_eq!(
        c.lit_cells(),
        [
            (draft, BOX - 1),
            (draft + 1, BOX - 1),
            (draft, BOX),
            (draft + 1, BOX)
        ]
    );
    // the words give way to it: the text row holds the prompt and blank cells, no `::`, no `fog0`
    let text = row(&shown, BOX);
    assert!(!text.contains("::") && !text.contains("fog0"), "{text:?}");
    assert_eq!(row(&shown, BOX - 2).trim(), "", "nothing above the box");
}

#[test]
fn an_emote_in_the_draft_is_its_picture_where_its_word_stands_and_the_text_stays_on_the_bottom_row()
{
    let mut c = console("hi hsFire bye");
    c.fb().test_ready(
        &c.fmt,
        "mock:hsFire",
        3,
        &RgbaImage::from_pixel(24, 32, Rgba([255, 0, 0, 255])),
    );
    let shown = c.frame();
    let draft = draft_col(&shown);
    let lit = c.lit_cells();
    assert_eq!(lit.len(), 6, "{lit:?}");
    assert!(
        lit.iter()
            .all(|&(c, r)| (draft + 3..draft + 6).contains(&c) && r >= BOX - 1),
        "{lit:?}"
    );
    let text = row(&shown, BOX);
    assert!(
        text.contains("hi ") && text.contains(" bye") && !text.contains("hsFire"),
        "{text:?}"
    );
    // the box is two rows while it holds a picture and one when it does not
    let mut plain = console("hi bye");
    let shown = plain.frame();
    assert_eq!(row(&shown, BOX - 1).trim(), "");
    assert!(row(&shown, BOX).contains("hi bye"));
    assert!(plain.lit_cells().is_empty());
}

#[test]
fn the_word_being_typed_in_is_shown_as_typed_so_an_edit_sees_what_it_edits() {
    let mut c = console("hi hsFire bye");
    c.fb().test_ready(
        &c.fmt,
        "mock:hsFire",
        3,
        &RgbaImage::from_pixel(24, 32, Rgba([255, 0, 0, 255])),
    );
    // typing, the caret inside the word
    for _ in 0..6 {
        c.app.line.key(KeyEvent::bare(KeyCode::Left));
    }
    let shown = c.frame();
    assert!(
        row(&shown, BOX).contains("hsFire"),
        "{:?}",
        row(&shown, BOX)
    );
    assert!(c.lit_cells().is_empty());
    // the caret leaves it and the picture is back
    for _ in 0..6 {
        c.app.line.key(KeyEvent::bare(KeyCode::Right));
    }
    c.frame();
    assert_eq!(c.lit_cells().len(), 6);
}

/// the real path end to end: the draft asks for its stack, the console's loader makes it from the system's
/// colour emoji font and the demo's own fire, and the painter puts the one picture in the strip.
#[test]
fn the_system_fonts_emoji_under_an_overlay_reaches_the_console_as_one_picture() {
    let mut c = console("\u{1F306} hsFire0");
    if crate::emote::emojifind::find().is_none() {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            b"SKIPPED: no colour emoji font on this machine (install noto-fonts-emoji)\n",
        );
        return;
    }
    let text = c.app.line.text();
    {
        let crate::app::App {
            store, fb, emotes, ..
        } = &mut c.app;
        crate::feed::request_stacks(
            store,
            fb,
            &emotes[0],
            EmoteSet::none(),
            &text,
            false,
            Default::default(),
        );
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut lit;
    let mut shown;
    loop {
        shown = c.frame();
        lit = c.lit_cells();
        if lit.iter().any(|&(_, r)| r < BOX) || std::time::Instant::now() > until {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // one picture of the emoji with the fire on it, four cells by the box's two rows, at the draft's first cell
    assert!(lit.iter().any(|&(_, r)| r < BOX), "{lit:?}");
    assert!(lit.iter().all(|&(_, r)| r >= BOX - 1), "{lit:?}");
    assert_eq!(
        lit.iter().map(|&(c, _)| c).min(),
        Some(draft_col(&shown)),
        "{lit:?}"
    );
    assert_eq!(lit.len(), 8, "{lit:?}");
}

/// the rows with a picture's pixels in them.
fn lit_rows(c: &Console) -> Vec<usize> {
    let mut rows: Vec<usize> = c.lit_cells().iter().map(|&(_, r)| r).collect();
    rows.dedup();
    rows
}

#[test]
fn an_emoji_in_the_box_is_as_tall_as_an_emote_in_it_and_the_box_does_not_move_as_it_lands() {
    // an emote of the draft: the block the box grows to hold it
    let mut e = console("hsFire");
    e.fb().test_ready(
        &e.fmt,
        "mock:hsFire",
        3,
        &RgbaImage::from_pixel(24, 32, Rgba([255, 0, 0, 255])),
    );
    e.frame();
    let emote = lit_rows(&e);
    assert_eq!(emote, [BOX - 1, BOX], "an emote fills the box's two rows");
    // an emoji: the same rows, whether it is built yet or not (the box is as tall while it loads)
    let mut c = console("\u{1F306}");
    let loading = c.frame();
    assert_eq!(c.lit_cells(), [], "held blank, nothing drawn yet");
    assert!(
        row(&loading, BOX - 1).trim().is_empty(),
        "the block is already two rows: nothing in the upper one"
    );
    c.ready_emoji("\u{1F306}", [255, 120, 0]);
    c.frame();
    assert_eq!(lit_rows(&c), emote, "the emoji stands as tall as the emote");
    assert_eq!(c.lit_cells().len(), 8);
    // a draft with no emoji is the box's one row, as ever
    let mut plain = console("hello");
    plain.frame();
    assert!(plain.lit_cells().is_empty());
}

#[test]
fn emoji_size_one_x_keeps_the_boxs_emoji_on_the_text_row() {
    let mut c = console("a \u{1F306}");
    c.app.emoji_small = true;
    c.ready_emoji_rows("\u{1F306}", [255, 120, 0], 1);
    c.frame();
    assert_eq!(lit_rows(&c), [BOX], "one row: the setting is the user's");
    assert_eq!(c.lit_cells().len(), 2);
}
