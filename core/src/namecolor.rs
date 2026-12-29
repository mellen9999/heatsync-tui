//! what colour a name is. one rule for every client, read off the site's `color-utils.js`
//! (`resolveNameColor`, `usernameColor`, `boostReadability`) and proven against it by vectors:
//! a picked heatsync colour (never on twitch, where the native colour is the paid perk), else the
//! colour the chat line carried, else a steady colour made from the name. `readable` then lifts a
//! dark colour until it clears 3:1 on the `#444444` zebra stripe (6.5:1 on black).

use crate::Platform;

/// the site's palette for a name with no colour of its own (`_USERNAME_PALETTE`).
const PALETTE: [u32; 15] = [
    0xff7a7a, 0xff9d4d, 0xffd24d, 0xb3e833, 0x5fd75f, 0x33d9b2, 0x5fbfd7, 0x69a8ff, 0xa675ff,
    0xd76bcb, 0xff6e9c, 0xff8fc0, 0xe57373, 0xf0a23a, 0x7bc46c,
];

/// the zebra stripe a name must stay readable on — the one value every client's stripe is made from.
pub const STRIPE: u32 = 0x44_44_44;

/// a name's own steady colour: djb2 over the lowercased name's utf-16 units, `Math.abs(h) % 15`.
pub fn hashed(name: &str) -> u32 {
    let h = name.to_lowercase().encode_utf16().fold(5381i32, |h, c| {
        h.wrapping_shl(5).wrapping_add(h).wrapping_add(i32::from(c))
    });
    PALETTE[h.unsigned_abs() as usize % PALETTE.len()]
}

/// `#rgb`, `#rrggbb` (and the 4/8-digit forms with alpha, alpha dropped) → rgb. the site's `_COLOR_RE`.
pub fn parse_hex(s: &str) -> Option<u32> {
    let h = s.trim().strip_prefix('#')?;
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = |r: std::ops::Range<usize>| u32::from_str_radix(&h[r], 16).ok();
    match h.len() {
        3 | 4 => {
            let n = |i: usize| v(i..i + 1).map(|d| d * 0x11);
            Some(n(0)? << 16 | n(1)? << 8 | n(2)?)
        }
        6 | 8 => v(0..6),
        _ => None,
    }
}

/// the colour of `login`'s name as a line from `source` shows it. `None` = nothing to hash.
pub fn resolve(
    source: Platform,
    native: Option<&str>,
    picked: Option<&str>,
    login: &str,
) -> Option<u32> {
    if source != Platform::Twitch {
        if let Some(c) = picked.and_then(parse_hex) {
            return Some(c);
        }
    }
    if let Some(c) = native.and_then(parse_hex) {
        return Some(c);
    }
    let name = login.trim();
    (!name.is_empty()).then(|| hashed(name))
}

