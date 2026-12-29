//! the colours behind a name: a heatsync paint's scene backdrop (the extension's `scene-spec.js` plates,
//! the desktop app's `scene_cat.rs`) reduced to the one flat colour a terminal cell can hold.
//!
//! a backdrop is a tint (one picked colour) run through a ladder of lightness steps: the sky, brightest at
//! the horizon and darkest overhead, with silhouettes and clouds on top. a terminal row is one cell tall, so
//! the pictures are dropped and the ladder is averaged into one colour, kept dark enough for any name to
//! read on it. the ladders below are the sky gradient of each backdrop, step for step.

/// the zenith a lit horizon fades into (the ext's `NIGHT`): night blue, whatever the tint.
const NIGHT: f32 = 245.0;
/// the plate stays under this lightness (hsl): the ext keeps every plate mid-to-dark under a dark text rim,
/// and a terminal has no rim, so a bright sky is pulled down until a coloured name still reads on it.
const MAX_LIGHT: f32 = 0.2;

/// each backdrop's default tint list (the ext's `legacy`): `[0]` is a fresh pick, and a saved retired
/// `variant: n` reads through the list.
pub fn backdrop_tints(id: &str) -> Option<[u32; 3]> {
    Some(match id {
        "dawn" => [0xff8700, 0xff5f87, 0xffd700],
        "graveyard" => [0x808080, 0xd70000, 0x5f87ff],
        "abyss" => [0x00d7ff, 0x00ffd7, 0x875fff],
        "nightfall" => [0x00ff87, 0xff40af, 0x87d7ff],
        "terminal" => [0x00ff5f, 0xffb000, 0xc0c0c0],
        "furnace" => [0xff3700, 0x00afff, 0xaf5fff],
        "ocean" => [0xff8700, 0x5f87ff, 0x00d7ff],
        "skyline" => [0xff40af, 0xff8700, 0xff87af],
        "orbit" => [0xff5f00, 0xaf5fff, 0x00d7ff],
        "synth" => [0xff40af, 0x00e5ff, 0xffd700],
        "glacier" => [0x5f87af, 0xaf5f87, 0x00afd7],
        "sakura" => [0xffafd7, 0xff87af, 0xaf5fff],
        "volcano" => [0xff5f00, 0xffd700, 0xaf5fff],
        "alpine" => [0xffaf5f, 0x87d7ff, 0xff5f87],
        "swamp" => [0x87ff5f, 0x5fd7ff, 0xffff5f],
        "castle" => [0x5f87ff, 0xd70000, 0xffaf87],
        "moon" => [0x5fafff, 0x87d7ff, 0xffd7af],
        "circuit" => [0x00ff5f, 0x00afff, 0xffb000],
        "eclipse" => [0xffd7af, 0xff5f5f, 0xaf87ff],
        "arcade" => [0xff40af, 0x00e5ff, 0xffd700],
        "bamboo" => [0x5faf5f, 0x5f87af, 0xd7af87],
        "giza" => [0xff8700, 0x5f87ff, 0xd7af5f],
        _ => return None,
    })
}

/// each weather's default tint list.
pub fn weather_tints(id: &str) -> Option<[u32; 3]> {
    Some(match id {
        "rain" | "storm" => [0x9db4c9, 0xd70000, 0x87ff00],
        "snow" => [0xffffff, 0x9e9e9e, 0xffd75f],
        "fog" => [0xffaf87, 0xc0c8d0, 0x87ff5f],
        "embers" => [0xff8700, 0x00d7ff, 0xff40af],
        "glyphs" => [0x00ff87, 0xffb000, 0x00e5ff],
        "petals" => [0xffafd7, 0xffffff, 0xffd75f],
        "bubbles" => [0xffffff, 0x87ffd7, 0xd7afff],
        "fireflies" => [0xd7ff5f, 0xffd75f, 0x87ffff],
        "leaves" => [0xff8700, 0xd70000, 0x87ff5f],
        "sparks" => [0xffffff, 0xffd75f, 0x87d7ff],
        "dust" => [0xd7af87, 0x9e9e9e, 0xffd75f],
        "confetti" => [0xff5f87, 0xffffff, 0xff8700],
        "meteors" => [0xffffff, 0xffd75f, 0x87ffff],
        "hearts" => [0xff5fd7, 0xff0000, 0xffffff],
        _ => return None,
    })
}

