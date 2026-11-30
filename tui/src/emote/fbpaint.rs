//! writes emote pixels to the console and keeps them honest. a paint is one
//! `pwrite` per scanline of the placement's WHOLE reserved rect (the cells
//! under it may still hold old glyph pixels, so the image is padded with black).
//! it remembers what it painted and a few check pixels of each, so a clobber
//! the text layer never hears about — a tmux redraw, a console unblank — is
//! found by reading the pixels back and repaired.

use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::fbdev::Dev;
use super::fbmeter::{Check, Meter};
use super::fbpack::{Format, PackedFrame};

/// one placement to put on screen: its rect in pixels and the frame to show.
pub struct Item<'a> {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub url: &'a str,
    pub idx: usize,
    pub frame: &'a Arc<PackedFrame>,
}

struct Painted {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    idx: usize,
    url: String,
    frame: Arc<PackedFrame>,
    checks: Vec<Check>,
}

impl Painted {
    fn is(&self, it: &Item) -> bool {
        self.w == it.w && self.h == it.h && self.idx == it.idx && self.url == it.url
    }
}

pub struct Painter {
    dev: Arc<dyn Dev>,
    fmt: Format,
    painted: HashMap<(usize, usize), Painted>,
    scratch: Vec<u8>,
    meter: Option<Meter>,
}

