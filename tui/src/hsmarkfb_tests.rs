//! the heatsync plus mark and the heatsync badges on the bare console, end to end on a pretend
//! framebuffer: the real layout, the real draw, the real picture loader (the marks need no font),
//! the seal and the painter's pixels. what the screen's pixels hold is read back from the device.
//! `HSMARK_DUMP=<dir>` also writes the frame (pixels + the text cells) for a picture of it.

use std::sync::Arc;

use crate::badgepics::{BadgePics, BadgeView};
use crate::draw::draw_planned;
use crate::emote::emojikey;
use crate::emote::fb::{FbEmotes, Slot};
use crate::emote::fbdev::{Dev, MemDev};
use crate::emote::fbpack::{test_format, Format};
use crate::layout::{layout_message, EmoteMode, Look};
use crate::paints::UserLook;
use heatsync_core::emote::EmoteSet;
use heatsync_core::hsbadge::{by_id, BADGES};
use heatsync_core::{Channel, Message, Platform};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;

const CW: usize = 8;
const CH: usize = 16;
const COLS: u16 = 24;
const ROWS: u16 = 11;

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

fn msg(user: &str) -> Message {
    Message {
        platform: Platform::Twitch,
        user: user.into(),
        text: "hi".into(),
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

/// an active plus member who first subscribed `days` ago.
fn member(days: i64) -> UserLook {
    let now = i64::try_from(crate::clock::now_secs()).unwrap();
    UserLook {
        plus: Some(now - days * 86_400),
        ..Default::default()
    }
}

fn picked(id: &str) -> UserLook {
    UserLook {
        badge: by_id(id),
        ..Default::default()
    }
}

impl Console {
    /// one frame of the main loop's console path, one line per user look, a row each.
    fn frame(&mut self, lines: &[(&str, &UserLook)]) -> Buffer {
        self.fb.pump();
        self.fb.tick();
        let fb = &self.fb;
        // the tab's badge pictures are on, as in the app's default
        let pics = BadgePics::new(true);
        let room = Channel::new("room", Platform::Twitch, 10);
        let mut out = Buffer::empty(ratatui::layout::Rect::new(0, 0, COLS, ROWS));
        self.term
            .draw(|f| {
                let mode = EmoteMode::Fb(fb);
                let area = f.area();
                let mut y = 0;
                for (name, user) in lines {
                    let look = Look {
                        user: Some(user),
                        badges: Some(BadgeView {
                            pics: &pics,
                            ch: &room,
                            held: false,
                        }),
                        ..Look::default()
                    };
                    for row in layout_message(&msg(name), EmoteSet::none(), mode, COLS, &look) {
                        draw_planned(f, mode, area, y, row.line, &row.places, row.h);
                        y += row.h;
                    }
                }
                crate::conglyph::settle(f.buffer_mut());
                crate::conemoji::stand_in(f.buffer_mut());
                fb.seal(f.buffer_mut());
                out = f.buffer_mut().clone();
            })
            .unwrap();
        self.fb.paint();
        out
    }

    fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let mut p = [0u8; 4];
        self.dev.read_at(&mut p, self.fmt.offset(x, y)).unwrap();
        [p[2], p[1], p[0]] // xrgb8888: b g r x
    }

    /// the screen pixels of cell (col, row) that are not black.
    fn lit(&self, col: usize, row: usize) -> Vec<[u8; 3]> {
        (0..CH)
            .flat_map(|y| (0..CW).map(move |x| (x, y)))
            .map(|(x, y)| self.px(col * CW + x, row * CH + y))
            .filter(|p| *p != [0, 0, 0])
            .collect()
    }

    fn lit_cols(&self, row: usize) -> Vec<usize> {
        (0..usize::from(COLS))
            .filter(|&c| !self.lit(c, row).is_empty())
            .collect()
    }
}

fn row_text(b: &Buffer, y: u16) -> String {
    (0..COLS).map(|x| b[(x, y)].symbol()).collect::<String>()
}

/// let the loader answer for every badge.
fn settle_all(c: &mut Console) {
    for id in BADGES.iter().map(|b| b.id) {
        let key = emojikey::key(&emojikey::mark(id), 1);
        assert_eq!(c.fb.test_settle(&key), Slot::Ready, "{id}");
    }
}

#[test]
fn every_heatsync_badge_reaches_the_screen_as_pixels_in_its_own_hue_with_no_font() {
    let mut c = console();
    // before anything is built every badge is its plain ascii stand-in, in the cells it will fill
    let users: Vec<UserLook> = BADGES.iter().map(|b| picked(b.id)).collect();
    let lines: Vec<(&str, &UserLook)> = users.iter().map(|u| ("bob", u)).collect();
    let before = c.frame(&lines);
    assert!(c.lit_cols(0).is_empty(), "nothing is drawn yet");
    assert_eq!(row_text(&before, 0).trim_end(), "bob ■ : hi");
    assert_eq!(row_text(&before, 1).trim_end(), "bob * : hi");
    settle_all(&mut c);
    let shown = c.frame(&lines);
    let hues: [[u8; 3]; 8] = [
        [255, 255, 255],
        [255, 0, 255],
        [255, 255, 0],
        [0, 255, 0],
        [0, 255, 255],
        [0, 255, 255],
        [255, 0, 0],
        [0x88, 0x88, 0xff],
    ];
    for (i, want) in hues.iter().enumerate() {
        let row = i;
        // the picture takes the two cells after "bob " and no others
        assert_eq!(c.lit_cols(row), [4, 5], "{}", BADGES[i].id);
        // its colour is the hue, blended only towards black at the edges
        let lit = c.lit(4, row).into_iter().chain(c.lit(5, row));
        for p in lit {
            let k = f32::from(p.iter().copied().max().unwrap());
            for ch in 0..3 {
                let expect = f32::from(want[ch]) * k / f32::from(*want.iter().max().unwrap());
                assert!(
                    (f32::from(p[ch]) - expect).abs() <= 2.0,
                    "{}: {p:?} is not {want:?} dimmed",
                    BADGES[i].id
                );
            }
        }
        // the text layer left those two cells blank (the seal's no-break spaces), nothing else moved
        let text = row_text(&shown, row as u16).replace('\u{a0}', " ");
        assert_eq!(text.trim_end(), "bob   : hi");
    }
    // ◇ is hollow: its middle cells hold less than the filled ◆ beside it
    assert!(c.lit(4, 5).len() + c.lit(5, 5).len() < c.lit(4, 4).len() + c.lit(5, 4).len());
}

/// the art a member's mark would be: a plain red square, standing in for the downloaded picture.
fn art() -> image::RgbaImage {
    image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255]))
}

