//! a 7TV picture paint that moves: an animated webp under `url` (115 of the 145 picture paints). a cell has
//! one colour, so each frame of the picture is boiled down, off the draw path, to the colours across it (as
//! the still one is, `Paint::from_strip`) with how opaque each is: a shine that sweeps over the chatter's own
//! colour is clear where it is not. the film is those frames and how long each lasts; the caller names the
//! instant (unix milliseconds, every name on screen asks the same one) and the colour the name wears under
//! the picture, and gets one colour per character. pure data and time, no clock, no io.

/// frames a film keeps, the loop as a whole: a longer one is thinned (a skipped frame's time goes to the one
/// before it) so a hostile picture cannot grow the cache.
pub const MAX_FRAMES: usize = 48;
/// the loop of a film, at most: past it the picture is not a paint.
const MAX_LOOP_MS: u64 = 30_000;
/// a frame no one set a time for lasts this long (a browser's own floor for a zero delay).
const DEFAULT_MS: u32 = 100;

/// one column of a frame: straight rgb and how opaque it is.
pub type Col = [u8; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    /// where each frame ends in the loop, ms, rising; the last is the loop's length.
    ends: Vec<u32>,
    /// the columns of each frame, left to right, evenly spaced across the name.
    frames: Vec<Vec<Col>>,
}

impl Film {
    /// `frames` = (how long it shows in ms, its columns). a picture of fewer than two frames does not move,
    /// and a frame with no columns is no frame: none for either.
    pub fn new(frames: &[(u32, Vec<Col>)]) -> Option<Film> {
        let kept: Vec<&(u32, Vec<Col>)> = frames.iter().filter(|f| !f.1.is_empty()).collect();
        if kept.len() < 2 {
            return None;
        }
        let stride = kept.len().div_ceil(MAX_FRAMES);
        let mut ends: Vec<u32> = Vec::new();
        let mut out: Vec<Vec<Col>> = Vec::new();
        let mut total = 0u64;
        for (i, f) in kept.iter().enumerate() {
            let ms = if f.0 == 0 { DEFAULT_MS } else { f.0 };
            total += u64::from(ms);
            if i % stride == 0 {
                out.push(f.1.clone());
                ends.push(0);
            }
            *ends.last_mut()? = u32::try_from(total).ok()?;
        }
        (out.len() >= 2 && total <= MAX_LOOP_MS).then_some(Film { ends, frames: out })
    }

    /// the loop's length in ms.
    pub fn len_ms(&self) -> u32 {
        self.ends.last().copied().unwrap_or(1).max(1)
    }

    /// the frame showing at `ms` (the loop runs from 0).
    fn frame(&self, ms: u64) -> &[Col] {
        let t = (ms % u64::from(self.len_ms())) as u32;
        let i = self
            .ends
            .partition_point(|&e| e <= t)
            .min(self.frames.len() - 1);
        &self.frames[i]
    }

    /// the colour of the picture at `t` (0 = its left edge, 1 = its right) at `ms`, over `under`: the columns
    /// either side mixed by how opaque each is, the rest the name's own colour.
    pub fn rgb(&self, t: f32, ms: u64, under: [u8; 3]) -> [u8; 3] {
        let cols = self.frame(ms);
        let at = t.clamp(0.0, 1.0) * (cols.len() - 1) as f32;
        let (lo, hi) = (
            at.floor() as usize,
            (at.ceil() as usize).min(cols.len() - 1),
        );
        let k = at - lo as f32;
        // premultiplied, so a clear column fades toward its neighbour without darkening it
        let pm = |c: Col| {
            let a = f32::from(c[3]) / 255.0;
            [
                f32::from(c[0]) * a,
                f32::from(c[1]) * a,
                f32::from(c[2]) * a,
                a,
            ]
        };
        let (a, b) = (pm(cols[lo]), pm(cols[hi]));
        let m: Vec<f32> = (0..4).map(|i| a[i] + (b[i] - a[i]) * k).collect();
        let over = |c: usize| {
            (m[c] + f32::from(under[c]) * (1.0 - m[3]))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        [over(0), over(1), over(2)]
    }

    /// what the film looks like, for a cache key: same frames, same hash.
    pub fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.ends.hash(h);
        self.frames.hash(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Col = [255, 255, 255, 255];
    const CLEAR: Col = [255, 255, 255, 0];

    fn sweep() -> Film {
        // a white bar on a clear picture, moving left to right: three frames of 100ms
        Film::new(&[
            (100, vec![WHITE, CLEAR, CLEAR]),
            (100, vec![CLEAR, WHITE, CLEAR]),
            (100, vec![CLEAR, CLEAR, WHITE]),
        ])
        .unwrap()
    }

    #[test]
    fn a_clear_picture_shows_the_names_own_colour_and_the_bar_crosses_it() {
        let f = sweep();
        let own = [200, 30, 30];
        assert_eq!(
            f.rgb(0.0, 0, own),
            [255, 255, 255],
            "the bar on the left in the first frame"
        );
        assert_eq!(
            f.rgb(1.0, 0, own),
            own,
            "clear on the right: the name's colour"
        );
        assert_eq!(
            f.rgb(0.5, 150, own),
            [255, 255, 255],
            "the second frame has it in the middle"
        );
        assert_eq!(
            f.rgb(1.0, 250, own),
            [255, 255, 255],
            "the third has it on the right"
        );
        assert_eq!(f.rgb(0.0, 250, own), own);
        // the loop runs round
        assert_eq!(f.rgb(0.0, 300, own), f.rgb(0.0, 0, own));
        assert_eq!(f.rgb(0.0, 3_000_000, own), f.rgb(0.0, 0, own));
    }

    #[test]
    fn a_half_clear_column_mixes_with_what_is_under_it() {
        let f = Film::new(&[
            (50, vec![[0, 0, 255, 128]; 2]),
            (50, vec![[0, 0, 255, 128]; 2]),
        ])
        .unwrap();
        let c = f.rgb(0.5, 0, [255, 0, 0]);
        assert!(c[0].abs_diff(127) < 3 && c[2].abs_diff(128) < 3, "{c:?}");
    }

    #[test]
    fn one_frame_or_none_is_not_a_film_and_a_long_one_is_thinned() {
        assert!(Film::new(&[]).is_none());
        assert!(Film::new(&[(100, vec![WHITE])]).is_none());
        assert!(
            Film::new(&[(100, vec![WHITE]), (100, vec![])]).is_none(),
            "an empty frame is no frame"
        );
        let many: Vec<(u32, Vec<Col>)> =
            (0..500).map(|i| (20, vec![[i as u8, 0, 0, 255]])).collect();
        let f = Film::new(&many).unwrap();
        assert!(f.frames.len() <= MAX_FRAMES);
        assert_eq!(f.len_ms(), 10_000, "thinned, but the loop keeps its length");
        // a loop of minutes is no paint
        assert!(Film::new(&[(20_000, vec![WHITE]), (20_000, vec![WHITE])]).is_none());
        // a zero delay lasts a moment, never forever
        assert_eq!(
            Film::new(&[(0, vec![WHITE]), (0, vec![WHITE])])
                .unwrap()
                .len_ms(),
            200
        );
    }
}
