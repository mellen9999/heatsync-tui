//! which installed font holds the emoji pictures. fontconfig is asked first (the
//! answer every graphical app on the machine gets), each call bounded like every
//! tmux call; then the paths the big distributions install noto color emoji to.
//! nothing leaves the machine. asked once, off the draw loop, by the emoji loader.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::emojifont::{Font, Kind};
use super::tmuxpass::run_bounded;

/// fontconfig's first run on a machine builds its cache; past this we stop waiting
/// and try the known paths.
const ASK: Duration = Duration::from_secs(2);
/// candidates tried at most: a machine with hundreds of colour fonts costs nothing more.
const MAX_TRIED: usize = 16;

/// where noto color emoji lands: arch, alpine · debian, ubuntu · fedora · gentoo · opensuse.
const KNOWN: [&str; 5] = [
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto-emoji/NotoColorEmoji.ttf",
    "/usr/share/fonts/truetype/NotoColorEmoji.ttf",
];

/// what the search found.
pub enum Found {
    /// boxed: a parsed font is ~2KB, the other answers a path or nothing
    Font(Box<Font>),
    /// only fonts that draw emoji from vector layers (colr), which we cannot: the first one.
    Colr(PathBuf),
    None,
}

/// the first usable font, None when there is none (or only colr ones).
pub fn find() -> Option<Font> {
    match search() {
        Found::Font(f) => Some(*f),
        _ => None,
    }
}

pub fn search() -> Found {
    let asked = |args: &[&str]| run_bounded("fc-match", args, ASK);
    let mut paths: Vec<PathBuf> = Vec::new();
    paths.extend(asked(&["-f", "%{file}", "emoji:color=true"]).map(PathBuf::from));
    if let Some(out) = run_bounded("fc-list", &["-f", "%{file}\n", ":color=true"], ASK) {
        let mut listed: Vec<PathBuf> = out.lines().map(PathBuf::from).collect();
        listed.sort();
        paths.extend(listed);
    }
    paths.extend(KNOWN.iter().map(PathBuf::from));
    pick(paths)
}

/// the first candidate with pictures, in order, each file tried once.
fn pick(paths: Vec<PathBuf>) -> Found {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut colr = None;
    for p in paths {
        if seen.len() >= MAX_TRIED {
            break;
        }
        if p.as_os_str().is_empty() || seen.contains(&p) {
            continue;
        }
        seen.push(p.clone());
        let Some(font) = Font::open(Path::new(&p)) else {
            continue;
        };
        match font.kind() {
            Kind::Bitmaps => return Found::Font(Box::new(font)),
            Kind::Colr => {
                colr.get_or_insert(p);
            }
            Kind::Plain => {}
        }
    }
    colr.map_or(Found::None, Found::Colr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_usable_is_none_and_never_a_panic() {
        assert!(matches!(
            pick(vec![
                PathBuf::new(),
                PathBuf::from("/definitely/not/here.ttf"),
                PathBuf::from("/dev/null"),
                PathBuf::from("/"),
            ]),
            Found::None
        ));
    }

    #[test]
    fn a_plain_font_is_passed_over_for_the_colour_one() {
        let Some(font) = super::super::emojifont::tests::system_font(
            "a_plain_font_is_passed_over_for_the_colour_one",
        ) else {
            return;
        };
        // any font without colour emoji the machine has, if it has one
        let plain = run_bounded("fc-match", &["-f", "%{file}", "monospace"], ASK)
            .map(PathBuf::from)
            .filter(|p| Font::open(p).is_some_and(|f| f.kind() == Kind::Plain));
        let mut paths: Vec<PathBuf> = plain.into_iter().collect();
        paths.push(font.path().to_path_buf());
        match pick(paths) {
            Found::Font(f) => assert_eq!(f.path(), font.path()),
            _ => panic!("the colour font was not picked"),
        }
    }

    /// a font that draws emoji only in vector colour layers: firefox ships one (twemoji mozilla).
    #[test]
    fn a_colour_layer_font_is_named_and_passed_over() {
        use std::io::Write;
        let twemoji = PathBuf::from("/usr/lib/firefox/fonts/TwemojiMozilla.ttf");
        let Some(f) = Font::open(&twemoji) else {
            let _ = writeln!(
                std::io::stderr(),
                "SKIPPED a_colour_layer_font_is_named_and_passed_over: no colr-only font on this machine"
            );
            return;
        };
        assert_eq!(f.kind(), Kind::Colr);
        assert!(f.picture("\u{1F307}", 16).is_none());
        match pick(vec![twemoji.clone()]) {
            Found::Colr(p) => assert_eq!(p, twemoji),
            _ => panic!("a colr-only font is said as one"),
        }
        let Some(noto) = super::super::emojifont::tests::system_font(
            "a_colour_layer_font_is_named_and_passed_over",
        ) else {
            return;
        };
        match pick(vec![twemoji, noto.path().to_path_buf()]) {
            Found::Font(f) => assert_eq!(f.path(), noto.path()),
            _ => panic!("the font with pictures was not picked after the colr one"),
        }
    }

    #[test]
    fn each_candidate_is_tried_once_and_the_list_is_bounded() {
        let many: Vec<PathBuf> = (0..1000)
            .map(|i| PathBuf::from(format!("/definitely/not/{i}.ttf")))
            .chain(std::iter::repeat_n(PathBuf::from("/dev/null"), 1000))
            .collect();
        let t = std::time::Instant::now();
        assert!(matches!(pick(many), Found::None));
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
