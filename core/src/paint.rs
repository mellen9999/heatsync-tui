//! name paints: heatsync's own paint spec and 7TV's paint object, reduced to
//! one gradient model a terminal can sample per character. pure data in,
//! rgb out — fetching and caching live in the tui.
//!
//! a terminal cell has one color, so only the resting fill survives: motion
//! effects, glow and shadows are dropped. an image paint carries no colour in
//! its data, so it parses to nothing here; [`Paint::stv_image`] names the
//! picture and [`Paint::from_strip`] turns the colours sampled across it
//! (off the draw path, once per picture) into the same gradient model. a picture that moves (an animated
//! webp) is [`Paint::from_film`]: the colours across each of its frames, played at the instant asked.

use crate::paintfilm::Film;
use crate::paintfx::{self, Cell, Move, Scene};
use serde_json::Value;
use std::hash::{Hash, Hasher};

/// cells are about twice as tall as wide — the name's box for gradient math.
const CELL_ASPECT: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Solid,
    /// css angle in degrees (0 = up, 90 = right).
    Linear(f32),
    Conic,
    /// a circle from the middle of the name out to its far corner.
    Radial,
    /// an ellipse from the middle of the name out to its far corner.
    Ellipse,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// 0..1 along the gradient.
    pub at: f32,
    pub rgb: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub kind: Kind,
    /// sorted by `at`, never empty.
    pub stops: Vec<Stop>,
    /// the gradient tiles: one period spans `period` name-widths.
    pub repeat: bool,
    pub period: f32,
    /// where a repeating gradient starts (css repeats from its first stop).
    pub origin: f32,
    /// what this paint looks like, for caches: same look, same key (what moves and the scene included).
    pub key: u64,
    /// what moves in time (see [`crate::paintfx`]): empty for a still paint.
    pub moves: Vec<Move>,
    /// the backdrop and weather behind the name.
    pub scene: Option<Scene>,
    /// a picture paint that moves: its frames. the stops above are its first.
    pub film: Option<Film>,
}

impl Paint {
    fn new(kind: Kind, stops: Vec<Stop>, repeat: bool, period: f32) -> Option<Paint> {
        Paint::build(kind, stops, repeat, period, 0.0)
    }

    fn build(
        kind: Kind,
        mut stops: Vec<Stop>,
        repeat: bool,
        period: f32,
        origin: f32,
    ) -> Option<Paint> {
        if stops.is_empty() {
            return None;
        }
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        let kind = if stops.len() == 1 { Kind::Solid } else { kind };
        let period = if period > 0.0 { period } else { 1.0 };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(&kind).hash(&mut h);
        if let Kind::Linear(a) = kind {
            a.to_bits().hash(&mut h);
        }
        (repeat, period.to_bits(), origin.to_bits()).hash(&mut h);
        for s in &stops {
            (s.at.to_bits(), s.rgb).hash(&mut h);
        }
        Some(Paint {
            kind,
            stops,
            repeat,
            period,
            origin,
            key: h.finish(),
            moves: Vec::new(),
            scene: None,
            film: None,
        })
    }

