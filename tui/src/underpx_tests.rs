//! what a console picture sits on, end to end on a pretend framebuffer: a picture on a zebra stripe or
//! on a notification fill is flattened onto the colour the console's own palette shows behind it right
//! now, so no square of another grey shows around an emote. with heatsync's palette set the stripe is
//! `#444444` (slot 8); with the kernel's it is `#555555`; a palette that changes mid-run asks for a new copy.

use std::sync::Arc;

use crate::conpal::{pretend_set, pretend_unset, Route, SERIAL};
use crate::draw::draw_planned;
use crate::emote::emojikey;
use crate::emote::fb::FbEmotes;
use crate::emote::fbdev::{Dev, MemDev};
use crate::emote::fbpack::{test_format, Format};
use crate::layout::{layout_message, EmoteMode, Look};
use crate::palette::Fill;
use crate::zebra::{picture_key, Under};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{Message, Platform};
use image::{Rgba, RgbaImage};
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

const CW: usize = 8;
const CH: usize = 16;
const COLS: u16 = 40;
const ROWS: u16 = 4;

struct Console {
    dev: Arc<MemDev>,
    fmt: Format,
    fb: FbEmotes,
    term: Terminal<TestBackend>,
}

fn console() -> Console {
    let fmt = Format {
        xres: usize::from(COLS) * CW,
        yres: usize::from(ROWS) * CH,
        line_len: usize::from(COLS) * CW * 4,
        ..test_format(4)
    };
    let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
    let fb = FbEmotes::test(dev.clone(), fmt.clone(), CW as u32, CH as u32);
    let term = Terminal::new(TestBackend::new(COLS, ROWS)).unwrap();
    Console { dev, fmt, fb, term }
}

fn msg(text: &str) -> Message {
    Message {
        platform: Platform::Twitch,
        user: "u".into(),
        text: text.into(),
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note: None,
        extra: Default::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

/// a line on a stripe (zebra on, its turn come)
fn striped_line() -> Message {
    let mut m = msg("a 🌇 b");
    m.extra.stripe = true;
    m
}

/// a line on the purple fill (a first message)
fn purple_line() -> Message {
    let mut m = msg("a 🌇 b");
    m.extra.first = true;
    m
}

/// zebra on
fn look() -> Look<'static> {
    Look {
        zebra: true,
        ..Look::default()
    }
}

impl Console {
    /// the picture of the emoji of `m` as the layout will ask for it: its key, built from a clear
    /// picture, so every pixel of it is the backdrop.
    fn ready(&self, m: &Message, look: &Look) {
        let under =
            crate::zebra::under_with(m, crate::fill::of(m, false, look.marks.first), look.zebra);
        let key = picture_key(emojikey::key("🌇", 2), under);
        self.fb.test_ready_emoji(
            &self.fmt,
            &key,
            RgbaImage::from_pixel(17, 16, Rgba([255, 120, 0, 0])),
        );
    }

    /// one frame of the console path for `m`: layout, draw, seal, paint.
    fn frame(&mut self, m: &Message, look: &Look) {
        self.fb.pump();
        self.fb.tick();
        let fb = &self.fb;
        self.term
            .draw(|f| {
                let mode = EmoteMode::Fb(fb);
                let area = f.area();
                let mut y = 0;
                for row in layout_message(m, EmoteSet::none(), mode, COLS, look) {
                    draw_planned(f, mode, area, y, row.line, &row.places, row.h);
                    y += row.h;
                }
                crate::conemoji::stand_in(f.buffer_mut());
                fb.seal(f.buffer_mut());
            })
            .unwrap();
        self.fb.paint();
    }

    /// the cell the emoji of `m` takes (a fill moves it right: the name sits on a cutout).
    fn at(&self, m: &Message, look: &Look) -> (usize, usize) {
        let rows = layout_message(m, EmoteSet::none(), EmoteMode::Fb(&self.fb), COLS, look);
        // a first message's label line is a row above the line that holds the picture
        let (y, row) = rows
            .iter()
            .scan(0, |y, r| {
                let at = *y;
                *y += usize::from(r.h);
                Some((at, r))
            })
            .find(|(_, r)| !r.places.is_empty())
            .expect("the picture is laid out");
        (usize::from(row.places[0].col), y)
    }

    /// the pixel (r, g, b) at the middle of cell `at`.
    fn px(&self, at: (usize, usize)) -> [u8; 3] {
        let mut b = [0u8; 4];
        self.dev
            .read_at(
                &mut b,
                self.fmt.offset(at.0 * CW + CW / 2, at.1 * CH + CH / 2),
            )
            .unwrap();
        // the test format is 32 bit, red at 16, green at 8, blue at 0: little-endian b g r
        [b[2], b[1], b[0]]
    }
}

fn exact(on: bool) {
    if on {
        pretend_set(Route::Bare);
    } else {
        pretend_unset();
    }
}

#[test]
fn a_picture_on_a_stripe_is_flattened_onto_the_stripe_the_console_shows() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let m = striped_line();
    for (set, want) in [(true, [0x44; 3]), (false, [0x55; 3])] {
        exact(set);
        let mut c = console();
        c.ready(&m, &look());
        c.frame(&m, &look());
        assert_eq!(c.px(c.at(&m, &look())), want, "heatsync palette set: {set}");
    }
    exact(false);
}

