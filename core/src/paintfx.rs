//! what moves on a heatsync name paint, and the scene behind it, as a terminal can hold them. pure data and
//! time in, one colour per character out: no clock, no io (the caller names the instant, in unix
//! milliseconds, so every name on screen shows the same frame, as the extension phase-locks its animations).
//!
//! a cell has one colour and its letter cannot move, so what survives is colour in time: the gradient
//! sliding along the name, a hue turn, a breath, a glint, sparkle, a letter-by-letter ripple; and, in the
//! cell behind the letter, the scene's backdrop as one flat plate and its weather as cells that twinkle.
//! what moves the letters themselves (swing, wave, spin, hop, float, glow, shadows) has no cell to move in
//! and is left out (`of_effects` names the ones read).

use serde_json::Value;

use crate::scenepal;

const MIN_SPEED: f32 = 0.25;
const MAX_SPEED: f32 = 3.0;
/// the ext floors the period of anything that changes brightness at one second (the flashing guard).
const MIN_LUMINANCE_SECS: f32 = 1.0;
/// seconds one tile of a gradient takes to slide by one name width at speed 1 (the ext's `FILL_FLOW_NAME_PERIOD`).
const FLOW_NAME_SECS: f32 = 2.5;
/// and for a tile measured in pixels (`FILL_FLOW_PX_PERIOD`).
const FLOW_PX_SECS: f32 = 2.4;
/// one turn of a conic sweep.
const SPIN_SECS: f32 = 6.0;
const HUE_SECS: f32 = 8.0;
const BREATHE_SECS: f32 = 2.4;
/// the glint's tile is this many names wide, so its streak crosses a name once per pass.
const GLINT_TILE: f32 = 2.5;
const GLITCH_PINK: [u8; 3] = [0xff, 0x40, 0xaf];
/// at most this many moves a paint carries (the ext allows three layers; the fill's own count too).
const MAX_MOVES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// the gradient slides along the name: one tile in `secs`. `bounce` goes there and back.
    Flow { secs: f32, back: bool, bounce: bool },
    /// the whole name turns round the colour wheel.
    Hue { secs: f32 },
    /// the whole name breathes dimmer and back, `depth` deep (0.1..0.9 of its brightness).
    Breathe { secs: f32, depth: f32 },
    /// a bright streak crosses the name.
    Glint { secs: f32 },
    /// a few letters flash.
    Sparkle { secs: f32 },
    /// each letter turns the colour wheel a step after the one before.
    Ripple { secs: f32 },
    /// the name fails like a bulb.
    Flicker { secs: f32 },
    /// the name's light breathes brighter (a terminal has no glow to breathe: the letters do).
    Neon { secs: f32 },
    /// the letters come in one by one, then go out.
    Type { secs: f32 },
    /// a few letters jump to the glow's colour for a moment.
    Glitch { secs: f32, rgb: [u8; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub rgb: [u8; 3],
    /// of every hundred cells, this many are lit at once.
    pub chance: u8,
    /// how many times a second the lit cells change place.
    pub rate: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// the backdrop as one flat colour behind the name.
    pub plate: Option<[u8; 3]>,
    pub weather: Option<Weather>,
}

/// what one character of a painted name is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub fg: [u8; 3],
    /// the cell behind the letter: the scene's plate, a lit weather cell; `None` leaves the row as it is.
    pub bg: Option<[u8; 3]>,
}

fn speed(v: Option<&Value>) -> f32 {
    v.and_then(|v| v.get("speed"))
        .and_then(Value::as_f64)
        .filter(|s| s.is_finite())
        .map_or(1.0, |s| (s as f32).clamp(MIN_SPEED, MAX_SPEED))
}

fn lum(secs: f32) -> f32 {
    secs.max(MIN_LUMINANCE_SECS)
}