    /// this paint with what moves and the scene behind it, read from the spec it came from. they are
    /// part of the look, so the key takes them in.
    fn with_fx(mut self, spec: &Value) -> Paint {
        let (moves, scene) = paintfx::read(spec);
        if moves.is_empty() && scene.is_none() {
            return self;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.key.hash(&mut h);
        format!("{moves:?}{scene:?}").hash(&mut h);
        self.key = h.finish();
        self.moves = moves;
        self.scene = scene;
        self
    }

    /// a css repeating gradient: it tiles over the span of its own stops, from the first one.
    fn css_repeating(kind: Kind, mut stops: Vec<Stop>) -> Option<Paint> {
        let (first, last) = (stops.iter().map(|s| s.at).reduce(f32::min)?, {
            stops.iter().map(|s| s.at).reduce(f32::max)?
        });
        let len = last - first;
        if len <= f32::EPSILON {
            return Paint::new(kind, stops, false, 1.0);
        }
        for s in &mut stops {
            s.at = (s.at - first) / len;
        }
        Paint::build(kind, stops, true, len, first)
    }

    /// heatsync paint spec: the `fill` block's first drawable layer, else
    /// `base`. `None` for specs with nothing a terminal can show.
    pub fn from_heatsync(spec: &Value) -> Option<Paint> {
        if let Some(fill) = spec.get("fill") {
            let angle = num(fill.get("angle")).unwrap_or(0.0);
            let layers = fill.get("layers").and_then(Value::as_array);
            let layer = layers?.iter().find(|l| {
                l.get("legacy") != Some(&Value::Bool(true))
                    && l.get("kind") != Some(&Value::from("image"))
            });
            if let Some(l) = layer {
                let stops = stops_of(l.get("stops"), 100.0, hex_rgb)?;
                let kind = match l.get("kind").and_then(Value::as_str) {
                    Some("conic") => Kind::Conic,
                    Some("radial") => Kind::Radial,
                    _ => Kind::Linear(angle + num(l.get("tilt")).unwrap_or(0.0)),
                };
                let repeat = l.get("repeat") == Some(&Value::Bool(true));
                let tile = l.get("tile");
                let size = num(tile.and_then(|t| t.get("size"))).unwrap_or(1.0);
                // a px tile is measured against a ~8px cell
                let period = match tile.and_then(|t| t.get("unit")).and_then(Value::as_str) {
                    Some("px") => size / 8.0,
                    _ => size,
                };
                return Paint::new(kind, stops, repeat, period).map(|p| p.with_fx(spec));
            }
        }
        let base = spec.get("base")?;
        let stops = stops_of(base.get("stops"), 100.0, hex_rgb)?;
        let angle = num(base.get("angle")).unwrap_or(0.0);
        let kind = match base.get("type").and_then(Value::as_str) {
            Some("solid") => Kind::Solid,
            Some("conic") => Kind::Conic,
            _ => Kind::Linear(angle),
        };
        // a banded base repeats; its tile is pixels, ~8px per cell
        let banded = base.get("type").and_then(Value::as_str) == Some("repeating-linear");
        let size = num(base.get("tileWidth")).unwrap_or(8.0);
        Paint::new(kind, stops, banded, size / 8.0).map(|p| p.with_fx(spec))
    }

    /// 7TV paint object (`function`, `stops[{at,color}]`, `angle`, `repeat`,
    /// `shape`, solid `color`). image paints and empty ones → `None`.
    pub fn from_7tv(p: &Value) -> Option<Paint> {
        let func = p
            .get("function")
            .and_then(Value::as_str)?
            .to_ascii_lowercase();
        let rgb = |v: &Value| stv_rgb(v.as_i64()?);
        let stops = stops_of(p.get("stops"), 1.0, rgb);
        let repeat = p.get("repeat") == Some(&Value::Bool(true));
        let pick = |kind, stops: Vec<Stop>| {
            if repeat {
                Paint::css_repeating(kind, stops)
            } else {
                Paint::new(kind, stops, false, 1.0)
            }
        };
        match func.replace('-', "_").as_str() {
            "linear_gradient" => pick(Kind::Linear(num(p.get("angle")).unwrap_or(0.0)), stops?),
            "radial_gradient" => {
                let ellipse = p.get("shape").and_then(Value::as_str) == Some("ellipse");
                pick(if ellipse { Kind::Ellipse } else { Kind::Radial }, stops?)
            }
            // a solid `color` paint, or any gradient-less paint that still sets one
            _ => {
                let rgb = stv_rgb(p.get("color")?.as_i64()?)?;
                Paint::new(Kind::Solid, vec![Stop { at: 0.0, rgb }], false, 1.0)
            }
        }
    }

    /// the picture of a 7TV image paint (`function: URL`): the still first frame when 7TV publishes one
    /// (`1x_static.webp` beside `1x.webp`), so an animated paint is read at rest. only 7TV's own paint
    /// path is ever named; anything else is none.
    pub fn stv_image(p: &Value) -> Option<String> {
        let func = p.get("function")?.as_str()?;
        if !func.eq_ignore_ascii_case("url") {
            return None;
        }
        stv_paint_url(p.get("image_url")?.as_str()?)
    }

    /// the picture of a heatsync paint whose fill is an image (a 7TV paint picture by its address), when
    /// the spec has no gradient layer of its own to draw.
    pub fn heatsync_image(spec: &Value) -> Option<String> {
        let layers = spec.get("fill")?.get("layers")?.as_array()?;
        let live = || {
            layers
                .iter()
                .filter(|l| l.get("legacy") != Some(&Value::Bool(true)))
        };
        if live().any(|l| l.get("kind") != Some(&Value::from("image"))) {
            return None;
        }
        // the top layer is what shows
        stv_paint_url(live().next_back()?.get("src")?.as_str()?)
    }

    /// colours sampled left to right across a paint's picture: the picture is stretched over the name
    /// (7TV draws it `100% 100%`), so it is a linear gradient from the left edge to the right.
    pub fn from_strip(cols: &[[u8; 3]]) -> Option<Paint> {
        let n = cols.len();
        let stops = cols
            .iter()
            .enumerate()
            .map(|(i, rgb)| Stop {
                at: if n > 1 {
                    i as f32 / (n - 1) as f32
                } else {
                    0.0
                },
                rgb: *rgb,
            })
            .collect();
        Paint::new(Kind::Linear(90.0), stops, false, 1.0)
    }

    /// a picture paint that moves, from the colours across each frame of its picture (how long it shows, its
    /// columns left to right with how opaque each is). `None` for a picture of fewer than two frames: that
    /// is [`Paint::from_strip`]'s. the first frame is the paint at rest (paints held still, a cut made at 0).
    pub fn from_film(frames: &[(u32, Vec<crate::paintfilm::Col>)]) -> Option<Paint> {
        let film = Film::new(frames)?;
        let rest: Vec<[u8; 3]> = frames
            .iter()
            .find(|f| !f.1.is_empty())?
            .1
            .iter()
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        let mut p = Paint::from_strip(&rest)?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        p.key.hash(&mut h);
        film.hash_into(&mut h);
        p.key = h.finish();
        p.film = Some(film);
        Some(p)
    }

    /// the color at `t` along the gradient (0..1 across one period when
    /// repeating; clamped otherwise).
    pub fn sample(&self, t: f32) -> [u8; 3] {
        let s = &self.stops;
        let t = if self.repeat {
            ((t - self.origin) / self.period).rem_euclid(1.0)
        } else {
            t
        };
        if t <= s[0].at {
            return s[0].rgb;
        }
        let last = s[s.len() - 1];
        if t >= last.at {
            return last.rgb;
        }
        let i = s.windows(2).position(|w| t < w[1].at).unwrap_or(0);
        let (a, b) = (s[i], s[i + 1]);
        let f = (t - a.at) / (b.at - a.at);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
        [
            mix(a.rgb[0], b.rgb[0]),
            mix(a.rgb[1], b.rgb[1]),
            mix(a.rgb[2], b.rgb[2]),
        ]
    }

    /// one color per character of an `n`-cell name. a linear gradient is
    /// projected the way css does it, over a box `n` wide and one cell tall.
    pub fn colors(&self, n: usize) -> Vec<[u8; 3]> {
        (0..n).map(|i| self.sample(self.t_at(i, n))).collect()
    }

    /// does anything about this paint change with time (a move, or weather over the plate).
    pub fn animated(&self) -> bool {
        !self.moves.is_empty()
            || self.film.is_some()
            || self.scene.as_ref().is_some_and(|s| s.weather.is_some())
    }

    /// does it wear a scene behind the name (a plate or weather), still or not.
    pub fn has_scene(&self) -> bool {
        self.scene.is_some()
    }

    /// what each character of an `n`-cell name is drawn with at `ms` (unix milliseconds: every name on
    /// screen asks the same instant, so they show the same frame). the colour is the gradient with its
    /// moves applied; the cell behind it is the scene's, kept only where the letter reads on it. a paint
    /// with no moves and no scene gives [`Paint::colors`] with no background.
    pub fn cells_at(&self, n: usize, ms: u64) -> Vec<Cell> {
        self.cells_over(n, ms, [255, 255, 255])
    }

    /// [`Paint::cells_at`] for a name that wears `under` beneath a picture paint (the chatter's own colour,
    /// where the picture is clear). every other paint ignores it.
    pub fn cells_over(&self, n: usize, ms: u64, under: [u8; 3]) -> Vec<Cell> {
        if let Some(film) = &self.film {
            return (0..n)
                .map(|i| Cell {
                    fg: film.rgb(self.t_at(i, n), ms, under),
                    bg: None,
                })
                .collect();
        }
        // a dimming move fades toward what is behind the letter
        let under = self
            .scene
            .as_ref()
            .and_then(|s| s.plate)
            .unwrap_or([0, 0, 0]);
        let slid = paintfx::slide(&self.moves, ms);
        (0..n)
            .map(|i| {
                let t = self.t_at(i, n);
                let rgb = match slid {
                    None => self.sample(t),
                    // a tiling gradient slides by whole tiles and meets itself; a plain one is run out
                    // and back, so it has no seam in the middle of the name
                    Some(s) if self.repeat => self.sample(t + s * self.period),
                    Some(s) => {
                        let x = (t + s * 2.0).rem_euclid(2.0);
                        self.sample(if x > 1.0 { 2.0 - x } else { x })
                    }
                };
                let fg = paintfx::shade(rgb, &self.moves, i, n, ms, under);
                let bg = self
                    .scene
                    .as_ref()
                    .and_then(|s| s.bg(i, ms))
                    .filter(|bg| paintfx::contrast(fg, *bg) >= 1.8);
                Cell { fg, bg }
            })
            .collect()
    }

    fn t_at(&self, i: usize, n: usize) -> f32 {
        let w = n as f32;
        let x = i as f32 + 0.5;
        match self.kind {
            Kind::Solid => 0.0,
            Kind::Linear(deg) => {
                let (sin, cos) = deg.to_radians().sin_cos();
                let len = w * sin.abs() + CELL_ASPECT * cos.abs();
                0.5 + (x - w / 2.0) * sin / len
            }
            // the conic sweep is spread along the name
            Kind::Conic => x / w,
            Kind::Radial => (x - w / 2.0).abs() / (w / 2.0).hypot(CELL_ASPECT / 2.0),
            Kind::Ellipse => (x - w / 2.0).abs() / ((w / 2.0) * std::f32::consts::SQRT_2),
        }
    }
}

fn num(v: Option<&Value>) -> Option<f32> {
    v?.as_f64().map(|n| n as f32)
}

/// `[{pos|at, color}]` → stops, positions divided by `scale` (100 for
/// percent, 1 for fractions). malformed stops are skipped; none left → `None`.
fn stops_of(
    v: Option<&Value>,
    scale: f32,
    color: impl Fn(&Value) -> Option<[u8; 3]>,
) -> Option<Vec<Stop>> {
    let out: Vec<Stop> = v?
        .as_array()?
        .iter()
        .filter_map(|s| {
            let at = num(s.get("pos").or_else(|| s.get("at")))? / scale;
            Some(Stop {
                at: at.clamp(0.0, 1.0),
                rgb: color(s.get("color")?)?,
            })
        })
        .collect();
    (!out.is_empty()).then_some(out)
}

/// an address on 7TV's paint path, as the site's `STV_PAINT_IMG` allows it, with the still frame swapped in.
fn stv_paint_url(u: &str) -> Option<String> {
    const HEAD: &str = "https://cdn.7tv.app/paint/";
    let rest = u.strip_prefix(HEAD)?;
    let ok = !rest.is_empty()
        && u.len() <= 200
        && !u.contains("..")
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'/' | b'.' | b'-'));
    if !ok {
        return None;
    }
    Some(match u.strip_suffix("/1x.webp") {
        Some(dir) => format!("{dir}/1x_static.webp"),
        None => u.to_string(),
    })
}