#[test]
fn a_picture_on_a_fill_is_flattened_onto_the_fill_the_console_shows() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let m = purple_line();
    // purple: its own `#800080` in heatsync's palette, the console's dim magenta in the kernel's
    for (set, want) in [(true, [0x80, 0x00, 0x80]), (false, [0xaa, 0x00, 0xaa])] {
        exact(set);
        let mut c = console();
        c.ready(&m, &look());
        c.frame(&m, &look());
        assert_eq!(c.px(c.at(&m, &look())), want, "heatsync palette set: {set}");
    }
    exact(false);
}

#[test]
fn a_plain_row_keeps_its_pictures_on_black() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let m = msg("a 🌇 b");
    for set in [true, false] {
        exact(set);
        let mut c = console();
        c.ready(&m, &look());
        c.frame(&m, &look());
        assert_eq!(
            c.px(c.at(&m, &look())),
            [0, 0, 0],
            "heatsync palette set: {set}"
        );
    }
    exact(false);
}

/// the palette changes while the line is on screen: the old copy is not asked for again, the right one is.
#[test]
fn a_palette_that_changes_mid_run_never_leaves_the_old_square() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let m = striped_line();
    let places = |c: &Console| {
        layout_message(&m, EmoteSet::none(), EmoteMode::Fb(&c.fb), COLS, &look())[0]
            .places
            .len()
    };
    exact(false);
    let mut c = console();
    c.ready(&m, &look());
    c.frame(&m, &look());
    let at = c.at(&m, &look());
    assert_eq!(c.px(at), [0x55; 3]);
    // the setting turns on: the layout asks for the stripe's new key, which is not built yet, so the
    // #555555 copy is not laid out on a #444444 stripe
    exact(true);
    let key = picture_key(emojikey::key("🌇", 2), Under::Stripe);
    assert!(key.ends_with("444444"), "{key:?}");
    assert_eq!(places(&c), 0, "the old copy is not drawn");
    // it lands
    c.ready(&m, &look());
    assert_eq!(places(&c), 1);
    c.frame(&m, &look());
    assert_eq!(c.px(at), [0x44; 3]);
    // and back (the setting turned off, or a suspend that gave the console its own colours): the
    // first copy is still held, and is the right one again
    exact(false);
    assert_eq!(places(&c), 1);
    c.frame(&m, &look());
    assert_eq!(c.px(at), [0x55; 3]);
    exact(false);
}

fn named_slot(c: Color) -> usize {
    [
        Color::Black,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::Gray,
        Color::DarkGray,
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
        Color::White,
    ]
    .iter()
    .position(|n| *n == c)
    .unwrap_or_else(|| panic!("not a console colour: {c:?}"))
}

/// the one law: whatever backdrop a row wears, the pixel its pictures are flattened onto is the one the
/// console draws for that row's cells once the frame is settled. the row's own style is the input.
#[test]
fn every_backdrop_is_the_pixel_the_settled_cells_show() {
    let _s = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let fb = console().fb;
    let stripe = crate::zebra::style(EmoteMode::Fb(&fb));
    let rows = std::iter::once((Under::Stripe, stripe.bg.unwrap(), stripe.add_modifier)).chain(
        [
            Fill::Olive,
            Fill::Stream,
            Fill::Purple,
            Fill::Navy,
            Fill::Green,
            Fill::Teal,
            Fill::Red,
        ]
        .map(|f| (Under::Fill(f), f.bg(), Modifier::empty())),
    );
    for (under, bg, add) in rows.collect::<Vec<_>>() {
        for set in [true, false] {
            exact(set);
            let mut buf = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 1, 1));
            buf[(0, 0)].set_char(' ').set_bg(bg);
            buf[(0, 0)].modifier.insert(add);
            crate::conpaint::settle_in(&mut buf, crate::conpal::tier());
            let cell = &buf[(0, 0)];
            let slot = named_slot(cell.bg)
                | if cell.modifier.contains(Modifier::SLOW_BLINK) {
                    8
                } else {
                    0
                };
            let shown = crate::conpal::tier().px(slot);
            assert_eq!(under.px(), shown, "{under:?}, heatsync palette set: {set}");
        }
    }
    exact(false);
}