fn hex(v: &str) -> Option<[u8; 3]> {
    let h = v.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

/// the moves and the scene a heatsync paint spec carries.
pub fn read(spec: &Value) -> (Vec<Move>, Option<Scene>) {
    let mut moves = Vec::new();
    let glow = spec
        .get("glow")
        .and_then(|g| g.get("color"))
        .and_then(Value::as_str)
        .and_then(hex)
        .unwrap_or(GLITCH_PINK);
    match spec.get("fill").filter(|f| f.is_object()) {
        Some(fill) => of_fill(fill, &mut moves),
        None => of_effects(spec.get("effects"), glow, true, &mut moves),
    }
    // the letters' own effects ride on either; a paint-slot one is the fill's own (already read above)
    of_effects(spec.get("effects"), glow, false, &mut moves);
    moves.truncate(MAX_MOVES);
    (moves, spec.get("scene").and_then(scene))
}

fn of_fill(fill: &Value, out: &mut Vec<Move>) {
    let layers: Vec<&Value> = fill
        .get("layers")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter(|l| {
                    l.get("legacy") != Some(&Value::Bool(true))
                        && l.get("kind") != Some(&Value::from("image"))
                })
                .collect()
        })
        .unwrap_or_default();
    for (at, l) in layers.iter().enumerate() {
        let Some(m) = l.get("motion").filter(|m| m.is_object()) else {
            continue;
        };
        let sp = speed(Some(m));
        let secs = match m.get("type").and_then(Value::as_str) {
            Some("spin") => SPIN_SECS / sp,
            Some("flow") => {
                let tile = l.get("tile");
                let size = tile
                    .and_then(|t| t.get("size"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0) as f32;
                match tile.and_then(|t| t.get("unit")).and_then(Value::as_str) {
                    Some("px") => FLOW_PX_SECS / sp,
                    _ => FLOW_NAME_SECS * size.clamp(0.25, 8.0) / sp,
                }
            }
            _ => continue,
        };
        let back = m.get("reverse") == Some(&Value::Bool(true));
        let bounce = m.get("loop").and_then(Value::as_str) == Some("bounce");
        // the layer the name's colours come from slides; a white streak above it is a glint
        if at == 0 {
            out.push(Move::Flow { secs, back, bounce });
        } else if white(l) {
            out.push(Move::Glint {
                secs: secs.max(1.0),
            });
        }
    }
    if let Some(h) = fill.get("hue").filter(|h| h.is_object()) {
        out.push(Move::Hue {
            secs: lum(HUE_SECS / speed(Some(h))),
        });
    }
    if let Some(b) = fill.get("breathe").filter(|b| b.is_object()) {
        let depth = b
            .get("depth")
            .and_then(Value::as_f64)
            .map_or(0.5, |d| (d as f32).clamp(0.1, 0.9));
        out.push(Move::Breathe {
            secs: lum(BREATHE_SECS / speed(Some(b))),
            depth,
        });
    }
}

/// a layer whose stops are all white (any alpha): the shine a glint puts over a fill.
fn white(layer: &Value) -> bool {
    let stops = layer.get("stops").and_then(Value::as_array);
    stops.is_some_and(|s| {
        !s.is_empty()
            && s.iter().all(|s| {
                s.get("color").and_then(Value::as_str).and_then(hex) == Some([255, 255, 255])
            })
    })
}

/// the effects list: `paint_slot` reads the ones that own the fill (a spec with no `fill` block), the rest
/// are the letters' own and always read.
fn of_effects(list: Option<&Value>, glow: [u8; 3], paint_slot: bool, out: &mut Vec<Move>) {
    let Some(list) = list.and_then(Value::as_array) else {
        return;
    };
    for e in list.iter().take(8) {
        let Some(id) = e.get("id").and_then(Value::as_str) else {
            continue;
        };
        let sp = speed(Some(e));
        let mv = match (id, paint_slot) {
            ("pan", true) => {
                let scale = e
                    .get("scale")
                    .and_then(Value::as_f64)
                    .map_or(300.0, |s| s as f32 / 100.0);
                Some(Move::Flow {
                    secs: FLOW_NAME_SECS * scale.clamp(0.25, 8.0) / sp,
                    back: false,
                    bounce: e.get("loop").and_then(Value::as_str) == Some("bounce"),
                })
            }
            ("conic", true) => Some(Move::Flow {
                secs: SPIN_SECS / sp,
                back: false,
                bounce: false,
            }),
            ("hue", true) => Some(Move::Hue {
                secs: lum(HUE_SECS / sp),
            }),
            ("pulse", true) => Some(Move::Breathe {
                secs: lum(BREATHE_SECS / sp),
                depth: 0.88,
            }),
            ("glint", true) => Some(Move::Glint {
                secs: FLOW_NAME_SECS * GLINT_TILE / sp,
            }),
            ("stardust", true) => Some(Move::Sparkle { secs: 3.0 / sp }),
            ("ripple", false) => Some(Move::Ripple {
                secs: lum(2.4 / sp),
            }),
            ("flicker", false) => Some(Move::Flicker {
                secs: lum(3.0 / sp),
            }),
            ("neon", false) => Some(Move::Neon {
                secs: lum(2.6 / sp),
            }),
            ("type", false) => Some(Move::Type {
                secs: lum(4.0 / sp),
            }),
            ("glitch", false) => Some(Move::Glitch {
                secs: 2.8 / sp,
                rgb: glow,
            }),
            _ => None,
        };
        if let Some(m) = mv {
            if !out
                .iter()
                .any(|o| std::mem::discriminant(o) == std::mem::discriminant(&m))
            {
                out.push(m);
            }
        }
    }
}

