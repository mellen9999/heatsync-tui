//! a live stream on the bare console, drawn the way an emote is: a rectangle of reserved cells at the
//! top of the chat, pixels written straight to the framebuffer by the emote painter (fb.rs, fbpaint.rs),
//! nothing else. this file is the pure part: where the rectangle goes, when the picture runs or waits,
//! and the one door a decoder hands its frames through. the decoder itself is fbmpv.rs.

use std::sync::Arc;
use std::time::Duration;

use super::fbpack::PackedFrame;

/// frames a second, at most.
pub const FPS: u32 = 15;
/// the rows the chat keeps below the picture, at least: a pane too short for that plays nothing.
const CHAT_ROWS: u16 = 6;
/// the picture is never shorter than this many rows.
const MIN_ROWS: u16 = 3;

/// a decoded frame, in the screen's own bytes, at the size the rectangle asked for.
#[derive(Clone)]
pub struct Shot {
    /// grows with every new frame: the painter repaints when it changes.
    pub seq: u64,
    pub pic: Arc<PackedFrame>,
}

/// where frames come from. stopping is dropping: the source ends its player and its threads.
pub trait Source: Send {
    /// the pixel size the next frames should be drawn at (the rectangle, letterboxed inside).
    fn size(&mut self, w: usize, h: usize);
    /// hold the picture and the sound (`true`) or let them run.
    fn pause(&mut self, on: bool);
    /// the newest frame, if there is one yet.
    fn frame(&mut self) -> Option<Shot>;
    /// the stream is over, or never opened.
    fn ended(&mut self) -> bool;
}

/// the rectangle in cells for a chat area `cols` x `rows`: about 40% of its height, 16:9 inside the
/// pane's pixels, never wider than the pane, and the chat keeps what is left (at least a few rows,
/// else nothing plays). `cw` x `ch` is a cell in pixels.
pub fn rect(cols: u16, rows: u16, cw: u32, ch: u32) -> Option<(u16, u16)> {
    if cols == 0 || rows == 0 || cw == 0 || ch == 0 {
        return None;
    }
    let by_share = u32::from(rows) * 40 / 100;
    // the tallest 16:9 picture the pane's width holds
    let by_width = u32::from(cols) * cw * 9 / 16 / ch;
    let h = by_share.min(by_width) as u16;
    if h < MIN_ROWS || rows.saturating_sub(h) < CHAT_ROWS {
        return None;
    }
    let w = ((u32::from(h) * ch * 16 + 4 * cw) / (9 * cw)).clamp(1, u32::from(cols));
    Some((w as u16, h))
}

/// the picture runs only while the console shows this pane and there is room for it.
pub fn wants_pause(shown: bool, rect: Option<(u16, u16)>) -> bool {
    !shown || rect.is_none()
}

/// one playing stream: its source and what the source was last told.
pub struct Video {
    src: Box<dyn Source>,
    shown: bool,
    rect: Option<(u16, u16)>,
    told_pause: Option<bool>,
    told_size: (usize, usize),
    shot: Option<Shot>,
}

impl Video {
    /// `shown`: whether the console is showing us right now.
    pub fn new(src: Box<dyn Source>, shown: bool) -> Video {
        let mut v = Video {
            src,
            shown,
            rect: None,
            told_pause: None,
            told_size: (0, 0),
            shot: None,
        };
        v.sync();
        v
    }

    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
        self.sync();
    }

    /// the rectangle this frame has (`None`: too small a pane); `cw` x `ch` is a cell in pixels.
    pub fn set_rect(&mut self, rect: Option<(u16, u16)>, cw: u32, ch: u32) {
        self.rect = rect;
        if let Some((w, h)) = rect {
            let px = (w as usize * cw as usize, h as usize * ch as usize);
            if px != self.told_size {
                self.told_size = px;
                self.src.size(px.0, px.1);
            }
        }
        self.sync();
    }

    fn sync(&mut self) {
        let want = wants_pause(self.shown, self.rect);
        if self.told_pause != Some(want) {
            self.told_pause = Some(want);
            self.src.pause(want);
        }
    }

    /// the newest frame there is (the last one again while no new one came).
    pub fn frame(&mut self) -> Option<Shot> {
        if let Some(s) = self.src.frame() {
            self.shot = Some(s);
        }
        self.shot.clone()
    }

    pub fn ended(&mut self) -> bool {
        self.src.ended()
    }

    /// the number of the picture last taken.
    #[cfg(test)]
    pub fn seq(&self) -> u64 {
        self.shot.as_ref().map_or(0, |s| s.seq)
    }

    /// how long until the next frame is worth a draw; none while it is held.
    pub fn wake(&self) -> Option<Duration> {
        (self.told_pause == Some(false)).then(|| Duration::from_millis(1000 / FPS as u64))
    }
}

