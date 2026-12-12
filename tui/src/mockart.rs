//! the demo's emote art: ten small pictures drawn here from circles, boxes and lines on a 32x32 grid,
//! then doubled to 64x64 with hard edges. nothing is loaded from a file or the network, and none of it
//! copies an existing emote. three of them move (`hsFire`, `hsWave`, `hsParty`).

use image::{Rgba, RgbaImage};

const N: usize = 32;
type Ink = [u8; 3];

const LINE: Ink = [43, 29, 58];
const FACE: Ink = [255, 208, 64];
const FACE_SHADE: Ink = [232, 160, 40];
const WHITE: Ink = [255, 255, 255];
const PINK: Ink = [255, 140, 160];
const RED: Ink = [226, 53, 69];
const ORANGE: Ink = [255, 140, 30];
const BLUE: Ink = [80, 170, 255];
const PURPLE: Ink = [130, 80, 215];
const TEAL: Ink = [40, 170, 170];
const GREEN: Ink = [90, 200, 120];
const SKIN: Ink = [240, 190, 140];
const SKIN_SHADE: Ink = [205, 150, 100];

/// the names this module draws, with how long each frame of a moving one shows (0 = still).
pub(crate) const ART: [(&str, u32); 10] = [
    ("hsSmile", 0),
    ("hsLol", 0),
    ("hsHeart", 0),
    ("hsFire", 110),
    ("hsWave", 160),
    ("hsYes", 0),
    ("hsCat", 0),
    ("hsGG", 0),
    ("hsCry", 0),
    ("hsParty", 140),
];

// ---- shapes: each answers "is this point inside?" -------------------------------------------------