fn tint(v: &Value, legacy: [u32; 3]) -> [u8; 3] {
    let n = v
        .get("tint")
        .and_then(Value::as_str)
        .and_then(hex)
        .map(|[r, g, b]| (r as u32) << 16 | (g as u32) << 8 | b as u32)
        .unwrap_or_else(|| {
            let i = v
                .get("variant")
                .and_then(Value::as_u64)
                .map_or(0, |i| i as usize);
            legacy[if i < 3 { i } else { 0 }]
        });
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}

fn scene(v: &Value) -> Option<Scene> {
    let plate = v.get("backdrop").filter(|b| b.is_object()).and_then(|b| {
        let id = b.get("id")?.as_str()?;
        scenepal::plate(id, tint(b, scenepal::backdrop_tints(id)?))
    });
    let weather = v.get("weather").filter(|w| w.is_object()).and_then(|w| {
        let id = w.get("id")?.as_str()?;
        let density = w
            .get("density")
            .and_then(Value::as_u64)
            .filter(|d| (1..=3).contains(d))
            .unwrap_or(2);
        Some(Weather {
            rgb: tint(w, scenepal::weather_tints(id)?),
            chance: [12, 20, 30][density as usize - 1],
            rate: 3.0 * speed(Some(w)),
        })
    });
    (plate.is_some() || weather.is_some()).then_some(Scene { plate, weather })
}

// ── sampling ────────────────────────────────────────────────────────────────

/// where in its cycle a move is at `ms`: 0..1, the same for every name (phase-locked to the clock).
pub fn phase(ms: u64, secs: f32) -> f32 {
    ((ms as f64 / 1000.0) / secs.max(0.05) as f64).fract() as f32
}

/// how far the gradient has slid, as a fraction of its tile (negative when reversed), if it slides.
pub fn slide(moves: &[Move], ms: u64) -> Option<f32> {
    moves.iter().find_map(|m| match *m {
        Move::Flow { secs, back, bounce } => {
            let p = phase(ms, secs);
            let p = if bounce {
                // there and back, eased
                let t = 1.0 - (2.0 * p - 1.0).abs();
                t * t * (3.0 - 2.0 * t)
            } else {
                p
            };
            Some(if back { -p } else { p })
        }
        _ => None,
    })
}

fn mix(a: [u8; 3], b: [u8; 3], f: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f.clamp(0.0, 1.0)).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// css `hue-rotate(deg)`.
fn hue_rotate([r, g, b]: [u8; 3], deg: f32) -> [u8; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let out = |a: f32, bb: f32, cc: f32| (a * r + bb * g + cc * b).round().clamp(0.0, 255.0) as u8;
    [
        out(
            0.213 + c * 0.787 - s * 0.213,
            0.715 - c * 0.715 - s * 0.715,
            0.072 - c * 0.072 + s * 0.928,
        ),
        out(
            0.213 - c * 0.213 + s * 0.143,
            0.715 + c * 0.285 + s * 0.140,
            0.072 - c * 0.072 - s * 0.283,
        ),
        out(
            0.213 - c * 0.213 - s * 0.787,
            0.715 - c * 0.715 + s * 0.715,
            0.072 + c * 0.928 + s * 0.072,
        ),
    ]
}

/// a cheap deterministic scatter: the same (cell, step) always lands the same.
fn scatter(a: u64, b: u64) -> u64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 29)
}