/// the tint as the ext's `tintKit` holds it: hue and saturation are the pick's, lightness is the ladder's.
struct Kit {
    h: f32,
    s: f32,
}

impl Kit {
    fn of(rgb: [u8; 3]) -> Kit {
        let (h, s, _) = to_hsl(rgb);
        Kit { h, s }
    }

    /// `k(l, sat, hue)`: lightness `l`, saturation scaled by `sat`, hue turned by `hue` degrees.
    fn k(&self, l: f32, sat: f32, hue: f32) -> [u8; 3] {
        from_hsl((self.h + hue + 360.0) % 360.0, self.s * sat, l)
    }

    /// `k.to(l, sat, target, amount)`: the hue pulled toward `target` along the shorter arc.
    fn to(&self, l: f32, sat: f32, target: f32, amount: f32) -> [u8; 3] {
        let delta = ((target - self.h + 540.0) % 360.0) - 180.0;
        from_hsl((self.h + delta * amount + 360.0) % 360.0, self.s * sat, l)
    }
}

/// the one colour a name's plate is: the mean of the backdrop's sky ladder, held under [`MAX_LIGHT`].
/// `None` for a backdrop this build has no ladder for.
pub fn plate(id: &str, tint: [u8; 3]) -> Option<[u8; 3]> {
    let t = Kit::of(tint);
    let k = |l: f32, s: f32| t.k(l, s, 0.0);
    let n = |l: f32, s: f32, target: f32, a: f32| t.to(l, s, target, a);
    let ladder: Vec<[u8; 3]> = match id {
        "dawn" => vec![
            k(0.5, 1.0),
            k(0.35, 1.0),
            n(0.33, 0.35, NIGHT, 0.55),
            n(0.26, 0.3, NIGHT, 0.9),
            n(0.19, 0.3, NIGHT, 1.0),
        ],
        "graveyard" => vec![k(0.2, 0.35), k(0.15, 0.35), k(0.09, 0.35), k(0.06, 0.35)],
        "abyss" => vec![k(0.15, 1.0), k(0.09, 1.0), k(0.04, 1.0)],
        "nightfall" => vec![
            n(0.06, 0.4, 240.0, 0.75),
            n(0.12, 0.4, 240.0, 0.75),
            n(0.07, 0.4, 240.0, 0.75),
        ],
        "terminal" => vec![k(0.05, 0.55), k(0.02, 0.55)],
        "furnace" => vec![k(0.05, 1.0), k(0.03, 0.75), [5, 5, 5]],
        "ocean" => vec![
            k(0.5, 1.0),
            n(0.49, 0.55, NIGHT, 0.25),
            n(0.3, 0.4, NIGHT, 0.7),
            n(0.19, 0.35, NIGHT, 1.0),
        ],
        "skyline" => vec![k(0.19, 0.65), k(0.11, 0.65), k(0.05, 0.6)],
        "orbit" => vec![k(0.06, 0.4), k(0.03, 0.4)],
        "synth" => vec![t.k(0.11, 0.7, 0.0), [0, 0, 0]],
        "glacier" => vec![k(0.48, 0.3), k(0.27, 0.37), k(0.12, 0.4)],
        "sakura" => vec![
            k(0.84, 1.0),
            k(0.64, 0.6),
            n(0.33, 0.35, 250.0, 0.6),
            n(0.19, 0.37, 250.0, 1.0),
        ],
        "volcano" => vec![
            t.k(0.19, 1.0, -15.0),
            t.k(0.09, 0.8, -15.0),
            t.k(0.04, 0.6, -15.0),
            t.k(0.02, 0.45, -15.0),
        ],
        "alpine" => vec![
            k(0.69, 1.0),
            n(0.61, 0.6, NIGHT, 0.2),
            n(0.45, 0.2, NIGHT, 0.9),
            n(0.17, 0.35, NIGHT, 1.0),
        ],
        "swamp" => vec![k(0.27, 0.4), k(0.14, 0.35), k(0.07, 0.3), k(0.03, 0.25)],
        "castle" => vec![k(0.27, 0.4), k(0.18, 0.42), k(0.1, 0.44), k(0.05, 0.43)],
        "moon" => vec![k(0.04, 0.3), k(0.02, 0.3)],
        "circuit" => vec![k(0.06, 0.65), k(0.04, 0.7)],
        "eclipse" => vec![k(0.02, 0.45), [0, 0, 0]],
        "arcade" => vec![k(0.07, 0.75), k(0.18, 0.68)],
        "bamboo" => vec![k(0.45, 0.2), k(0.3, 0.25), k(0.15, 0.27), k(0.07, 0.3)],
        "giza" => vec![
            k(0.5, 1.0),
            n(0.46, 0.5, NIGHT, 0.2),
            n(0.28, 0.35, NIGHT, 0.65),
            n(0.19, 0.35, NIGHT, 1.0),
        ],
        _ => return None,
    };
    let cnt = ladder.len() as f32;
    let mut sum = [0f32; 3];
    for c in &ladder {
        for (s, v) in sum.iter_mut().zip(c) {
            *s += *v as f32;
        }
    }
    let mean = [
        (sum[0] / cnt).round() as u8,
        (sum[1] / cnt).round() as u8,
        (sum[2] / cnt).round() as u8,
    ];
    let (h, s, l) = to_hsl(mean);
    Some(if l > MAX_LIGHT {
        from_hsl(h, s, MAX_LIGHT)
    } else {
        mean
    })
}

