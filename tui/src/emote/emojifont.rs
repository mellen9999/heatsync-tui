//! an emoji's picture, taken from the colour emoji font the system already has
//! (noto color emoji on most linux boxes). the bare console's own font has 256 or
//! 512 glyphs and no emoji at all, so this is where the console tier gets one.
//! nothing is fetched and nothing is bundled: the person's own installed file.
//!
//! the font is memory-mapped, not read: a 10MB file costs only the pages a lookup
//! touches (its tables, ~100KB, and a few KB per picture), and they are the kernel's
//! to drop. one sequence (a flag, a skin tone, a family) is one picture when the
//! font joins it into one glyph: its ligature lookups (gsub type 4) are walked here,
//! no shaper. pictures are the font's own png strikes (cbdt, sbix); a font that only
//! draws in vector layers (colr) is not one we can use.
//!
//! no framebuffer knowledge: a cluster in, rgba out.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use image::RgbaImage;
use ttf_parser::gsub::SubstitutionSubtable;
use ttf_parser::{Face, GlyphId, RasterImageFormat};

/// a font file past this is not an emoji font we will map (apple's is ~180MB).
const MAX_FONT: u64 = 512 << 20;
/// the longest sequence looked up, in characters. the longest real emoji is 10
/// (a kiss with two skin tones); a 40-character joiner chain from chat is not one.
pub const MAX_CHARS: usize = 16;
/// the emoji a usable font must hold.
const PROBE: char = '\u{1F600}';

/// what a font file is to us.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Kind {
    /// png pictures we can draw.
    Bitmaps,
    /// colour from vector layers only: not drawable here.
    Colr,
    /// no colour emoji at all (or not a font).
    Plain,
}

/// a read-only mapping of a file, unmapped on drop.
struct Map {
    ptr: *mut libc::c_void,
    len: usize,
}

// SAFETY: the mapping is read-only and owned; nothing aliases it mutably.
unsafe impl Send for Map {}

impl Map {
    fn open(file: &File, len: u64) -> io::Result<Map> {
        if len == 0 || len > MAX_FONT {
            return Err(io::Error::other("not a font size"));
        }
        let len = len as usize;
        // SAFETY: a fresh private read-only mapping of an open file; the result is checked.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Map { ptr, len })
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: unmapping exactly what open mapped, once.
        unsafe {
            libc::munmap(self.ptr, self.len);
        }
    }
}

/// which file it was: a font replaced on disk (a package update) is mapped again.
#[derive(PartialEq, Eq, Clone, Copy)]
struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
}

impl Stamp {
    fn of(m: &std::fs::Metadata) -> Stamp {
        Stamp {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            mtime: m.mtime(),
        }
    }
}

/// an open colour emoji font.
pub struct Font {
    // declared before the mapping, so it is dropped first: it borrows it
    face: Face<'static>,
    /// held, never read: the pages `face` reads
    _map: Map,
    path: PathBuf,
    stamp: Stamp,
}