/// the colour moves of `moves` applied to letter `i` of `n`, over `under` (what shows through when it dims).
pub fn shade(
    mut rgb: [u8; 3],
    moves: &[Move],
    i: usize,
    n: usize,
    ms: u64,
    under: [u8; 3],
) -> [u8; 3] {
    let at = (i as f32 + 0.5) / n.max(1) as f32;
    for m in moves {
        match *m {
            Move::Flow { .. } => {}
            Move::Hue { secs } => rgb = hue_rotate(rgb, 360.0 * phase(ms, secs)),
            Move::Breathe { secs, depth } => {
                let o = 1.0 - depth * (0.5 - 0.5 * (std::f32::consts::TAU * phase(ms, secs)).cos());
                rgb = mix(under, rgb, o);
            }
            Move::Glint { secs } => {
                // a streak across a tile GLINT_TILE names wide, moving the way a slide does
                let u = (at / GLINT_TILE + phase(ms, secs)).rem_euclid(1.0);
                let a = 0.8 * (1.0 - (u - 0.5).abs() / 0.12).max(0.0);
                rgb = mix(rgb, [255, 255, 255], a);
            }
            Move::Sparkle { secs } => {
                let step = (ms as f64 / 1000.0 * 6.0 / (secs as f64 / 3.0)) as u64;
                if scatter(i as u64, step) % 100 < 14 {
                    rgb = mix(rgb, [255, 255, 255], 0.85);
                }
            }
            Move::Ripple { secs } => rgb = hue_rotate(rgb, 360.0 * (phase(ms, secs) + at * 0.6)),
            Move::Flicker { secs } => {
                let p = phase(ms, secs);
                let dip = (0.10..0.14).contains(&p)
                    || (0.19..0.21).contains(&p)
                    || (0.55..0.60).contains(&p);
                if dip {
                    rgb = mix(under, rgb, 0.3);
                }
            }
            Move::Neon { secs } => {
                let b = 0.5 - 0.5 * (std::f32::consts::TAU * phase(ms, secs)).cos();
                rgb = mix(rgb, [255, 255, 255], 0.3 * b);
            }
            Move::Type { secs } => {
                // the first half types the name in, the second half takes it out again; a letter not yet
                // typed stays a faint ghost, so the name is never gone
                let p = phase(ms, secs) * 2.0;
                let shown = if p < 1.0 { at <= p } else { at > p - 1.0 };
                if !shown {
                    rgb = mix(under, rgb, 0.25);
                }
            }
            Move::Glitch { secs, rgb: glitch } => {
                let p = phase(ms, secs);
                let burst = (0.30..0.34).contains(&p) || (0.62..0.65).contains(&p);
                let step = (ms / 80) as usize;
                if burst && (i + step).is_multiple_of(3) {
                    rgb = glitch;
                }
            }
        }
    }
    rgb
}

impl Scene {
    /// the cell behind letter `i` at `ms`: the plate, or a lit weather cell over it.
    pub fn bg(&self, i: usize, ms: u64) -> Option<[u8; 3]> {
        let lit = self.weather.filter(|w| {
            let step = (ms as f64 / 1000.0 * w.rate as f64) as u64;
            scatter(i as u64 + 1, step) % 100 < w.chance as u64
        });
        match (self.plate, lit) {
            (p, Some(w)) => Some(mix(p.unwrap_or([0, 0, 0]), w.rgb, 0.5)),
            (p, None) => p,
        }
    }
}

/// wcag relative luminance.
fn luminance([r, g, b]: [u8; 3]) -> f32 {
    let c = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * c(r) + 0.7152 * c(g) + 0.0722 * c(b)
}

