//! the framebuffer's native pixel format, and decoded frames packed into it once
//! at load time so a paint is a row copy, never a per-pixel conversion.

use image::RgbaImage;

use super::fbdev::{FixScreeninfo, VarScreeninfo};

/// packed pixel-format description read from the framebuffer once.
#[derive(Clone, Debug)]
pub struct Format {
    pub bpp: usize, // bytes per pixel
    pub line_len: usize,
    pub xoff: usize,
    pub yoff: usize,
    pub xres: usize,
    pub yres: usize,
    pub r: (u32, u32), // (offset, length)
    pub g: (u32, u32),
    pub b: (u32, u32),
}

impl Format {
    /// can we paint this screen at all? true colour in 15 to 32 bits per pixel with all three
    /// channels in bitfields. an 8-bit palette (pseudocolor) screen would be written garbage.
    pub fn supported(v: &VarScreeninfo) -> bool {
        (15..=32).contains(&v.bits_per_pixel)
            && v.red.length > 0
            && v.green.length > 0
            && v.blue.length > 0
    }

    pub fn from_info(v: &VarScreeninfo, f: &FixScreeninfo) -> Format {
        Format {
            bpp: v.bits_per_pixel.div_ceil(8).max(1) as usize,
            line_len: f.line_length as usize,
            xoff: v.xoffset as usize,
            yoff: v.yoffset as usize,
            xres: v.xres as usize,
            yres: v.yres as usize,
            r: (v.red.offset, v.red.length),
            g: (v.green.offset, v.green.length),
            b: (v.blue.offset, v.blue.length),
        }
    }

    /// byte offset of screen pixel (x, y) in the device.
    pub fn offset(&self, x: usize, y: usize) -> u64 {
        ((y + self.yoff) * self.line_len + (x + self.xoff) * self.bpp) as u64
    }
}

/// pack an 8-bit rgb triple into the framebuffer's native pixel per its
/// bitfields (handles 16/24/32bpp: rgb565, xrgb8888, etc.).
pub fn pack(f: &Format, r: u8, g: u8, b: u8) -> u32 {
    let c = |v: u8, (off, len): (u32, u32)| {
        let len = len.min(8);
        ((v as u32) >> (8 - len)).checked_shl(off).unwrap_or(0)
    };
    c(r, f.r) | c(g, f.g) | c(b, f.b)
}

/// one frame in the device's own bytes: `h` rows of `w` pixels, back to back.
pub struct PackedFrame {
    pub w: usize,
    pub h: usize,
    pub bytes: Vec<u8>,
    bpp: usize,
}

impl PackedFrame {
    pub fn row(&self, y: usize) -> &[u8] {
        let n = self.w * self.bpp;
        &self.bytes[y * n..(y + 1) * n]
    }
}

impl PackedFrame {
    /// an all-black frame, to be filled again and again (see [`Self::fill_bgr0`]).
    pub fn blank(f: &Format, w: usize, h: usize) -> PackedFrame {
        PackedFrame {
            w,
            h,
            bytes: vec![0; w * h * f.bpp],
            bpp: f.bpp,
        }
    }

    /// is this screen's pixel exactly the bytes `b, g, r, 0`: the layout a decoder can write into the
    /// frame directly, with no conversion at all.
    pub fn is_bgr0(f: &Format) -> bool {
        f.bpp == 4 && f.r == (16, 8) && f.g == (8, 8) && f.b == (0, 8)
    }

    /// this frame's pixels from a decoder's `bgr0` rows (4 bytes a pixel: b, g, r, unused), packed
    /// into the device's bytes in place. nothing is allocated.
    pub fn fill_bgr0(&mut self, f: &Format, src: &[u8]) {
        let n = f.bpp.min(4);
        for (px, out) in src.chunks_exact(4).zip(self.bytes.chunks_exact_mut(f.bpp)) {
            let le = pack(f, px[2], px[1], px[0]).to_le_bytes();
            out[..n].copy_from_slice(&le[..n]);
            out[n..].fill(0);
        }
    }
}

/// opaque pixels as they are, transparent → black, so the reserved cells stay
/// clean (no ghosting) every frame.
pub fn pack_image(f: &Format, img: &RgbaImage) -> PackedFrame {
    let (w, h) = img.dimensions();
    let mut bytes = Vec::with_capacity(w as usize * h as usize * f.bpp);
    for pixel in img.pixels() {
        let [r, g, b, a] = pixel.0;
        let (r, g, b) = if a < 128 { (0, 0, 0) } else { (r, g, b) };
        let le = pack(f, r, g, b).to_le_bytes();
        let n = f.bpp.min(4);
        bytes.extend_from_slice(&le[..n]);
        bytes.resize(bytes.len() + (f.bpp - n), 0);
    }
    PackedFrame {
        w: w as usize,
        h: h as usize,
        bytes,
        bpp: f.bpp,
    }
}

