//! an emoji on the bare console, end to end on a pretend framebuffer: the real
//! layout, the real draw, the seal, the painter's pixels, and the next frame's
//! diff when the line scrolls away (the NBSP stale-pixel contract, see
//! emote/fbcells.rs).

use std::io::Write;
use std::sync::Arc;

use crate::draw::draw_planned;
use crate::emote::emojikey;
use crate::emote::fb::{FbEmotes, Slot};
use crate::emote::fbdev::{Dev, MemDev};
use crate::emote::fbpack::{test_format, Format};
use crate::layout::{layout_message, EmoteMode, Look};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{Message, Platform};
use image::{Rgba, RgbaImage};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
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

impl Console {
    /// one frame of the main loop's console path: tick, draw the line (or
    /// nothing), seal, paint. the finished buffer, as the diff saw it.
    fn frame(&mut self, line: Option<&str>) -> Buffer {
        self.fb.pump();
        self.fb.tick();
        let fb = &self.fb;
        let mut out = Buffer::empty(ratatui::layout::Rect::new(0, 0, COLS, ROWS));
        self.term
            .draw(|f| {
                if let Some(text) = line {
                    let mode = EmoteMode::Fb(fb);
                    let area = f.area();
                    let mut y = 0;
                    for row in
                        layout_message(&msg(text), EmoteSet::none(), mode, COLS, &Look::default())
                    {
                        draw_planned(f, mode, area, y, row.line, &row.places, row.h);
                        y += row.h;
                    }
                }
                crate::conemoji::stand_in(f.buffer_mut());
                fb.seal(f.buffer_mut());
                out = f.buffer_mut().clone();
            })
            .unwrap();
        self.fb.paint();
        out
    }

    /// is any pixel of cell (col, row) not black.
    fn lit(&self, col: usize, row: usize) -> bool {
        let mut px = vec![0u8; CW * 4];
        (0..CH).any(|y| {
            self.dev
                .read_at(&mut px, self.fmt.offset(col * CW, row * CH + y))
                .unwrap();
            px.iter().any(|b| *b != 0)
        })
    }

    fn lit_cells(&self) -> Vec<(usize, usize)> {
        (0..usize::from(ROWS))
            .flat_map(|r| (0..usize::from(COLS)).map(move |c| (c, r)))
            .filter(|&(c, r)| self.lit(c, r))
            .collect()
    }
}

/// `u: a 🌇 b`: the emoji is the emotes' height, two rows of four cells, from column 5 (the text sits on
/// the row below the first, on the picture's bottom row).
const EMOJI_CELLS: [(usize, usize); 8] = [
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (5, 1),
    (6, 1),
    (7, 1),
    (8, 1),
];

fn paints_exactly_its_cells_and_leaves_them_clean(c: &mut Console) {
    let before = c.frame(None);
    let shown = c.frame(Some("a 🌇 b"));
    assert_eq!(
        c.lit_cells(),
        EMOJI_CELLS,
        "pixels in the emoji's cells, nowhere else"
    );
    // the text layer never writes the painted cells, and writes its neighbours
    let wrote: Vec<(u16, u16)> = before
        .diff(&shown)
        .iter()
        .map(|(x, y, _)| (*x, *y))
        .collect();
    assert!(
        EMOJI_CELLS
            .iter()
            .all(|&(c, r)| !wrote.contains(&(c as u16, r as u16))),
        "{wrote:?}"
    );
    assert!(wrote.contains(&(3, 1)) && wrote.contains(&(9, 1)));
    // the line scrolls away: both cells are written again, so the console wipes the pixels
    let gone = c.frame(None);
    let wrote: Vec<(u16, u16)> = shown.diff(&gone).iter().map(|(x, y, _)| (*x, *y)).collect();
    assert!(
        EMOJI_CELLS
            .iter()
            .all(|&(c, r)| wrote.contains(&(c as u16, r as u16))),
        "{wrote:?}"
    );
}

#[test]
fn an_emoji_paints_its_own_two_cells_and_they_are_wiped_when_it_leaves() {
    let mut c = console();
    let key = emojikey::key("🌇", 2);
    c.fb.test_ready_emoji(
        &c.fmt,
        &key,
        RgbaImage::from_pixel(17, 16, Rgba([255, 120, 0, 255])),
    );
    paints_exactly_its_cells_and_leaves_them_clean(&mut c);
}

#[test]
fn the_system_fonts_sunset_reaches_the_screen() {
    let mut c = console();
    let key = emojikey::key("🌇", 2);
    if c.fb.test_settle(&key) != Slot::Ready {
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED the_system_fonts_sunset_reaches_the_screen: no colour emoji font on this machine (install noto-fonts-emoji)"
        );
        assert!(
            crate::emote::emojifind::find().is_none(),
            "a font is here and 🌇 was not drawn"
        );
        return;
    }
    paints_exactly_its_cells_and_leaves_them_clean(&mut c);
}