/// the contrast of two colours, 1 (same) to 21.
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// a member's paint as `/api/paints` answers: a solid fill that breathes, a graveyard with embers, and
    /// three effects: glitch and swing move the letter or its shadow, pulse is the fill's own breath.
    fn ennortix() -> Value {
        json!({
            "v": 2,
            "base": {"type": "linear", "angle": 45, "stops": [{"pos": 0, "color": "#ffb000"}]},
            "fill": {"hue": null, "angle": 45,
                "layers": [{"kind": "linear", "tilt": 0, "stops": [{"pos": 0, "color": "#ffb000"}], "motion": null}],
                "breathe": {"depth": 0.5, "speed": 1}},
            "glow": null,
            "scene": {
                "weather": {"id": "embers", "tint": "#ff000a", "speed": 1, "density": 1},
                "backdrop": {"id": "graveyard", "tint": "#808080", "speed": 1}},
            "effects": [{"id": "glitch", "speed": 1}, {"id": "swing", "speed": 0.85}, {"id": "pulse", "speed": 1}]
        })
    }

    #[test]
    fn a_breathing_fill_with_a_glitch_is_read_and_the_swing_is_left_out() {
        let (moves, scene) = read(&ennortix());
        assert_eq!(
            moves,
            vec![
                Move::Breathe { secs: 2.4, depth: 0.5 },
                Move::Glitch { secs: 2.8, rgb: GLITCH_PINK },
            ],
            "the fill's breath, the glitch; swing has no cell to move in, and the effects' pulse is the fill's"
        );
        let s = scene.unwrap();
        assert!(s.plate.is_some());
        let w = s.weather.unwrap();
        assert_eq!((w.rgb, w.chance), ([0xff, 0x00, 0x0a], 12));
    }

    #[test]
    fn a_paint_with_nothing_moving_and_no_scene_reads_as_neither() {
        let (m, s) = read(
            &json!({"base": {"type": "solid", "stops": [{"color": "#112233", "pos": 0}]},
            "fill": {"layers": [{"kind": "linear", "stops": [{"color": "#112233", "pos": 0}]}], "hue": null, "breathe": null},
            "effects": [], "scene": null}),
        );
        assert!(m.is_empty() && s.is_none());
    }

    #[test]
    fn a_fills_flow_spin_hue_and_glint_layer_are_read() {
        let (m, _) = read(&json!({"fill": {"hue": {"speed": 2}, "layers": [
            {"kind": "linear", "repeat": true, "tile": {"unit": "name", "size": 2},
             "stops": [{"color": "#ff0000", "pos": 0}, {"color": "#0000ff", "pos": 100}],
             "motion": {"type": "flow", "speed": 2, "reverse": true, "loop": "wrap"}},
            {"kind": "linear", "repeat": true, "tile": {"unit": "name", "size": 2.5},
             "stops": [{"color": "#ffffff00", "pos": 38}, {"color": "#ffffffcc", "pos": 50}],
             "motion": {"type": "flow", "speed": 1}}]}}));
        assert_eq!(
            m[0],
            Move::Flow {
                secs: 2.5,
                back: true,
                bounce: false
            }
        );
        assert_eq!(m[1], Move::Glint { secs: 6.25 });
        assert_eq!(m[2], Move::Hue { secs: 4.0 });
    }

    #[test]
    fn a_spec_with_no_fill_reads_its_paint_slot_effect() {
        let (m, _) = read(
            &json!({"base": {"type": "linear", "stops": [{"color": "#ff0000", "pos": 0}]},
            "effects": [{"id": "pan", "speed": 2, "scale": 200}, {"id": "ripple"}, {"id": "ripple"}]}),
        );
        assert_eq!(
            m[0],
            Move::Flow {
                secs: 2.5,
                back: false,
                bounce: false
            }
        );
        assert_eq!(m.len(), 2, "a repeated effect is read once: {m:?}");
    }

    #[test]
    fn luminance_changes_never_run_faster_than_a_second() {
        let (m, _) = read(
            &json!({"fill": {"layers": [{"kind": "linear", "stops": [{"color": "#ff0000", "pos": 0}]}],
            "breathe": {"speed": 3, "depth": 0.5}}}),
        );
        assert_eq!(
            m,
            vec![Move::Breathe {
                secs: 1.0,
                depth: 0.5
            }]
        );
    }

    #[test]
    fn a_hostile_spec_cannot_make_the_list_long_or_the_numbers_wild() {
        let many: Vec<Value> = [
            "pan", "hue", "ripple", "flicker", "neon", "type", "glitch", "stardust", "wave",
        ]
        .iter()
        .map(|id| json!({"id": id, "speed": 1e30}))
        .collect();
        let (m, _) = read(
            &json!({"effects": many, "scene": {"backdrop": {"id": "../x"}, "weather": {"id": 5}}}),
        );
        assert!(m.len() <= MAX_MOVES);
        let (_, s) =
            read(&json!({"scene": {"backdrop": {"id": "graveyard", "tint": "javascript"}}}));
        assert!(
            s.is_some_and(|s| s.plate.is_some()),
            "a bad tint falls back to the backdrop's own"
        );
    }

    #[test]
    fn the_phase_is_the_clock_and_not_a_counter() {
        assert_eq!(phase(0, 2.0), 0.0);
        assert!((phase(500, 2.0) - 0.25).abs() < 1e-6);
        assert!((phase(2500, 2.0) - 0.25).abs() < 1e-6, "wraps every period");
        // a year of milliseconds keeps its precision
        let year = 31_536_000_000u64 * 56;
        assert!((phase(year + 500, 2.0) - 0.25).abs() < 1e-3);
    }

    #[test]
    fn a_slide_goes_one_way_or_there_and_back() {
        let flow = [Move::Flow {
            secs: 4.0,
            back: false,
            bounce: false,
        }];
        assert_eq!(slide(&flow, 0), Some(0.0));
        assert!((slide(&flow, 1000).unwrap() - 0.25).abs() < 1e-6);
        let back = [Move::Flow {
            secs: 4.0,
            back: true,
            bounce: false,
        }];
        assert!((slide(&back, 1000).unwrap() + 0.25).abs() < 1e-6);
        let bounce = [Move::Flow {
            secs: 4.0,
            back: false,
            bounce: true,
        }];
        assert!(
            slide(&bounce, 2000).unwrap() > 0.99,
            "far end at the middle of the cycle"
        );
        assert!(slide(&bounce, 4000).unwrap() < 0.01, "home again");
        assert_eq!(slide(&[Move::Hue { secs: 1.0 }], 5), None);
    }

    #[test]
    fn a_breath_dims_toward_what_is_under_the_name_and_back() {
        let b = [Move::Breathe {
            secs: 2.0,
            depth: 0.5,
        }];
        let at = |ms| shade([200, 100, 0], &b, 0, 4, ms, [0, 0, 0]);
        assert_eq!(at(0), [200, 100, 0], "full at the start");
        let low = at(1000);
        assert_eq!(low, [100, 50, 0], "half at the bottom of the breath");
    }

    #[test]
    fn a_hue_turn_comes_home_after_one_period_and_a_grey_does_not_move() {
        let h = [Move::Hue { secs: 4.0 }];
        let c = [255, 176, 0];
        let a = shade(c, &h, 0, 1, 0, [0; 3]);
        let b = shade(c, &h, 0, 1, 2000, [0; 3]);
        let d = shade(c, &h, 0, 1, 4000, [0; 3]);
        assert_eq!(a, c, "a turn of nothing is the colour itself");
        assert_ne!(a, b, "half a turn is another colour");
        assert_eq!(a, d, "a whole turn is home");
        assert_eq!(shade([90, 90, 90], &h, 0, 1, 1000, [0; 3]), [90, 90, 90]);
    }

    #[test]
    fn a_glint_whitens_one_stretch_of_the_name_and_it_moves() {
        let g = [Move::Glint { secs: 5.0 }];
        let at = |ms| {
            (0..10)
                .map(|i| shade([200, 0, 0], &g, i, 10, ms, [0; 3]))
                .collect::<Vec<_>>()
        };
        let (a, b) = (at(0), at(1500));
        assert_ne!(a, b);
        assert!(
            a.iter().chain(&b).any(|c| *c == [200, 0, 0]),
            "most of it stays its own colour"
        );
    }

    #[test]
    fn typing_in_leaves_a_ghost_not_a_hole() {
        let t = [Move::Type { secs: 4.0 }];
        let first = shade([200, 200, 200], &t, 0, 8, 300, [0; 3]);
        let last = shade([200, 200, 200], &t, 7, 8, 300, [0; 3]);
        assert_eq!(first, [200, 200, 200], "the first letter is typed already");
        assert!(
            last[0] > 0 && last[0] < 100,
            "a faint ghost, never black: {last:?}"
        );
    }

    #[test]
    fn weather_twinkles_in_place_and_is_the_same_on_every_screen() {
        let s = Scene {
            plate: Some([0x20, 0x20, 0x20]),
            weather: Some(Weather {
                rgb: [255, 0, 10],
                chance: 30,
                rate: 3.0,
            }),
        };
        let row = |ms| (0..40).map(|i| s.bg(i, ms)).collect::<Vec<_>>();
        assert_eq!(row(100), row(100), "same instant, same cells");
        assert_ne!(row(0), row(1000), "a second on, other cells are lit");
        let lit = row(0)
            .iter()
            .filter(|c| **c != Some([0x20, 0x20, 0x20]))
            .count();
        assert!((4..=24).contains(&lit), "about 30 of every hundred: {lit}");
        assert!(
            row(0).iter().all(Option::is_some),
            "the plate is under every cell"
        );
        // a plate with no weather never changes
        let still = Scene {
            plate: s.plate,
            weather: None,
        };
        assert_eq!(
            (0..9).map(|i| still.bg(i, 0)).collect::<Vec<_>>(),
            (0..9).map(|i| still.bg(i, 99_999)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn contrast_is_one_for_the_same_and_twenty_one_for_black_on_white() {
        assert!((contrast([9, 9, 9], [9, 9, 9]) - 1.0).abs() < 1e-3);
        assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.1);
    }
}