/// a source that is a script: tests and the proof harness feed frames by hand.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Log {
        pub sizes: Vec<(usize, usize)>,
        pub pauses: Vec<bool>,
        pub next: Option<Shot>,
        pub over: bool,
        pub dropped: bool,
    }

    pub struct Fake(pub Arc<Mutex<Log>>);

    impl Fake {
        pub fn new() -> (Fake, Arc<Mutex<Log>>) {
            let log = Arc::new(Mutex::new(Log::default()));
            (Fake(Arc::clone(&log)), log)
        }
    }

    impl Source for Fake {
        fn size(&mut self, w: usize, h: usize) {
            self.0.lock().unwrap().sizes.push((w, h));
        }
        fn pause(&mut self, on: bool) {
            self.0.lock().unwrap().pauses.push(on);
        }
        fn frame(&mut self) -> Option<Shot> {
            self.0.lock().unwrap().next.take()
        }
        fn ended(&mut self) -> bool {
            self.0.lock().unwrap().over
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            // a test that panicked holding the log must not abort on the way out
            if let Ok(mut l) = self.0.lock() {
                l.dropped = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    #[test]
    fn the_picture_takes_about_forty_percent_of_the_height_and_is_sixteen_by_nine() {
        // 160x48 cells of 8x16 px: 1280x768. 40% of 45 rows is 18 rows = 288 px, 512 px wide = 64 cells
        assert_eq!(rect(160, 45, 8, 16), Some((64, 18)));
        // 80x24: 640x384. 40% of 22 rows is 8 rows = 128 px, 228 px wide = 28 cells
        assert_eq!(rect(80, 22, 8, 16), Some((28, 8)));
    }

    #[test]
    fn a_narrow_pane_is_held_to_its_width_not_its_height() {
        // 20 cells of 8 px is 160 px wide: 90 px tall at 16:9 is 5 rows, not the 16 the share allows
        assert_eq!(rect(20, 40, 8, 16), Some((18, 5)));
        let (w, _) = rect(20, 40, 8, 16).unwrap();
        assert!(w <= 20);
    }

    #[test]
    fn a_pane_too_short_to_leave_the_chat_a_few_rows_plays_nothing() {
        assert_eq!(rect(80, 8, 8, 16), None, "40% is 3 rows, chat keeps 5");
        assert_eq!(rect(80, 7, 8, 16), None, "2 rows is no picture");
        assert_eq!(rect(80, 9, 8, 16).map(|r| r.1), Some(3));
        assert_eq!(rect(80, 0, 8, 16), None);
        assert_eq!(rect(0, 24, 8, 16), None);
        assert_eq!(rect(80, 24, 0, 16), None);
        assert!(rect(80, 24, 8, 16).is_some());
    }

    #[test]
    fn the_rectangle_never_takes_the_chats_last_rows() {
        for rows in 1..80u16 {
            if let Some((_, h)) = rect(120, rows, 8, 16) {
                assert!(
                    rows - h >= CHAT_ROWS && h >= MIN_ROWS,
                    "{rows} rows, {h} for video"
                );
            }
        }
    }

    #[test]
    fn the_picture_waits_whenever_the_console_is_not_showing_us_or_there_is_no_room() {
        assert!(!wants_pause(true, Some((10, 5))));
        assert!(wants_pause(false, Some((10, 5))), "another window or vt");
        assert!(wants_pause(true, None), "a pane too small");
        assert!(wants_pause(false, None));
    }

    #[test]
    fn hidden_pauses_the_source_once_and_shown_lets_it_run_again() {
        let (src, log) = Fake::new();
        let mut v = Video::new(Box::new(src), false);
        assert_eq!(
            log.lock().unwrap().pauses,
            [true],
            "starts held: nothing has said we are shown"
        );
        v.set_shown(true);
        v.set_rect(Some((10, 5)), 8, 16);
        assert_eq!(log.lock().unwrap().pauses, [true, false]);
        assert_eq!(v.wake(), Some(Duration::from_millis(66)));
        v.set_shown(true);
        v.set_shown(false);
        v.set_shown(false);
        assert_eq!(
            log.lock().unwrap().pauses,
            [true, false, true],
            "told once per change"
        );
        assert_eq!(v.wake(), None, "a held picture wakes nobody");
        v.set_shown(true);
        assert_eq!(log.lock().unwrap().pauses, [true, false, true, false]);
    }

    #[test]
    fn the_source_is_told_the_pixel_size_only_when_it_changes() {
        let (src, log) = Fake::new();
        let mut v = Video::new(Box::new(src), true);
        v.set_rect(Some((10, 5)), 8, 16);
        v.set_rect(Some((10, 5)), 8, 16);
        v.set_rect(Some((12, 6)), 8, 16);
        v.set_rect(None, 8, 16);
        assert_eq!(log.lock().unwrap().sizes, [(80, 80), (96, 96)]);
        assert_eq!(
            log.lock().unwrap().pauses,
            [true, false, true],
            "no room holds it"
        );
    }

    #[test]
    fn the_newest_frame_stays_until_a_newer_one_comes() {
        let (src, log) = Fake::new();
        let mut v = Video::new(Box::new(src), true);
        assert!(v.frame().is_none());
        let f = |seq| Shot {
            seq,
            pic: Arc::new(PackedFrame::blank(
                &crate::emote::fbpack::test_format(4),
                2,
                2,
            )),
        };
        log.lock().unwrap().next = Some(f(1));
        assert_eq!(v.frame().unwrap().seq, 1);
        assert_eq!(v.frame().unwrap().seq, 1);
        log.lock().unwrap().next = Some(f(2));
        assert_eq!(v.frame().unwrap().seq, 2);
    }
}