impl Font {
    /// map and parse a font file; None when it is not one.
    pub fn open(path: &Path) -> Option<Font> {
        let file = File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        let map = Map::open(&file, meta.len()).ok()?;
        // SAFETY: the slice points into `map`, which this Font owns and never moves the
        // pages of (a mapping stays where it is when its owner moves), and `face` is
        // dropped before `map`. 'static only names that, it never escapes `self`.
        let bytes: &'static [u8] =
            unsafe { std::slice::from_raw_parts(map.ptr as *const u8, map.len) };
        let face = Face::parse(bytes, 0).ok()?;
        Some(Font {
            face,
            _map: map,
            path: path.to_path_buf(),
            stamp: Stamp::of(&meta),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// the file on disk is no longer the one mapped (replaced, rewritten, gone).
    pub fn stale(&self) -> bool {
        std::fs::metadata(&self.path).map_or(true, |m| Stamp::of(&m) != self.stamp)
    }

    pub fn kind(&self) -> Kind {
        let t = self.face.tables();
        let png = self
            .face
            .glyph_index(PROBE)
            .and_then(|g| self.face.glyph_raster_image(g, 64))
            .is_some_and(|r| r.format == RasterImageFormat::PNG);
        if png {
            Kind::Bitmaps
        } else if t.colr.is_some() {
            Kind::Colr
        } else {
            Kind::Plain
        }
    }

    /// the one glyph the font draws `cluster` as, None when it has none (a sequence
    /// it does not join, a character it lacks).
    pub fn glyph(&self, cluster: &str) -> Option<GlyphId> {
        if cluster.chars().nth(MAX_CHARS).is_some() {
            return None;
        }
        // as typed first, then without variation selectors: fonts differ on whether
        // a sequence's ligature carries them
        self.joined(cluster, false)
            .or_else(|| self.joined(cluster, true))
    }

    fn joined(&self, cluster: &str, bare: bool) -> Option<GlyphId> {
        let mut gs = Vec::with_capacity(MAX_CHARS);
        for c in cluster.chars() {
            if bare && selector(c) {
                continue;
            }
            match self.face.glyph_index(c) {
                Some(g) => gs.push(g),
                // a selector the font has no glyph for changes nothing
                None if selector(c) => {}
                None => return None,
            }
        }
        ligate(&self.face, &mut gs);
        // a selector left over after joining is invisible
        let vs = ['\u{FE0E}', '\u{FE0F}'].map(|c| self.face.glyph_index(c));
        gs.retain(|g| !vs.contains(&Some(*g)));
        match gs[..] {
            [g] => Some(g),
            _ => None,
        }
    }

    /// `cluster`'s picture, from the strike nearest `px` pixels tall. decoded with the
    /// emote decoder and its limits.
    pub fn picture(&self, cluster: &str, px: u16) -> Option<RgbaImage> {
        let g = self.glyph(cluster)?;
        let r = self.face.glyph_raster_image(g, px.max(1))?;
        if r.format != RasterImageFormat::PNG {
            return None;
        }
        let img = super::decode::decode(r.data)
            .ok()?
            .frames
            .into_iter()
            .next()?
            .img;
        (img.width() > 0 && img.height() > 0).then_some(img)
    }
}

fn selector(c: char) -> bool {
    matches!(c, '\u{FE0E}' | '\u{FE0F}')
}

/// join glyphs the way the font's ligature lookups say, in lookup order, each
/// lookup over the whole run once. the run is at most [`MAX_CHARS`] glyphs, so
/// this is bounded however the font is built.
fn ligate(face: &Face, gs: &mut Vec<GlyphId>) {
    let Some(gsub) = face.tables().gsub else {
        return;
    };
    for li in 0..gsub.lookups.len() {
        let Some(lookup) = gsub.lookups.get(li) else {
            continue;
        };
        let mut i = 0;
        while i < gs.len() {
            if let Some((g, n)) = lookup
                .subtables
                .into_iter::<SubstitutionSubtable>()
                .find_map(|st| ligature_at(&st, &gs[i..]))
            {
                gs.splice(i..i + n, [g]);
            }
            i += 1;
        }
    }
}

/// the ligature this subtable makes of the glyphs `run` starts with, and how many it takes.
fn ligature_at(st: &SubstitutionSubtable, run: &[GlyphId]) -> Option<(GlyphId, usize)> {
    let SubstitutionSubtable::Ligature(l) = st else {
        return None;
    };
    let (first, rest) = run.split_first()?;
    let set = l.ligature_sets.get(l.coverage.get(*first)?)?;
    set.into_iter().find_map(|lig| {
        let n = usize::from(lig.components.len());
        let matches = n <= rest.len() && lig.components.into_iter().zip(rest).all(|(a, b)| a == *b);
        matches.then_some((lig.glyph, n + 1))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// the machine's colour emoji font, or None after saying so out loud: a ci runner
    /// may have none, and a silent pass would claim pictures were checked.
    pub(crate) fn system_font(test: &str) -> Option<Font> {
        let found = super::super::emojifind::find();
        if found.is_none() {
            // straight to stderr, past the test harness's capture, so the skip is seen
            let _ = writeln!(
                io::stderr(),
                "SKIPPED {test}: no colour emoji font on this machine (install noto-fonts-emoji)"
            );
        }
        found
    }

    #[test]
    fn every_kind_of_sequence_is_one_picture() {
        let Some(font) = system_font("every_kind_of_sequence_is_one_picture") else {
            return;
        };
        for e in [
            "\u{1F307}",                                   // 🌇 one code point
            "\u{2764}\u{FE0F}",                            // ❤️ with the emoji selector
            "\u{1F44D}\u{1F3FD}",                          // 👍🏽 skin tone
            "\u{1F1EF}\u{1F1F5}",                          // 🇯🇵 flag
            "1\u{FE0F}\u{20E3}",                           // 1️⃣ keycap
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", // 👨‍👩‍👧 family
            "\u{1F469}\u{200D}\u{1F692}",                  // 👩‍🚒 profession
            "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",          // 🏳️‍🌈
        ] {
            let img = font
                .picture(e, 16)
                .unwrap_or_else(|| panic!("{e} has no picture"));
            assert!(img.width() >= 16 && img.height() >= 16, "{e}");
            assert!(img.pixels().any(|p| p[3] > 0), "{e} is see-through");
        }
        // the family is its own glyph, not its first member's
        assert_ne!(
            font.glyph("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"),
            font.glyph("\u{1F468}")
        );
        assert_ne!(font.glyph("\u{1F44D}\u{1F3FD}"), font.glyph("\u{1F44D}"));
        assert_eq!(font.kind(), Kind::Bitmaps);
    }

    #[test]
    fn what_the_font_cannot_join_has_no_picture() {
        let Some(font) = system_font("what_the_font_cannot_join_has_no_picture") else {
            return;
        };
        let chain = ["\u{1F468}"; 40].join("\u{200D}");
        for s in [
            chain.as_str(),
            "\u{200D}",
            "\u{FE0F}",
            "\u{1F1EF}\u{1F1EF}", // no such flag
            "\u{1FAFF}",          // unassigned
            "\u{10FFFF}",
            "\u{1F307}\u{1F307}", // two pictures, not one
            "",
            "a",
        ] {
            assert!(font.picture(s, 16).is_none(), "{s:?}");
        }
    }

    #[test]
    fn a_file_that_is_not_a_colour_emoji_font_is_told_apart() {
        assert!(Font::open(Path::new("/dev/null")).is_none());
        assert!(Font::open(Path::new("/definitely/not/here.ttf")).is_none());
        assert!(Font::open(Path::new("/")).is_none());
        let dir = std::env::temp_dir().join(format!("hs-emojifont-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let junk = dir.join("junk.ttf");
        std::fs::write(&junk, b"\0\x01\0\0 not really a font").unwrap();
        assert!(Font::open(&junk).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_replaced_font_file_reads_as_stale() {
        let Some(font) = system_font("a_replaced_font_file_reads_as_stale") else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("hs-emojistale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("e.ttf");
        std::fs::copy(font.path(), &copy).unwrap();
        let mine = Font::open(&copy).unwrap();
        assert!(!mine.stale());
        // replaced the way a package manager does it: a new file renamed over the old
        let next = dir.join("e.ttf.new");
        std::fs::copy(font.path(), &next).unwrap();
        std::fs::rename(&next, &copy).unwrap();
        assert!(mine.stale());
        // the old mapping still reads: the replaced file lives on until it is unmapped
        assert!(mine.picture("\u{1F307}", 16).is_some());
        drop(mine);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