impl Painter {
    pub fn new(dev: Arc<dyn Dev>, fmt: Format, meter: Option<Meter>) -> Painter {
        Painter {
            dev,
            fmt,
            painted: HashMap::new(),
            scratch: Vec::new(),
            meter,
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.painted.is_empty()
    }

    /// put `items` on screen. a placement already showing exactly this is left
    /// alone (its cells are skipped, nothing touches the pixels); `force`
    /// rewrites every one. what is no longer in `items` is forgotten — the text
    /// layer erases its cells. returns how many were written.
    pub fn paint(&mut self, items: &[Item], force: bool) -> usize {
        let mut now = HashMap::with_capacity(items.len());
        let mut written = 0;
        for it in items {
            let key = (it.x, it.y);
            if !force {
                if let Some(p) = self.painted.remove(&key) {
                    if p.is(it) {
                        now.insert(key, p);
                        continue;
                    }
                }
            }
            // a failed write is not remembered, so the next frame tries again
            if let Some(p) = self.write(it) {
                now.insert(key, p);
                written += 1;
            }
        }
        self.painted = now;
        self.watch();
        written
    }

    /// nothing is on screen any more (hidden, cleared): remember nothing.
    pub fn forget(&mut self) {
        self.painted.clear();
        self.watch();
    }

    /// read every placement's check pixels back and repaint the ones that changed.
    pub fn verify(&mut self) -> usize {
        let bad: Vec<_> = self
            .painted
            .iter()
            .filter(|(_, p)| !self.intact(p))
            .map(|(k, _)| *k)
            .collect();
        let mut fixed = 0;
        for key in bad {
            let Some(p) = self.painted.remove(&key) else {
                continue;
            };
            let it = Item {
                x: p.x,
                y: p.y,
                w: p.w,
                h: p.h,
                url: &p.url,
                idx: p.idx,
                frame: &p.frame,
            };
            if let Some(np) = self.write(&it) {
                self.painted.insert(key, np);
                fixed += 1;
            }
        }
        if fixed > 0 {
            if let Some(m) = &self.meter {
                m.repaired(fixed);
            }
            self.watch();
        }
        fixed
    }

    /// verify over and over for `span` — right after a repaint or a tidy-up
    /// frame, when a late redraw is most likely to land on top of us.
    pub fn burst(&mut self, span: Duration, step: Duration) -> usize {
        let end = Instant::now() + span;
        let mut fixed = 0;
        loop {
            fixed += self.verify();
            if Instant::now() >= end {
                return fixed;
            }
            thread::sleep(step);
        }
    }

    fn intact(&self, p: &Painted) -> bool {
        let bpp = self.fmt.bpp.min(4);
        p.checks.iter().all(|(off, want)| {
            let mut got = [0u8; 4];
            // a read that fails says nothing about the pixels: don't thrash
            self.dev.read_at(&mut got[..bpp], *off).is_err() || got[..bpp] == want[..bpp]
        })
    }

    fn watch(&self) {
        if let Some(m) = &self.meter {
            m.watch(self.painted.values().map(|p| p.checks.clone()).collect());
        }
    }

    /// one pwrite per scanline of the whole rect, clipped to the screen.
    fn write(&mut self, it: &Item) -> Option<Painted> {
        let f = &self.fmt;
        let rw = it.w.min(f.xres.saturating_sub(it.x));
        let rh = it.h.min(f.yres.saturating_sub(it.y));
        if rw == 0 || rh == 0 {
            return None;
        }
        let copy = it.frame.w.min(rw) * f.bpp;
        self.scratch.clear();
        self.scratch.resize(rw * f.bpp, 0);
        for row in 0..rh {
            if row < it.frame.h {
                self.scratch[..copy].copy_from_slice(&it.frame.row(row)[..copy]);
            } else {
                self.scratch[..copy].fill(0);
            }
            self.dev
                .write_at(&self.scratch, self.fmt.offset(it.x, it.y + row))
                .ok()?;
        }
        Some(Painted {
            x: it.x,
            y: it.y,
            w: it.w,
            h: it.h,
            idx: it.idx,
            url: it.url.to_string(),
            frame: Arc::clone(it.frame),
            checks: checks(&self.fmt, it, rw, rh),
        })
    }
}

/// up to three lit pixels spread through the image: black proves nothing, a
/// blanked cell is black.
fn checks(f: &Format, it: &Item, rw: usize, rh: usize) -> Vec<Check> {
    let fr = it.frame;
    let total = fr.w * fr.h;
    let mut out: Vec<Check> = Vec::new();
    for k in 1..=3 {
        for i in (total * k / 4)..total {
            let (px, py) = (i % fr.w, i / fr.w);
            if px >= rw || py >= rh {
                continue;
            }
            let bytes = &fr.row(py)[px * f.bpp..px * f.bpp + f.bpp];
            if bytes.iter().all(|b| *b == 0) {
                continue;
            }
            let off = f.offset(it.x + px, it.y + py);
            if !out.iter().any(|(o, _)| *o == off) {
                let mut want = [0u8; 4];
                let n = f.bpp.min(4);
                want[..n].copy_from_slice(&bytes[..n]);
                out.push((off, want));
            }
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::fbdev::MemDev;
    use crate::emote::fbpack::{pack_image, test_format};
    use image::{Rgba, RgbaImage};

    struct Rig {
        dev: Arc<MemDev>,
        painter: Painter,
        fmt: Format,
    }

    fn rig() -> Rig {
        let fmt = test_format(4);
        let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
        let painter = Painter::new(dev.clone(), fmt.clone(), None);
        Rig { dev, painter, fmt }
    }

    fn solid(fmt: &Format, w: u32, h: u32, rgb: [u8; 3]) -> Arc<PackedFrame> {
        let px = Rgba([rgb[0], rgb[1], rgb[2], 255]);
        Arc::new(pack_image(fmt, &RgbaImage::from_pixel(w, h, px)))
    }

    fn item<'a>(x: usize, y: usize, w: usize, h: usize, f: &'a Arc<PackedFrame>) -> Item<'a> {
        Item {
            x,
            y,
            w,
            h,
            url: "e",
            idx: 0,
            frame: f,
        }
    }

    fn px(r: &Rig, x: usize, y: usize) -> [u8; 4] {
        let mut b = [0u8; 4];
        r.dev.read_at(&mut b, r.fmt.offset(x, y)).unwrap();
        b
    }

    #[test]
    fn a_paint_covers_the_whole_reserved_rect_padding_black_around_the_image() {
        let mut r = rig();
        // old glyph pixels everywhere
        r.dev.0.lock().unwrap().fill(0xff);
        let f = solid(&r.fmt, 4, 4, [1, 2, 3]);
        assert_eq!(r.painter.paint(&[item(8, 8, 8, 8, &f)], false), 1);
        assert_eq!(px(&r, 8, 8), [3, 2, 1, 0]); // the image
        assert_eq!(px(&r, 11, 11), [3, 2, 1, 0]);
        assert_eq!(px(&r, 12, 8), [0; 4]); // padding right of it
        assert_eq!(px(&r, 8, 12), [0; 4]); // padding under it
        assert_eq!(px(&r, 15, 15), [0; 4]); // the far corner of the rect
        assert_eq!(px(&r, 16, 8), [0xff; 4]); // beyond the rect: untouched
        assert_eq!(px(&r, 7, 8), [0xff; 4]);
        assert_eq!(px(&r, 8, 16), [0xff; 4]);
    }

    #[test]
    fn an_image_bigger_than_its_rect_is_clipped_not_spilled() {
        let mut r = rig();
        r.dev.0.lock().unwrap().fill(0xff);
        let f = solid(&r.fmt, 8, 8, [1, 2, 3]);
        r.painter.paint(&[item(8, 8, 4, 4, &f)], false);
        assert_eq!(px(&r, 11, 11), [3, 2, 1, 0]);
        assert_eq!(px(&r, 12, 8), [0xff; 4]);
        assert_eq!(px(&r, 8, 12), [0xff; 4]);
    }

    #[test]
    fn what_is_already_showing_is_not_rewritten_unless_forced() {
        let mut r = rig();
        let f = solid(&r.fmt, 4, 4, [1, 2, 3]);
        assert_eq!(r.painter.paint(&[item(0, 0, 4, 4, &f)], false), 1);
        assert_eq!(r.painter.paint(&[item(0, 0, 4, 4, &f)], false), 0);
        assert_eq!(r.painter.paint(&[item(0, 0, 4, 4, &f)], true), 1);
        // another frame of the same emote is a new paint
        let mut next = item(0, 0, 4, 4, &f);
        next.idx = 1;
        assert_eq!(r.painter.paint(&[next], false), 1);
    }

    #[test]
    fn verify_repairs_a_placement_something_else_painted_over() {
        let mut r = rig();
        let f = solid(&r.fmt, 8, 8, [1, 2, 3]);
        r.painter.paint(&[item(8, 8, 8, 8, &f)], false);
        assert_eq!(r.painter.verify(), 0);
        // a redraw blanks the whole rect
        for y in 8..16 {
            r.dev.write_at(&[0; 32], r.fmt.offset(8, y)).unwrap();
        }
        assert_eq!(px(&r, 8, 8), [0; 4]);
        assert_eq!(r.painter.verify(), 1);
        assert_eq!(px(&r, 8, 8), [3, 2, 1, 0]);
        assert_eq!(px(&r, 15, 15), [3, 2, 1, 0]);
        assert_eq!(r.painter.verify(), 0);
    }

    #[test]
    fn a_burst_keeps_watching_and_stops_at_its_span() {
        let mut r = rig();
        let f = solid(&r.fmt, 4, 4, [1, 2, 3]);
        r.painter.paint(&[item(0, 0, 4, 4, &f)], false);
        r.dev.write_at(&[0; 16], r.fmt.offset(0, 0)).unwrap();
        r.dev.write_at(&[0; 16], r.fmt.offset(0, 1)).unwrap();
        r.dev.write_at(&[0; 16], r.fmt.offset(0, 2)).unwrap();
        r.dev.write_at(&[0; 16], r.fmt.offset(0, 3)).unwrap();
        let n = r
            .painter
            .burst(Duration::from_millis(5), Duration::from_micros(200));
        assert_eq!(n, 1);
        assert_eq!(px(&r, 0, 0), [3, 2, 1, 0]);
    }

    #[test]
    fn a_black_image_has_nothing_to_check_and_is_never_repainted() {
        let mut r = rig();
        let f = solid(&r.fmt, 4, 4, [0, 0, 0]);
        r.painter.paint(&[item(0, 0, 4, 4, &f)], false);
        assert_eq!(r.painter.verify(), 0);
    }

    #[test]
    fn departed_placements_are_forgotten() {
        let mut r = rig();
        let f = solid(&r.fmt, 4, 4, [1, 2, 3]);
        r.painter.paint(&[item(0, 0, 4, 4, &f)], false);
        r.painter.paint(&[], false);
        assert!(r.painter.is_empty());
        r.painter.paint(&[item(0, 0, 4, 4, &f)], false);
        r.painter.forget();
        assert!(r.painter.is_empty());
    }

    #[test]
    fn a_rect_hanging_off_the_screen_is_clipped_to_it() {
        let mut r = rig();
        let f = solid(&r.fmt, 8, 8, [1, 2, 3]);
        assert_eq!(r.painter.paint(&[item(60, 28, 8, 8, &f)], false), 1);
        assert_eq!(px(&r, 63, 31), [3, 2, 1, 0]);
        assert_eq!(r.painter.paint(&[item(70, 0, 8, 8, &f)], false), 0);
    }
}