fn disc(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

fn ell(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> bool {
    ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0
}

/// a box with rounded corners.
fn rbox(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let (qx, qy) = (x.clamp(x0 + r, x1 - r), y.clamp(y0 + r, y1 - r));
    (x - qx).powi(2) + (y - qy).powi(2) <= r * r
}

/// a line of thickness `t` with round ends.
fn seg(x: f32, y: f32, a: (f32, f32), b: (f32, f32), t: f32) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let k = (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0);
    disc(x, y, a.0 + k * dx, a.1 + k * dy, t / 2.0)
}

fn tri(x: f32, y: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let s = |p: (f32, f32), q: (f32, f32)| (x - q.0) * (p.1 - q.1) - (p.0 - q.0) * (y - q.1);
    let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
    !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
}

/// a ring or arc piece: the points between two radii of a centre.
fn ring(x: f32, y: f32, c: (f32, f32), r0: f32, r1: f32) -> bool {
    let d = ((x - c.0).powi(2) + (y - c.1).powi(2)).sqrt();
    d >= r0 && d <= r1
}

// ---- the canvas --------------------------------------------------------------------------------

struct Canvas {
    px: [[Option<Ink>; N]; N],
    /// turn everything drawn from here on about (centre x, centre y, radians)
    turn: (f32, f32, f32),
}

impl Canvas {
    fn new() -> Canvas {
        Canvas {
            px: [[None; N]; N],
            turn: (0.0, 0.0, 0.0),
        }
    }

    fn fill(&mut self, ink: Ink, inside: impl Fn(f32, f32) -> bool) {
        let (cx, cy, a) = self.turn;
        let (s, c) = (-a).sin_cos();
        for y in 0..N {
            for x in 0..N {
                let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if inside(cx + px * c - py * s, cy + px * s + py * c) {
                    self.px[y][x] = Some(ink);
                }
            }
        }
    }

    /// a one-pixel dark edge round everything drawn so far.
    fn outline(&mut self) {
        let was = self.px;
        for y in 0..N {
            for x in 0..N {
                if was[y][x].is_some() {
                    continue;
                }
                let near = |dx: i32, dy: i32| {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    (0..N as i32).contains(&nx)
                        && (0..N as i32).contains(&ny)
                        && was[ny as usize][nx as usize].is_some()
                };
                if near(1, 0) || near(-1, 0) || near(0, 1) || near(0, -1) {
                    self.px[y][x] = Some(LINE);
                }
            }
        }
    }

    /// doubled, hard edged, transparent where nothing was drawn.
    fn image(&self) -> RgbaImage {
        RgbaImage::from_fn(N as u32 * 2, N as u32 * 2, |x, y| {
            match self.px[(y / 2) as usize][(x / 2) as usize] {
                Some(c) => Rgba([c[0], c[1], c[2], 255]),
                None => Rgba([0, 0, 0, 0]),
            }
        })
    }
}

/// the round yellow face every face emote starts from.
fn face(c: &mut Canvas, cx: f32, cy: f32, r: f32) {
    c.fill(FACE, |x, y| disc(x, y, cx, cy, r));
    c.fill(FACE_SHADE, |x, y| {
        disc(x, y, cx, cy, r) && !disc(x, y, cx - 1.6, cy - 2.2, r - 0.6)
    });
}

// ---- the ten ---------------------------------------------------------------------------------

fn smile() -> Canvas {
    let mut c = Canvas::new();
    face(&mut c, 16.0, 16.0, 13.0);
    c.fill(PINK, |x, y| {
        disc(x, y, 7.5, 19.5, 2.2) || disc(x, y, 24.5, 19.5, 2.2)
    });
    c.fill(LINE, |x, y| {
        ell(x, y, 11.5, 13.0, 1.8, 3.0) || ell(x, y, 20.5, 13.0, 1.8, 3.0)
    });
    c.fill(WHITE, |x, y| {
        disc(x, y, 12.0, 11.8, 0.9) || disc(x, y, 21.0, 11.8, 0.9)
    });
    c.fill(LINE, |x, y| y > 18.5 && ring(x, y, (16.0, 16.5), 8.0, 9.8));
    c.outline();
    c
}

fn lol() -> Canvas {
    let mut c = Canvas::new();
    face(&mut c, 16.0, 16.0, 13.0);
    c.fill(LINE, |x, y| {
        seg(x, y, (8.0, 10.0), (13.0, 12.5), 2.0)
            || seg(x, y, (13.0, 12.5), (8.0, 15.0), 2.0)
            || seg(x, y, (24.0, 10.0), (19.0, 12.5), 2.0)
            || seg(x, y, (19.0, 12.5), (24.0, 15.0), 2.0)
    });
    c.fill(LINE, |x, y| y >= 18.0 && disc(x, y, 16.0, 18.0, 7.8));
    c.fill(PINK, |x, y| {
        y >= 22.6 && disc(x, y, 16.0, 18.0, 7.8) && disc(x, y, 16.0, 26.0, 4.2)
    });
    c.fill(BLUE, |x, y| {
        ell(x, y, 4.8, 17.0, 1.6, 2.6) || ell(x, y, 27.2, 17.0, 1.6, 2.6)
    });
    c.outline();
    c
}

fn heart() -> Canvas {
    let mut c = Canvas::new();
    let inside = |x: f32, y: f32| {
        let (u, v) = ((x - 16.0) / 12.5, -(y - 15.0) / 12.5);
        (u * u + v * v - 1.0).powi(3) - u * u * v.powi(3) <= 0.0
    };
    c.fill(RED, inside);
    c.fill([170, 25, 55], |x, y| inside(x, y) && x + y > 38.0);
    c.fill(PINK, |x, y| {
        ell(x, y, 9.5, 10.5, 2.0, 3.2) || disc(x, y, 12.5, 7.8, 1.2)
    });
    c.outline();
    c
}

fn fire(f: usize) -> Canvas {
    let mut c = Canvas::new();
    let sway = [-2.5, 0.5, 3.0][f % 3];
    let tip = [2.0, 4.5, 2.5][f % 3];
    c.fill([235, 70, 35], |x, y| {
        disc(x, y, 16.0, 21.0, 9.5) || tri(x, y, (6.5, 19.5), (25.5, 19.5), (16.0 + sway, tip))
    });
    // a flick off the side that changes every frame
    let flick = [(7.0, 12.0), (25.0, 10.0), (6.0, 9.0)][f % 3];
    c.fill([235, 70, 35], |x, y| {
        tri(x, y, (8.0, 19.0), (14.0, 15.0), flick)
            || tri(x, y, (24.0, 19.0), (18.0, 15.0), (25.0, 12.0 + sway))
    });
    c.fill(ORANGE, |x, y| {
        disc(x, y, 16.0, 23.0, 6.8)
            || tri(
                x,
                y,
                (9.2, 22.0),
                (22.8, 22.0),
                (16.0 + sway * 0.7, tip + 7.5),
            )
    });
    c.fill([255, 228, 90], |x, y| {
        disc(x, y, 16.0, 25.0, 4.0)
            || tri(x, y, (12.0, 24.5), (20.0, 24.5), (16.0 + sway * 0.4, 16.5))
    });
    c.outline();
    c
}

fn wave(f: usize) -> Canvas {
    let mut c = Canvas::new();
    c.turn = (16.0, 29.0, [-0.28, 0.0, 0.28, 0.0][f % 4]);
    let tops = [8.0, 3.5, 4.5, 7.5];
    c.fill(SKIN, |x, y| {
        rbox(x, y, 10.0, 14.0, 22.0, 28.0, 3.5)
            || (0..4).any(|i| {
                let x0 = 10.0 + i as f32 * 3.0;
                rbox(x, y, x0, tops[i], x0 + 2.8, 18.0, 1.4)
            })
            || seg(x, y, (10.5, 22.5), (6.0, 16.5), 4.6)
    });
    c.fill(SKIN_SHADE, |x, y| {
        (1..4).any(|i| {
            let xl = 10.0 + i as f32 * 3.0;
            x >= xl - 0.2 && x <= xl + 0.2 && y > tops[i].max(tops[i - 1]) + 2.0 && y < 16.0
        })
    });
    c.fill(PURPLE, |x, y| rbox(x, y, 9.0, 26.0, 23.0, 31.5, 1.0));
    c.outline();
    c
}

fn yes() -> Canvas {
    let mut c = Canvas::new();
    c.fill(SKIN, |x, y| {
        rbox(x, y, 10.0, 15.0, 25.0, 28.0, 3.5) || rbox(x, y, 10.5, 3.5, 17.0, 18.0, 3.0)
    });
    c.fill(SKIN_SHADE, |x, y| {
        (16.0..=24.5).contains(&x) && [19.4, 22.8, 26.0].iter().any(|ly| (y - ly).abs() < 0.3)
    });
    c.fill(TEAL, |x, y| rbox(x, y, 4.0, 14.0, 9.5, 29.0, 1.0));
    c.outline();
    c
}

fn cat() -> Canvas {
    let mut c = Canvas::new();
    c.fill(ORANGE, |x, y| {
        ell(x, y, 16.0, 18.0, 12.5, 10.5)
            || tri(x, y, (4.5, 15.0), (5.0, 3.0), (13.0, 9.5))
            || tri(x, y, (27.5, 15.0), (27.0, 3.0), (19.0, 9.5))
    });
    c.fill(PINK, |x, y| {
        tri(x, y, (7.0, 11.0), (7.4, 6.2), (10.8, 9.2))
            || tri(x, y, (25.0, 11.0), (24.6, 6.2), (21.2, 9.2))
    });
    c.fill([190, 90, 20], |x, y| {
        seg(x, y, (16.0, 8.0), (16.0, 12.0), 1.6)
            || seg(x, y, (12.5, 9.0), (13.5, 12.0), 1.6)
            || seg(x, y, (19.5, 9.0), (18.5, 12.0), 1.6)
    });
    c.fill([255, 228, 195], |x, y| ell(x, y, 16.0, 23.0, 5.2, 3.6));
    c.fill(LINE, |x, y| {
        ell(x, y, 10.0, 17.0, 1.8, 2.6) || ell(x, y, 22.0, 17.0, 1.8, 2.6)
    });
    c.fill(WHITE, |x, y| {
        disc(x, y, 10.5, 16.0, 0.8) || disc(x, y, 22.5, 16.0, 0.8)
    });
    c.fill(PINK, |x, y| {
        tri(x, y, (14.2, 20.6), (17.8, 20.6), (16.0, 22.8))
    });
    c.fill(LINE, |x, y| {
        seg(x, y, (16.0, 22.8), (16.0, 24.4), 0.9)
            || seg(x, y, (16.0, 24.4), (13.6, 25.6), 0.9)
            || seg(x, y, (16.0, 24.4), (18.4, 25.6), 0.9)
    });
    c.outline();
    c.fill(WHITE, |x, y| {
        seg(x, y, (0.8, 20.0), (7.5, 21.0), 0.9)
            || seg(x, y, (0.8, 24.0), (7.5, 23.0), 0.9)
            || seg(x, y, (31.2, 20.0), (24.5, 21.0), 0.9)
            || seg(x, y, (31.2, 24.0), (24.5, 23.0), 0.9)
    });
    c
}

/// a five by seven capital g, drawn two pixels to a dot.
const G: [&str; 7] = [
    ".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".###.",
];

fn gg() -> Canvas {
    let mut c = Canvas::new();
    c.fill(PURPLE, |x, y| rbox(x, y, 2.0, 5.0, 30.0, 27.0, 5.0));
    c.fill([160, 120, 240], |x, y| {
        rbox(x, y, 3.5, 6.0, 28.5, 10.0, 2.0) && y < 9.0
    });
    c.outline();
    for ox in [5.0, 17.0] {
        c.fill([255, 224, 90], |x, y| {
            let (gx, gy) = ((x - ox) / 2.0, (y - 9.0) / 2.0);
            gx >= 0.0
                && gy >= 0.0
                && (gx as usize) < 5
                && (gy as usize) < 7
                && G[gy as usize].as_bytes()[gx as usize] == b'#'
        });
    }
    c
}

fn cry() -> Canvas {
    let mut c = Canvas::new();
    face(&mut c, 16.0, 16.0, 13.0);
    c.fill(BLUE, |x, y| {
        seg(x, y, (9.5, 16.5), (8.5, 25.0), 2.6) || seg(x, y, (22.5, 16.5), (23.5, 25.0), 2.6)
    });
    c.fill(LINE, |x, y| {
        ell(x, y, 11.0, 14.0, 2.4, 3.0)
            || ell(x, y, 21.0, 14.0, 2.4, 3.0)
            || seg(x, y, (7.5, 9.5), (13.5, 7.2), 1.6)
            || seg(x, y, (24.5, 9.5), (18.5, 7.2), 1.6)
            || (y < 25.6 && ring(x, y, (16.0, 27.0), 4.6, 6.4))
    });
    c.fill(WHITE, |x, y| {
        disc(x, y, 11.6, 12.8, 1.0) || disc(x, y, 21.6, 12.8, 1.0)
    });
    c.fill(BLUE, |x, y| {
        ell(x, y, 11.0, 15.8, 1.8, 1.0) || ell(x, y, 21.0, 15.8, 1.8, 1.0)
    });
    c.outline();
    c
}

fn party(f: usize) -> Canvas {
    let mut c = Canvas::new();
    face(&mut c, 16.0, 19.5, 11.5);
    c.fill(LINE, |x, y| {
        (y < 19.5 && (ring(x, y, (11.5, 19.5), 1.8, 3.4) || ring(x, y, (20.5, 19.5), 1.8, 3.4)))
            || (y >= 22.4 && disc(x, y, 16.0, 22.4, 4.4))
    });
    c.fill(PURPLE, |x, y| {
        tri(x, y, (8.5, 12.5), (23.5, 12.5), (16.0, 0.5))
    });
    c.fill(PINK, |x, y| {
        tri(x, y, (8.5, 12.5), (23.5, 12.5), (16.0, 0.5)) && (((y * 0.9) as i32) % 4 == 1)
    });
    c.fill([255, 228, 90], |x, y| disc(x, y, 16.0, 1.8, 1.7));
    c.outline();
    let bits = [
        (3.0, 4.0, RED),
        (27.0, 6.0, GREEN),
        (5.0, 14.0, BLUE),
        (28.0, 16.0, [255, 228, 90]),
        (2.5, 24.0, GREEN),
        (28.5, 26.0, PINK),
        (24.0, 2.0, BLUE),
    ];
    for (i, (x0, y0, ink)) in bits.into_iter().enumerate() {
        // each bit drops three rows a frame and comes round again
        let y1 = (y0 + (f as f32) * 3.0 + i as f32) % 30.0;
        c.fill(ink, |x, y| {
            x >= x0 && x < x0 + 2.0 && y >= y1 && y < y1 + 2.0
        });
    }
    c
}

/// the frames of a demo emote by name, doubled to 64x64, with the pause between them in ms (0 for a
/// still); None for any other name.
pub(crate) fn art(name: &str) -> Option<(Vec<RgbaImage>, u32)> {
    let ms = ART.iter().find(|(n, _)| *n == name)?.1;
    let canvases: Vec<Canvas> = match name {
        "hsSmile" => vec![smile()],
        "hsLol" => vec![lol()],
        "hsHeart" => vec![heart()],
        "hsFire" => (0..3).map(fire).collect(),
        "hsWave" => (0..4).map(wave).collect(),
        "hsYes" => vec![yes()],
        "hsCat" => vec![cat()],
        "hsGG" => vec![gg()],
        "hsCry" => vec![cry()],
        _ => (0..3).map(party).collect(),
    };
    Some((canvases.iter().map(Canvas::image).collect(), ms))
}
