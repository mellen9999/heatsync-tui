//! a live stream at the top of the chat on the bare console, end to end on a pretend framebuffer: the
//! real layout and draw, the real seal and painter, the real keys, and a source that is a script (no
//! player). the last test plays a real clip through libmpv and is run by hand (see its doc).

use std::sync::{Arc, Mutex};

use crate::app::{App, InputMode};
use crate::emote::fb::FbEmotes;
use crate::emote::fbdev::{Dev, MemDev};
use crate::emote::fbpack::{test_format, Format, PackedFrame};
use crate::emote::fbvideo::fake::{Fake, Log};
use crate::emote::fbvideo::Shot;
use crate::layout::EmoteMode;
use crate::player::{place, Place};
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::Terminal;

const CW: usize = 8;
const CH: usize = 16;
const COLS: u16 = 80;
const ROWS: u16 = 24;

struct Console {
    cols: u16,
    rows: u16,
    dev: Arc<MemDev>,
    fmt: Format,
    app: App,
    term: Terminal<TestBackend>,
    log: Arc<Mutex<Log>>,
    seq: u64,
}

/// an 80x24 console of 8x16 cells, with a video playing from a script.
fn console() -> Console {
    sized(COLS, ROWS)
}

fn sized(cols: u16, rows: u16) -> Console {
    let fmt = Format {
        xres: usize::from(cols) * CW,
        yres: usize::from(rows) * CH,
        line_len: usize::from(cols) * CW * 4,
        ..test_format(4)
    };
    let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
    let fb = FbEmotes::test(dev.clone(), fmt.clone(), CW as u32, CH as u32);
    let (src, log) = Fake::new();
    fb.test_video(Box::new(src));
    let mut app = app();
    app.fb = Some(fb);
    let term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    Console {
        cols,
        rows,
        dev,
        fmt,
        app,
        term,
        log,
        seq: 0,
    }
}

/// a frame `w` x `h` px: `left` colour on the left half, `right` on the right (b, g, r).
fn bars(fmt: &Format, w: usize, h: usize, left: [u8; 3], right: [u8; 3]) -> Arc<PackedFrame> {
    let mut src = Vec::with_capacity(w * h * 4);
    for _ in 0..h {
        for x in 0..w {
            let c = if x < w / 2 { left } else { right };
            src.extend_from_slice(&[c[0], c[1], c[2], 0]);
        }
    }
    let mut p = PackedFrame::blank(fmt, w, h);
    p.fill_bgr0(fmt, &src);
    Arc::new(p)
}

const RED: [u8; 3] = [0, 0, 255];
const BLUE: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

impl Console {
    fn fb(&self) -> &FbEmotes {
        self.app.fb.as_ref().unwrap()
    }

    /// one frame of the main loop's console path over an area `rows` tall: tick, draw, seal, paint.
    fn frame_in(&mut self, rows: u16) -> Buffer {
        let fb = self.app.fb.as_ref().unwrap();
        fb.tick();
        let mut out = Buffer::empty(Rect::new(0, 0, self.cols, self.rows));
        let app = &self.app;
        let cols = self.cols;
        self.term
            .draw(|f| {
                let area = Rect::new(0, 0, cols, rows);
                crate::draw::draw_active(f, area, app, EmoteMode::Fb(app.fb.as_ref().unwrap()));
                app.fb.as_ref().unwrap().seal(f.buffer_mut());
                out = f.buffer_mut().clone();
            })
            .unwrap();
        self.app.fb.as_ref().unwrap().paint();
        out
    }

    fn frame(&mut self) -> Buffer {
        self.frame_in(self.rows)
    }

    /// hand the source a new frame (a different colour pair each time) at the size it was asked for.
    fn feed(&mut self, left: [u8; 3], right: [u8; 3]) {
        let (w, h) = *self
            .log
            .lock()
            .unwrap()
            .sizes
            .last()
            .expect("a draw asked for a size");
        self.seq += 1;
        self.log.lock().unwrap().next = Some(Shot {
            seq: self.seq,
            pic: bars(&self.fmt, w, h, left, right),
        });
    }

    fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let mut b = [0u8; 4];
        self.dev.read_at(&mut b, self.fmt.offset(x, y)).unwrap();
        [b[0], b[1], b[2]]
    }

    fn key(&mut self, code: KeyCode) {
        self.app.mode = InputMode::Normal;
        crate::input::handle_key(&mut self.app, KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn the_console_wins_over_a_desktop_the_environment_names_and_a_desktop_wins_over_nothing() {
    assert_eq!(
        place(true, true),
        Place::Console,
        "a tmux server's DISPLAY is not this screen"
    );
    assert_eq!(place(true, false), Place::Console);
    assert_eq!(place(false, true), Place::Window);
    assert_eq!(place(false, false), Place::Nowhere);
}

#[test]
fn the_picture_is_written_at_the_top_of_the_chat_and_the_chat_keeps_the_rest() {
    let mut c = console();
    c.frame();
    // 80x24, 40% of 24 rows = 9 rows = 144 px tall; 16:9 is 256 px = 32 cells wide
    assert_eq!(c.log.lock().unwrap().sizes, [(32 * CW, 9 * CH)]);
    assert_eq!(
        c.app.chat_body.get().y,
        9,
        "the chat starts under the picture"
    );
    assert_eq!(c.app.chat_body.get().height, ROWS - 9);
    c.feed(RED, BLUE);
    c.frame();
    let (w, h) = (32 * CW, 9 * CH);
    assert_eq!(c.px(0, 0), RED);
    assert_eq!(c.px(w / 2 - 1, h - 1), RED);
    assert_eq!(c.px(w / 2, 0), BLUE);
    assert_eq!(c.px(w - 1, h - 1), BLUE);
    assert_eq!(c.px(w, 0), [0, 0, 0], "right of the picture is not ours");
    assert_eq!(c.px(0, h), [0, 0, 0], "the chat's rows are not ours");
    // the next frame is written over it
    c.feed(GREEN, GREEN);
    c.frame();
    assert_eq!(c.px(0, 0), GREEN);
    assert_eq!(c.px(w - 1, h - 1), GREEN);
}

#[test]
fn the_chat_never_writes_the_pictures_cells_and_redrawing_it_does_not_flicker() {
    let mut c = console();
    c.frame();
    c.feed(RED, BLUE);
    let first = c.frame();
    let second = c.frame();
    let wrote: Vec<(u16, u16)> = first
        .diff(&second)
        .iter()
        .map(|(x, y, _)| (*x, *y))
        .collect();
    assert!(
        wrote.iter().all(|&(x, y)| !(x < 32 && y < 9)),
        "the text layer left the picture's cells alone: {wrote:?}"
    );
    // nothing changed, so nothing is written to the screen either: the pixels are kept as they are
    c.dev.write_at(&[1, 2, 3, 0], c.fmt.offset(0, 0)).unwrap();
    c.frame();
    assert_eq!(
        c.px(0, 0),
        [1, 2, 3],
        "a frame already on screen is not written again"
    );
}

#[test]
fn a_new_frame_goes_on_screen_and_the_same_one_is_not_written_twice() {
    let mut c = console();
    c.frame();
    c.feed(RED, BLUE);
    c.frame();
    c.feed(BLUE, RED);
    c.frame();
    assert_eq!(c.px(0, 0), BLUE);
    assert_eq!(c.px(32 * CW - 1, 0), RED);
}

#[test]
fn p_again_stops_it_and_gives_the_rows_back_to_the_chat() {
    let mut c = console();
    c.frame();
    c.feed(RED, BLUE);
    let on = c.frame();
    assert!(c.fb().video_on());
    c.key(KeyCode::Char('p'));
    assert!(!c.fb().video_on());
    assert!(c.log.lock().unwrap().dropped, "the source was ended");
    let off = c.frame();
    assert_eq!(c.app.chat_body.get().y, 0);
    assert_eq!(c.app.chat_body.get().height, ROWS);
    // the picture's cells are written again, so the console wipes its pixels
    let wrote: Vec<(u16, u16)> = on.diff(&off).iter().map(|(x, y, _)| (*x, *y)).collect();
    assert!(
        wrote.contains(&(0, 0)) && wrote.contains(&(31, 8)),
        "{wrote:?}"
    );
}

#[test]
fn esc_stops_it_too_and_with_none_playing_it_only_clears_the_status() {
    let mut c = console();
    c.frame();
    c.app.status = Some("something".into());
    c.key(KeyCode::Esc);
    assert!(!c.fb().video_on());
    assert!(c.app.status.is_none());
    c.key(KeyCode::Esc);
    assert!(!c.fb().video_on());
}

#[test]
fn hidden_holds_the_picture_and_writes_nothing_and_shown_lets_it_run_again() {
    let mut c = console();
    c.frame();
    c.feed(RED, BLUE);
    c.frame();
    assert_eq!(
        c.log.lock().unwrap().pauses.last(),
        Some(&false),
        "running while shown"
    );
    // another tmux window, another vt
    c.fb().test_shown(false);
    c.feed(GREEN, GREEN);
    c.frame();
    assert_eq!(
        c.log.lock().unwrap().pauses.last(),
        Some(&true),
        "held while hidden"
    );
    assert_eq!(c.fb().next_flip_in(), None, "a held picture wakes nobody");
    assert_eq!(
        c.px(0, 0),
        RED,
        "nothing is written to a screen nobody sees"
    );
    c.fb().test_shown(true);
    c.frame();
    assert_eq!(
        c.log.lock().unwrap().pauses.last(),
        Some(&false),
        "running again"
    );
    assert!(c.fb().next_flip_in().is_some());
    c.feed(GREEN, GREEN);
    c.frame();
    assert_eq!(c.px(0, 0), GREEN);
}

#[test]
fn a_pane_too_short_for_it_holds_the_picture_and_takes_no_rows() {
    let mut c = console();
    c.frame_in(8);
    assert_eq!(c.app.chat_body.get().y, 0);
    assert_eq!(c.log.lock().unwrap().pauses.last(), Some(&true));
    assert!(c.fb().video_on(), "still there for when the pane grows");
    c.frame();
    assert_eq!(c.log.lock().unwrap().pauses.last(), Some(&false));
}

#[test]
fn a_stream_that_ends_is_gone_once_and_the_rows_are_the_chats() {
    let mut c = console();
    c.frame();
    assert!(!c.fb().video_ended());
    c.log.lock().unwrap().over = true;
    assert!(c.fb().video_ended());
    assert!(!c.fb().video_on());
    assert!(!c.fb().video_ended(), "said once");
    c.frame();
    assert_eq!(c.app.chat_body.get().y, 0);
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

/// this process's cpu seconds so far (user + system, every thread: the decoder's too) and its memory.
fn cpu_and_mem() -> (f64, u64, u64) {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let rest: Vec<&str> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    let ticks: f64 = rest[11].parse::<f64>().unwrap() + rest[12].parse::<f64>().unwrap();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb = |k: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(k))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .unwrap_or(0)
    };
    (ticks / 100.0, kb("VmRSS:"), kb("VmHWM:"))
}

/// the proof, by hand: a real clip or live page through libmpv into the pretend console, 15 fps, with cpu
/// and memory measured over the run, and the screen's bytes written to a png.
///
///   HS_VIDEO_SRC=<file or url> HS_VIDEO_PNG=<out.png> [HS_VIDEO_COLS=80 HS_VIDEO_ROWS=24 HS_VIDEO_SECS=20 HS_VIDEO_AO=null]
///   cargo test -p heatsync-tui --release real_player_proof -- --ignored --exact --nocapture
#[test]
#[ignore = "plays a real stream: needs libmpv and HS_VIDEO_SRC"]
fn real_player_proof() {
    use std::time::{Duration, Instant};
    let src = env("HS_VIDEO_SRC").expect("HS_VIDEO_SRC: a file or a live page");
    let num = |k: &str, d: u64| env(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (cols, rows, secs) = (
        num("HS_VIDEO_COLS", 80) as u16,
        num("HS_VIDEO_ROWS", 24) as u16,
        num("HS_VIDEO_SECS", 20),
    );
    let mut c = sized(cols, rows);
    let ao = env("HS_VIDEO_AO").unwrap_or_default();
    let player = crate::emote::fbmpv::open(&src, &c.fmt, &ao).expect("libmpv is not installed");
    c.fb().test_video(Box::new(player));
    let (mut painted, mut last_seq, mut warm) = (0u32, 0u64, None);
    let (start, mut at) = (Instant::now(), Instant::now());
    let mut probe = None;
    while start.elapsed() < Duration::from_secs(secs) && !c.fb().video_ended() {
        c.frame();
        let seq = c.fb().test_seq();
        if seq != last_seq {
            last_seq = seq;
            painted += 1;
            // measured from 3 s after the first picture: the player's start-up is not the playing
            let w = *warm.get_or_insert_with(Instant::now);
            if probe.is_none() && w.elapsed() >= Duration::from_secs(3) {
                probe = Some((cpu_and_mem().0, Instant::now(), painted));
            }
        }
        at += Duration::from_millis(66);
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
    }
    let (cpu0, t0, n0) = probe.expect("no picture ever arrived");
    let (cpu1, rss, hwm) = cpu_and_mem();
    let wall = t0.elapsed().as_secs_f64();
    eprintln!(
        "VIDEO {cols}x{rows} cells ({}x{} px screen, rect {:?}): {:.1}% of one core, rss {} MB (peak {} MB), {:.1} pictures/s over {wall:.1}s",
        c.fmt.xres,
        c.fmt.yres,
        c.fb().video_rect(cols, rows),
        (cpu1 - cpu0) / wall * 100.0,
        rss / 1024,
        hwm / 1024,
        f64::from(painted - n0) / wall,
    );
    if let Some(out) = env("HS_VIDEO_PNG") {
        let mut img = image::RgbaImage::new(c.fmt.xres as u32, c.fmt.yres as u32);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let [b, g, r] = c.px(x as usize, y as usize);
            *px = image::Rgba([r, g, b, 255]);
        }
        img.save(out).unwrap();
    }
}