fn art_key(months: u32) -> String {
    crate::emote::render::badge_key(&crate::plusmark::url(months))
}

#[test]
fn until_the_art_is_built_a_plus_holds_its_cells_then_the_picture_takes_them_and_replaces_a_picked_badge(
) {
    let mut c = console();
    let year = member(400);
    let both = UserLook {
        badge: by_id("ember"),
        ..member(400)
    };
    let before = c.frame(&[("bob", &year), ("bob", &both)]);
    assert_eq!(row_text(&before, 0).trim_end(), "bob H : hi");
    assert_eq!(
        row_text(&before, 1).trim_end(),
        "bob H : hi",
        "one mark per name"
    );
    assert!(
        c.lit_cols(0).is_empty() && c.lit_cols(1).is_empty(),
        "no pixels: the H is text"
    );
    // the art lands (the 12-month step: 400 days is a year and a month)
    c.fb.test_ready(&c.fmt, &art_key(13), 2, &art());
    let after = c.frame(&[("bob", &year), ("bob", &both)]);
    for row in 0..2 {
        assert_eq!(c.lit_cols(row), [4, 5], "row {row}");
        assert_eq!(
            row_text(&after, row as u16)
                .replace('\u{a0}', " ")
                .trim_end(),
            "bob   : hi",
            "the same width: the picture took the two cells"
        );
    }
    // the picked badge's red triangle never draws beside it
    assert_eq!(c.lit(4, 0), c.lit(4, 1));
}

/// `HSMARK_DUMP=<dir> cargo test dump_the_frame` writes `fb.raw` (the screen, xrgb) and `cells.tsv`
/// (each text cell: x y char fg) for the picture of a console row (scripts, not a gate).
#[test]
fn dump_the_frame_for_a_picture() {
    let Ok(dir) = std::env::var("HSMARK_DUMP") else {
        return;
    };
    let mut c = console();
    settle_all(&mut c);
    let users: Vec<UserLook> = BADGES.iter().map(|b| picked(b.id)).collect();
    let lines: Vec<(&str, &UserLook)> = users.iter().map(|u| ("bob", u)).collect();
    // the eight badges, on a console with their pictures built
    let buf = c.frame(&lines);
    let mut raw = Vec::new();
    for y in 0..usize::from(ROWS) * CH {
        for x in 0..usize::from(COLS) * CW {
            raw.extend_from_slice(&c.px(x, y));
        }
    }
    let mut tsv = String::new();
    for y in 0..ROWS {
        for x in 0..COLS {
            let cell = &buf[(x, y)];
            if cell.symbol().trim().is_empty() {
                continue;
            }
            tsv += &format!("{x}\t{y}\t{}\t{:?}\n", cell.symbol(), cell.fg);
        }
    }
    std::fs::write(format!("{dir}/fb.rgb"), raw).unwrap();
    std::fs::write(format!("{dir}/cells.tsv"), tsv).unwrap();
    std::fs::write(
        format!("{dir}/dims.txt"),
        format!(
            "{} {} {CW} {CH}",
            usize::from(COLS) * CW,
            usize::from(ROWS) * CH
        ),
    )
    .unwrap();
}