#[cfg(test)]
pub(crate) fn test_format(bpp: usize) -> Format {
    let (r, g, b) = match bpp {
        2 => ((11, 5), (5, 6), (0, 5)),
        _ => ((16, 8), (8, 8), (0, 8)),
    };
    Format {
        bpp,
        line_len: 64 * bpp,
        xoff: 0,
        yoff: 0,
        xres: 64,
        yres: 32,
        r,
        g,
        b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn var(bits: u32, rgb: (u32, u32, u32)) -> VarScreeninfo {
        let mut v = VarScreeninfo {
            bits_per_pixel: bits,
            ..Default::default()
        };
        v.red.length = rgb.0;
        v.green.length = rgb.1;
        v.blue.length = rgb.2;
        v
    }

    #[test]
    fn a_15_bit_screen_takes_two_bytes_a_pixel_and_a_palette_screen_is_refused() {
        let fix = FixScreeninfo::default();
        assert_eq!(Format::from_info(&var(15, (5, 5, 5)), &fix).bpp, 2);
        assert_eq!(Format::from_info(&var(16, (5, 6, 5)), &fix).bpp, 2);
        assert_eq!(Format::from_info(&var(24, (8, 8, 8)), &fix).bpp, 3);
        assert!(Format::supported(&var(15, (5, 5, 5))));
        assert!(Format::supported(&var(32, (8, 8, 8))));
        assert!(!Format::supported(&var(8, (0, 0, 0))), "pseudocolor");
        assert!(
            !Format::supported(&var(8, (8, 8, 8))),
            "8 bits is a palette"
        );
        assert!(!Format::supported(&var(0, (8, 8, 8))));
    }

    #[test]
    fn rgb565_packs_into_two_little_endian_bytes() {
        let f = test_format(2);
        let img = RgbaImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([255, 0, 0, 255])
            }
        });
        let p = pack_image(&f, &img);
        assert_eq!(p.row(0), &[0xff, 0xff, 0x00, 0xf8]);
    }

    #[test]
    fn rgb888_packs_into_three_bytes_blue_first() {
        let f = test_format(3);
        let img = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
        assert_eq!(pack_image(&f, &img).row(0), &[3, 2, 1]);
    }

    #[test]
    fn xrgb8888_packs_into_four_bytes_with_a_zero_pad() {
        let f = test_format(4);
        let img = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
        assert_eq!(pack_image(&f, &img).row(0), &[3, 2, 1, 0]);
    }

    #[test]
    fn transparent_pixels_pack_as_black_and_rows_stay_separate() {
        let f = test_format(4);
        let img = RgbaImage::from_fn(2, 2, |x, y| {
            if (x, y) == (1, 1) {
                Rgba([9, 9, 9, 255])
            } else {
                Rgba([200, 200, 200, 10])
            }
        });
        let p = pack_image(&f, &img);
        assert_eq!((p.w, p.h), (2, 2));
        assert_eq!(p.row(0), &[0; 8]);
        assert_eq!(p.row(1), &[0, 0, 0, 0, 9, 9, 9, 0]);
    }

    #[test]
    fn a_decoders_bgr0_rows_pack_into_the_screens_bytes_in_place() {
        let src = [8, 4, 8, 0, 0, 0, 255, 0];
        let f = test_format(2);
        let mut p = PackedFrame::blank(&f, 2, 1);
        p.fill_bgr0(&f, &src);
        assert_eq!(
            p.row(0),
            &[0x21, 0x08, 0x00, 0xf8][..],
            "rgb565 of a dim colour and red"
        );
        let f = test_format(4);
        let mut p = PackedFrame::blank(&f, 2, 1);
        p.fill_bgr0(&f, &src);
        assert_eq!(p.row(0), &[8, 4, 8, 0, 0, 0, 255, 0], "the same bytes");
        assert!(PackedFrame::is_bgr0(&f));
        assert!(!PackedFrame::is_bgr0(&test_format(2)));
        assert!(!PackedFrame::is_bgr0(&test_format(3)));
    }

    #[test]
    fn offset_walks_rows_by_line_length() {
        let mut f = test_format(4);
        f.line_len = 300;
        assert_eq!(f.offset(2, 3), 3 * 300 + 8);
        f.xoff = 1;
        f.yoff = 1;
        assert_eq!(f.offset(0, 0), 300 + 4);
    }
}