fn luminance(rgb: u32) -> f64 {
    let lin = |c: u32| {
        let v = f64::from(c) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(rgb >> 16 & 0xff) + 0.7152 * lin(rgb >> 8 & 0xff) + 0.0722 * lin(rgb & 0xff)
}

/// lift a dark colour until it reads on the stripe: hsl lightness only, in 2% steps, hue and
/// saturation kept (a dark purple stays purple); white if nothing else clears it.
pub fn readable(rgb: u32) -> u32 {
    let min_l = 3.0 * (luminance(STRIPE) + 0.05) - 0.05;
    if luminance(rgb) >= min_l {
        return rgb;
    }
    let ch = |s: u32| f64::from(rgb >> s & 0xff) / 255.0;
    let (r, g, b) = (ch(16), ch(8), ch(0));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let (mut h, mut s) = (0.0, 0.0);
    if max != min {
        let d = max - min;
        s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } / 6.0;
    }
    let hue = |p: f64, q: f64, mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let byte = |x: f64| (x * 255.0).round().clamp(0.0, 255.0) as u32;
    let at = |ll: f64| {
        let q = if ll < 0.5 {
            ll * (1.0 + s)
        } else {
            ll + s - ll * s
        };
        let p = 2.0 * ll - q;
        byte(hue(p, q, h + 1.0 / 3.0)) << 16
            | byte(hue(p, q, h)) << 8
            | byte(hue(p, q, h - 1.0 / 3.0))
    };
    let mut lt = l + 0.02;
    while lt < 1.0 {
        let out = at(lt);
        if luminance(out) >= min_l {
            return out;
        }
        lt += 0.02;
    }
    0xffffff
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: u32) -> String {
        format!("#{c:06x}")
    }

    // the desktop app's vectors (its `model/color.rs`, `heatsync_for`), the youtube-style `@` names included
    #[test]
    fn hashed_matches_the_desktop() {
        for (login, want) in [
            ("@alpha_one", 0x33d9b2),
            ("@beta-9", 0xff7a7a),
            ("@gamma.three", 0x33d9b2),
            ("@delta", 0x5fd75f),
            ("@😀smile", 0xf0a23a),
            ("@محمد", 0xff6e9c),
            ("@zeta1234567890abcdefghijklmnop", 0x5fd75f),
            ("@éclair", 0xa675ff),
            ("", 0xff8fc0),
        ] {
            assert_eq!(hashed(login), want, "{login}");
        }
    }

    // run through the site's own `usernameColor` (bun, client/utils/color-utils.js)
    #[test]
    fn hashed_matches_the_site() {
        for (name, want) in [
            ("amy_t", "#5fd75f"),
            ("AMY_T", "#5fd75f"),
            ("bobby", "#5fbfd7"),
            ("x_7", "#69a8ff"),
            ("mellen9999", "#ffd24d"),
            ("émile", "#ff6e9c"),
            ("😀smile", "#ff9d4d"),
            ("a", "#ff6e9c"),
            ("zzzzzzzzzzzzzzzzzzzzzzzzz", "#ff8fc0"),
        ] {
            assert_eq!(hex(hashed(name)), want, "{name}");
        }
    }

    // the contract every client runs (`tests/name-colour.vectors.json`, made by the site's own `usernameColor`
    // and `resolveNameColor`): the desktop app, the extension and the site hold the same file
    #[test]
    fn the_name_colour_vectors_hold() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../tests/name-colour.vectors.json")).unwrap();
        let cases = v["hash"].as_array().unwrap();
        assert!(cases.len() >= 30);
        for c in cases {
            let name = c["name"].as_str().unwrap();
            assert_eq!(hex(hashed(name)), c["colour"].as_str().unwrap(), "{name:?}");
        }
        let palette: Vec<String> = v["palette"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_string())
            .collect();
        assert_eq!(palette, PALETTE.iter().map(|&p| hex(p)).collect::<Vec<_>>());
        for c in v["resolve"].as_array().unwrap() {
            let s = |k: &str| c[k].as_str().unwrap();
            let platform = match s("platform") {
                "twitch" => Platform::Twitch,
                "kick" => Platform::Kick,
                _ => Platform::Youtube,
            };
            let got = resolve(platform, Some(s("native")), Some(s("picked")), s("login"))
                .map(hex)
                .unwrap_or_default();
            assert_eq!(got, s("colour"), "{c}");
        }
    }

    // the site's `resolveNameColor`
    #[test]
    fn the_rungs_are_the_sites() {
        let t = Platform::Twitch;
        let k = Platform::Kick;
        let rgb = |c: Option<u32>| c.map(hex);
        assert_eq!(
            rgb(resolve(t, Some("#112233"), Some("#445566"), "AmY")).as_deref(),
            Some("#112233")
        );
        assert_eq!(
            rgb(resolve(k, Some("#112233"), Some("#445566"), "AmY")).as_deref(),
            Some("#445566")
        );
        assert_eq!(
            rgb(resolve(t, Some(""), Some("#445566"), "AmY")).as_deref(),
            Some("#f0a23a")
        );
        assert_eq!(
            rgb(resolve(k, None, None, "AmY")).as_deref(),
            Some("#f0a23a")
        );
        assert_eq!(resolve(k, Some("bad"), None, ""), None);
    }

    // the site's `boostReadability` at its default floor
    #[test]
    fn readable_matches_the_site() {
        for (from, want) in [
            ("#0000ff", "#8585ff"),
            ("#8a2be2", "#b273ec"),
            ("#000000", "#8f8f8f"),
            ("#1a1a1a", "#8f8f8f"),
            ("#008000", "#00a900"),
            ("#b22222", "#e36c6c"),
            ("#2e8b57", "#36a265"),
            ("#ff0000", "#ff5252"),
            ("#ffffff", "#ffffff"),
            ("#5f9ea0", "#5f9ea0"),
        ] {
            assert_eq!(hex(readable(parse_hex(from).unwrap())), want, "{from}");
        }
    }

    #[test]
    fn hex_forms() {
        assert_eq!(parse_hex("#F80"), Some(0xff8800));
        assert_eq!(parse_hex("#ff8700cc"), Some(0xff8700));
        assert_eq!(parse_hex("ff8700"), None);
        assert_eq!(parse_hex("#ff870"), None);
        assert_eq!(parse_hex("#ggg"), None);
    }
}