/// `#rrggbb` or `#rrggbbaa` (alpha dropped).
fn hex_rgb(v: &Value) -> Option<[u8; 3]> {
    let h = v.as_str()?.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

/// 7TV packs rgba into a signed int32: `(r<<24)|(g<<16)|(b<<8)|a`.
fn stv_rgb(n: i64) -> Option<[u8; 3]> {
    let v = n as i32 as u32;
    Some([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn heatsync_base_linear() {
        let p = Paint::from_heatsync(&json!({"base": {"type": "linear", "angle": 90,
            "stops": [{"color": "#ff0000", "pos": 0}, {"color": "#0000ff", "pos": 100}]}}))
        .unwrap();
        assert_eq!(p.kind, Kind::Linear(90.0));
        assert_eq!(p.sample(0.0), [255, 0, 0]);
        assert_eq!(p.sample(1.0), [0, 0, 255]);
        assert_eq!(p.sample(0.5), [128, 0, 128]);
    }

    #[test]
    fn heatsync_solid_and_single_stop() {
        let p = Paint::from_heatsync(&json!({"base": {"type": "solid",
            "stops": [{"color": "#112233", "pos": 0}]}}))
        .unwrap();
        assert_eq!(p.kind, Kind::Solid);
        assert!(p.colors(5).iter().all(|c| *c == [0x11, 0x22, 0x33]));
    }

    #[test]
    fn heatsync_fill_wins_over_base_and_skips_image_layers() {
        let p = Paint::from_heatsync(&json!({
            "base": {"type": "solid", "stops": [{"color": "#000000", "pos": 0}]},
            "fill": {"angle": 90, "layers": [
                {"kind": "image", "src": "x"},
                {"kind": "linear", "tilt": 0, "stops": [
                    {"color": "#ff0000ff", "pos": 0}, {"color": "#00ff00", "pos": 100}]}]}}))
        .unwrap();
        assert_eq!(p.kind, Kind::Linear(90.0));
        assert_eq!(p.sample(0.0), [255, 0, 0]);
    }

    #[test]
    fn heatsync_junk_is_none() {
        assert!(Paint::from_heatsync(&json!({})).is_none());
        assert!(Paint::from_heatsync(&json!({"base": {"type": "linear", "stops": []}})).is_none());
        assert!(
            Paint::from_heatsync(&json!({"base": {"stops": [{"color": "red", "pos": 0}]}}))
                .is_none()
        );
    }

    #[test]
    fn seven_tv_gradient_decodes_packed_rgba() {
        // 0xff0000ff = opaque red; 0x0000ffff = opaque blue (signed int32 on the wire)
        let p = Paint::from_7tv(&json!({"function": "LINEAR_GRADIENT", "angle": 90, "repeat": false,
            "stops": [{"at": 0.0, "color": 0xff0000ffu32 as i32}, {"at": 1.0, "color": 0x0000ffffu32 as i32}]}))
        .unwrap();
        assert_eq!(p.sample(0.0), [255, 0, 0]);
        assert_eq!(p.sample(1.0), [0, 0, 255]);
    }

    #[test]
    fn seven_tv_solid_and_image() {
        let solid =
            Paint::from_7tv(&json!({"function": "SOLID", "color": 0x336699ffu32 as i32})).unwrap();
        assert_eq!(solid.sample(0.7), [0x33, 0x66, 0x99]);
        assert!(Paint::from_7tv(
            &json!({"function": "URL", "image_url": "https://cdn.7tv.app/paint/x/1x.webp"})
        )
        .is_none());
    }

    #[test]
    fn hard_stops_and_repeat() {
        let p = Paint::from_7tv(&json!({"function": "LINEAR_GRADIENT", "angle": 90, "repeat": true,
            "stops": [{"at": 0.0, "color": 0xff0000ffu32 as i32}, {"at": 0.5, "color": 0xff0000ffu32 as i32},
                      {"at": 0.5, "color": 0x0000ffffu32 as i32}, {"at": 1.0, "color": 0x0000ffffu32 as i32}]}))
        .unwrap();
        assert_eq!(p.sample(0.25), [255, 0, 0]);
        assert_eq!(p.sample(0.75), [0, 0, 255]);
        assert_eq!(p.sample(1.25), [255, 0, 0]); // wrapped
    }

    #[test]
    fn horizontal_gradient_runs_left_to_right_and_vertical_is_flat() {
        let stops = |angle| {
            json!({"base": {"type": "linear", "angle": angle,
            "stops": [{"color": "#000000", "pos": 0}, {"color": "#ffffff", "pos": 100}]}})
        };
        let h = Paint::from_heatsync(&stops(90)).unwrap().colors(10);
        assert!(h.windows(2).all(|w| w[0][0] < w[1][0]));
        let v = Paint::from_heatsync(&stops(0)).unwrap().colors(10);
        assert!(v.iter().all(|c| *c == v[0]));
    }

    #[test]
    fn a_7tv_repeat_tiles_over_its_own_stops_like_css() {
        // repeating-linear-gradient(90deg, red 0%, blue 25%): the tile is a quarter of the name wide
        let p = Paint::from_7tv(&json!({"function": "LINEAR_GRADIENT", "angle": 90, "repeat": true,
            "stops": [{"at": 0.0, "color": 0xff0000ffu32 as i32}, {"at": 0.25, "color": 0x0000ffffu32 as i32}]}))
        .unwrap();
        assert_eq!(p.sample(0.0), [255, 0, 0]);
        assert_eq!(p.sample(0.125), [128, 0, 128]);
        assert_eq!(p.sample(0.25), [255, 0, 0]);
        assert_eq!(p.sample(0.375), [128, 0, 128]);
        // a tile that starts late repeats from its first stop
        let q = Paint::from_7tv(&json!({"function": "LINEAR_GRADIENT", "angle": 90, "repeat": true,
            "stops": [{"at": 0.5, "color": 0xff0000ffu32 as i32}, {"at": 0.75, "color": 0x0000ffffu32 as i32}]}))
        .unwrap();
        assert_eq!(q.sample(0.5), [255, 0, 0]);
        assert_eq!(q.sample(0.625), [128, 0, 128]);
        assert_eq!(q.sample(0.375), [128, 0, 128]);
    }

    #[test]
    fn radial_is_a_circle_and_ellipse_reaches_the_far_corner() {
        let stops = json!([{"at": 0.0, "color": 0x000000ffu32 as i32}, {"at": 1.0, "color": 0xffffffffu32 as i32}]);
        let circle = Paint::from_7tv(
            &json!({"function": "RADIAL_GRADIENT", "shape": "circle", "stops": stops}),
        )
        .unwrap();
        let ellipse = Paint::from_7tv(
            &json!({"function": "RADIAL_GRADIENT", "shape": "ellipse", "stops": stops}),
        )
        .unwrap();
        assert_eq!((circle.kind, ellipse.kind), (Kind::Radial, Kind::Ellipse));
        let (c, e) = (circle.colors(20), ellipse.colors(20));
        // dark in the middle, brightest at the ends, mirrored
        assert!(c[10][0] < c[0][0] && c[0] == c[19] && e[0] == e[19]);
        // the ellipse stops short of white at the ends, the circle (a tall name's corner is nearer) goes further
        assert!(e[0][0] < 255);
    }

    #[test]
    fn a_7tv_image_paint_names_its_still_frame_and_nothing_off_7tvs_path() {
        let url = |u: &str| json!({"function": "URL", "image_url": u, "stops": []});
        assert_eq!(
            Paint::stv_image(&url("https://cdn.7tv.app/paint/01ABC/layer/01DEF/1x.webp"))
                .as_deref(),
            Some("https://cdn.7tv.app/paint/01ABC/layer/01DEF/1x_static.webp")
        );
        assert_eq!(
            Paint::stv_image(&url("https://cdn.7tv.app/paint/01ABC/2x.png")).as_deref(),
            Some("https://cdn.7tv.app/paint/01ABC/2x.png")
        );
        for bad in [
            "http://cdn.7tv.app/paint/x/1x.webp",
            "https://evil.example/paint/x/1x.webp",
            "https://cdn.7tv.app/badge/x/1x.webp",
            "https://cdn.7tv.app/paint/../badge/x",
            "https://cdn.7tv.app/paint/x?y=1",
            "https://cdn.7tv.app/paint/",
        ] {
            assert!(Paint::stv_image(&url(bad)).is_none(), "{bad}");
        }
        // a gradient is not a picture, and a picture paint draws nothing until its colours are sampled
        assert!(Paint::stv_image(&json!({"function": "LINEAR_GRADIENT"})).is_none());
        assert!(Paint::from_7tv(&url("https://cdn.7tv.app/paint/x/1x.webp")).is_none());
    }

    #[test]
    fn a_picture_strip_is_a_left_to_right_gradient() {
        let p = Paint::from_strip(&[[255, 0, 0], [0, 255, 0], [0, 0, 255]]).unwrap();
        assert_eq!(p.kind, Kind::Linear(90.0));
        assert_eq!(p.sample(0.0), [255, 0, 0]);
        assert_eq!(p.sample(0.5), [0, 255, 0]);
        let c = p.colors(30);
        assert!(c[0][0] > 200 && c[29][2] > 200);
        assert!(Paint::from_strip(&[]).is_none());
        assert_eq!(Paint::from_strip(&[[1, 2, 3]]).unwrap().kind, Kind::Solid);
    }

    #[test]
    fn a_heatsync_image_fill_names_its_picture_only_without_a_gradient_layer() {
        let img = json!({"kind": "image", "src": "https://cdn.7tv.app/paint/01A/1x.webp"});
        let spec = json!({"fill": {"layers": [img]}});
        assert_eq!(
            Paint::heatsync_image(&spec).as_deref(),
            Some("https://cdn.7tv.app/paint/01A/1x_static.webp")
        );
        let with_gradient = json!({"fill": {"layers": [img,
            {"kind": "linear", "stops": [{"color": "#000000", "pos": 0}, {"color": "#ffffff", "pos": 100}]}]}});
        assert!(Paint::heatsync_image(&with_gradient).is_none());
        assert!(Paint::heatsync_image(&json!({"base": {"type": "solid"}})).is_none());
    }

    #[test]
    fn the_same_look_has_the_same_key_and_another_look_another() {
        let mk = |c: &str| {
            Paint::from_heatsync(&json!({"base": {"type": "linear", "angle": 90,
                "stops": [{"color": c, "pos": 0}, {"color": "#0000ff", "pos": 100}]}}))
            .unwrap()
        };
        assert_eq!(mk("#ff0000").key, mk("#ff0000").key);
        assert_ne!(mk("#ff0000").key, mk("#ff0001").key);
    }

    #[test]
    fn one_cell_name_does_not_divide_by_zero() {
        let p = Paint::from_heatsync(&json!({"base": {"type": "linear", "angle": 90,
            "stops": [{"color": "#000000", "pos": 0}, {"color": "#ffffff", "pos": 100}]}}))
        .unwrap();
        assert_eq!(p.colors(1).len(), 1);
        assert!(p.colors(0).is_empty());
    }

    #[test]
    fn a_picture_that_moves_is_a_film_paint_and_one_that_does_not_is_not() {
        let bar = |at: usize| -> Vec<[u8; 4]> {
            (0..8)
                .map(|i| {
                    if i == at {
                        [255, 255, 255, 255]
                    } else {
                        [9, 9, 9, 0]
                    }
                })
                .collect()
        };
        let p = Paint::from_film(&[(100, bar(1)), (100, bar(6))]).unwrap();
        assert!(p.animated() && p.film.is_some());
        let own = [200, 0, 0];
        let at = |ms| {
            p.cells_over(8, ms, own)
                .iter()
                .map(|c| c.fg)
                .collect::<Vec<_>>()
        };
        // the bar is where the frame puts it (a cell between two columns is part way there), the rest of the
        // name keeps its own colour
        assert!(at(0)[1][1] > 100, "{:?}", at(0)[1]);
        assert_eq!(at(0)[6], own);
        assert!(at(100)[6][1] > 100, "{:?}", at(100)[6]);
        assert_eq!(at(100)[1], own);
        assert!(p.cells_over(8, 0, own).iter().all(|c| c.bg.is_none()));
        // a still picture, or none, is not one
        assert!(Paint::from_film(&[(100, bar(1))]).is_none());
        // the look is in the key: two films, two cuts
        let q = Paint::from_film(&[(100, bar(2)), (100, bar(6))]).unwrap();
        assert_ne!(p.key, q.key);
        assert!(!Paint::from_strip(&[[1, 2, 3]]).unwrap().animated());
    }
}