#[test]
fn an_emoji_with_no_picture_never_reaches_the_console_as_a_block() {
    let mut c = console();
    // no font joins it (no such flag): the stand-in, in the same two cells
    assert_eq!(c.fb.test_settle(&emojikey::key("🇯🇯", 2)), Slot::Missing);
    let shown = c.frame(Some("a 🇯🇯 b"));
    // two rows tall like its picture would be: the text is on the bottom one
    let row: String = (0..COLS).map(|x| shown[(x, 1)].symbol()).collect();
    assert_eq!(row.trim_end(), "u: a ::   b");
    assert!(c.lit_cells().is_empty());
}

/// the console draws neither name mark: every name ends in a white ": ", a first line and a line that
/// pings you alike (a stand-in after nearly every name read as noise).
#[test]
fn every_name_on_the_console_ends_in_a_white_colon() {
    let c = console();
    let set = heatsync_core::emote::EmoteSet::default();
    let mode = EmoteMode::Fb(&c.fb);
    let look = crate::layout::Look::default();
    for (first, ping) in [(false, false), (true, false), (false, true)] {
        let mut m = msg(if ping { "hello me" } else { "hello" });
        m.extra.session_first = first;
        let me: Vec<String> = if ping { vec!["me".into()] } else { Vec::new() };
        let look = crate::layout::Look { me: &me, ..look };
        let rows = crate::layout::layout_message(&m, &set, mode, 60, &look);
        let sep = rows[0]
            .line
            .spans
            .iter()
            .find(|s| s.content == ": ")
            .unwrap_or_else(|| panic!("first={first} ping={ping}: {:?}", rows[0].line));
        assert_eq!(
            sep.style.fg,
            crate::palette::TEXT.fg,
            "first={first} ping={ping}"
        );
        assert!(
            !rows[0]
                .line
                .spans
                .iter()
                .any(|s| s.content.contains('▌') || s.content.contains('▏')),
            "{:?}",
            rows[0].line
        );
    }
}

/// a reply's context row is off the stripe on the console too: its cells are on slot 0 (black, no
/// blink), the reply's own row on slot 8 (black + blink, the console's bright background).
#[test]
fn on_the_console_a_replys_context_row_is_black_and_its_own_row_is_the_stripe() {
    use crate::conpaint::{settle_in, Tier};
    use ratatui::style::{Color, Modifier};
    let c = console();
    let mode = EmoteMode::Fb(&c.fb);
    let mut m = msg("yes");
    m.reply_to = Some("bob".into());
    m.extra.stripe = true;
    let look = Look {
        zebra: true,
        ..Look::default()
    };
    let rows = layout_message(&m, EmoteSet::none(), mode, COLS, &look);
    assert_eq!(rows.len(), 2);
    let mut t = Terminal::new(TestBackend::new(COLS, ROWS)).unwrap();
    t.draw(|f| {
        let area = f.area();
        let mut y = 0;
        for r in rows {
            draw_planned(f, mode, area, y, r.line, &r.places, r.h);
            y += r.h;
        }
    })
    .unwrap();
    for exact in [false, true] {
        let mut buf = t.backend().buffer().clone();
        settle_in(
            &mut buf,
            Tier {
                via_tmux: false,
                exact,
            },
        );
        for x in 0..COLS {
            let (ctx, own) = (&buf[(x, 0)], &buf[(x, 1)]);
            assert!(
                matches!(ctx.bg, Color::Black | Color::Reset),
                "{x}: {:?}",
                ctx.bg
            );
            assert!(
                !ctx.modifier.contains(Modifier::SLOW_BLINK),
                "context cell {x} is on slot 8"
            );
            assert_eq!(own.bg, Color::Black, "{x}");
            assert!(
                own.modifier.contains(Modifier::SLOW_BLINK),
                "own cell {x} is not on slot 8"
            );
        }
    }
}

/// a reply's context row (`↪@bob: so 🌆`) draws its emoji as a picture in its two cells, on the first
/// row, and no `::` is left in it.
#[test]
fn on_the_console_a_replys_context_row_paints_its_emoji_and_keeps_no_stand_in() {
    let mut c = console();
    let key = emojikey::key("🌆", 1);
    c.fb.test_ready_emoji(
        &c.fmt,
        &key,
        RgbaImage::from_pixel(17, 16, Rgba([255, 120, 0, 255])),
    );
    let mut m = msg("yes");
    m.reply_to = Some("bob".into());
    m.extra.reply_text = "so 🌆".into();
    c.fb.pump();
    c.fb.tick();
    let mut out = Buffer::empty(ratatui::layout::Rect::new(0, 0, COLS, ROWS));
    c.term
        .draw(|f| {
            let mode = EmoteMode::Fb(&c.fb);
            let area = f.area();
            let mut y = 0;
            for row in layout_message(&m, EmoteSet::none(), mode, COLS, &Look::default()) {
                draw_planned(f, mode, area, y, row.line, &row.places, row.h);
                y += row.h;
            }
            crate::conemoji::stand_in(f.buffer_mut());
            c.fb.seal(f.buffer_mut());
            out = f.buffer_mut().clone();
        })
        .unwrap();
    c.fb.paint();
    let ctx: String = (0..COLS).map(|x| out[(x, 0)].symbol()).collect();
    assert!(!ctx.contains("::"), "{ctx:?}");
    // "↪@bob: so " is 10 cells: the picture is the next two, on the context row only
    assert_eq!(c.lit_cells(), [(10, 0), (11, 0)]);
}