fn to_hsl([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let l = (max + min) / 2.0;
    if d <= f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d + 6.0) % 6.0
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> [u8; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let f = |n: f32| {
        let kk = (n + h / 30.0) % 12.0;
        let c = l - s * l.min(1.0 - l) * (-1.0f32).max((kk - 3.0).min(9.0 - kk).min(1.0));
        (c * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [f(0.0), f(8.0), f(4.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grey_graveyard_is_a_dark_grey_plate() {
        let p = plate("graveyard", [0x80, 0x80, 0x80]).unwrap();
        assert!(
            p[0] == p[1] && p[1] == p[2],
            "a grey tint stays grey: {p:?}"
        );
        assert!((0x14..=0x2a).contains(&p[0]), "dark, not black: {p:?}");
    }

    #[test]
    fn every_backdrop_has_a_dark_plate_for_every_default_tint() {
        for id in [
            "dawn",
            "graveyard",
            "abyss",
            "nightfall",
            "terminal",
            "furnace",
            "ocean",
            "skyline",
            "orbit",
            "synth",
            "glacier",
            "sakura",
            "volcano",
            "alpine",
            "swamp",
            "castle",
            "moon",
            "circuit",
            "eclipse",
            "arcade",
            "bamboo",
            "giza",
        ] {
            for t in backdrop_tints(id).unwrap() {
                let p = plate(id, [(t >> 16) as u8, (t >> 8) as u8, t as u8]).unwrap();
                let (_, _, l) = to_hsl(p);
                assert!(
                    l <= MAX_LIGHT + 0.01,
                    "{id} {t:06x}: {p:?} is too bright to wear a name"
                );
            }
        }
        assert!(plate("nope", [1, 2, 3]).is_none());
        assert!(backdrop_tints("nope").is_none());
    }

    #[test]
    fn the_plate_keeps_the_tints_hue() {
        let red = plate("volcano", [0xff, 0x5f, 0x00]).unwrap();
        assert!(red[0] > red[2], "an orange volcano is warm: {red:?}");
        let blue = plate("abyss", [0x00, 0xd7, 0xff]).unwrap();
        assert!(blue[2] > blue[0], "a cyan abyss is cool: {blue:?}");
    }

    #[test]
    fn hsl_round_trips() {
        for c in [
            [255, 176, 0],
            [0, 128, 255],
            [90, 90, 90],
            [0, 0, 0],
            [255, 255, 255],
        ] {
            let (h, s, l) = to_hsl(c);
            let b = from_hsl(h, s, l);
            for (x, y) in c.iter().zip(b) {
                assert!((*x as i32 - y as i32).abs() <= 1, "{c:?} -> {b:?}");
            }
        }
    }
}
