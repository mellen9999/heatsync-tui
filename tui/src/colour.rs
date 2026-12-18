//! whether the app speaks colour at all (no-color.org). one switch, read where a frame is finished:
//! every colour the app draws ends up as a cell of the frame, so the pass over the finished frame is the
//! one place that decides, and a colour added to a style tomorrow cannot leak around it.
//!
//! who decides, strongest first: `--color <when>` on the command line, the `color` setting, then the
//! `NO_COLOR` environment variable when the setting is `auto` (any value that is not empty turns colour
//! off). `always` ignores `NO_COLOR`. with colour off nothing is written that picks a colour: what colour
//! said moves to attributes (bold, dim, reverse). pictures are not colour and stay.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use std::sync::atomic::{AtomicU8, Ordering};

/// the `color` setting and the `--color` flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// colour unless `NO_COLOR` says otherwise.
    #[default]
    Auto,
    Never,
    Always,
}

impl When {
    pub fn parse(s: &str) -> Option<When> {
        match s.trim() {
            "auto" => Some(When::Auto),
            "never" => Some(When::Never),
            "always" => Some(When::Always),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            When::Auto => "auto",
            When::Never => "never",
            When::Always => "always",
        }
    }

    fn code(self) -> u8 {
        self as u8 + 1
    }

    fn of(code: u8) -> Option<When> {
        match code {
            1 => Some(When::Auto),
            2 => Some(When::Never),
            3 => Some(When::Always),
            _ => None,
        }
    }
}

/// the setting (the config file, the settings screen).
static SETTING: AtomicU8 = AtomicU8::new(1);
/// `--color`, 0 = not given.
static FLAG: AtomicU8 = AtomicU8::new(0);
/// `NO_COLOR` was set and not empty, read once at start.
static ENV: AtomicU8 = AtomicU8::new(0);

pub fn set_setting(w: When) {
    SETTING.store(w.code(), Ordering::Relaxed);
}

pub fn setting() -> When {
    When::of(SETTING.load(Ordering::Relaxed)).unwrap_or_default()
}

pub fn set_flag(w: When) {
    FLAG.store(w.code(), Ordering::Relaxed);
}

/// read `NO_COLOR` (once, first thing at start, before any thread): set and not empty means no colour.
/// the variable is then taken out of this process's own environment: the terminal library checks it
/// too, on its own, and would swallow every colour `--color always` or the setting asked for.
pub fn read_env() {
    let set = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    ENV.store(u8::from(set), Ordering::Relaxed);
    std::env::remove_var("NO_COLOR");
}

/// is colour on right now.
pub fn on() -> bool {
    decide(
        When::of(FLAG.load(Ordering::Relaxed)),
        setting(),
        ENV.load(Ordering::Relaxed) != 0,
    )
}

/// the one rule: the flag beats the setting, the setting beats the environment (and only `auto` asks it).
fn decide(flag: Option<When>, setting: When, no_color: bool) -> bool {
    match flag.unwrap_or(setting) {
        When::Always => true,
        When::Never => false,
        When::Auto => !no_color,
    }
}

/// the finished frame, as this run takes it: with colour off every colour is gone.
pub(crate) fn settle(buf: &mut Buffer) {
    if !on() {
        strip(buf);
    }
}

/// a picture's cells carry its id in their colour: that is the picture, not a colour.
fn is_picture(symbol: &str) -> bool {
    symbol.starts_with(crate::emote::kittycells::PLACEHOLDER)
}

/// every colour out of the frame, what it said kept as an attribute:
/// - a label (dark text on a coloured box: a badge, the plate) is reverse video;
/// - a notification row's solid fill is bold text;
/// - the gray of what was read is dim;
/// - red and yellow, what is wrong, past a limit or to watch (an error, a warning), are bold;
///
/// the zebra stripe and the black cutouts say nothing and just go.
pub(crate) fn strip(buf: &mut Buffer) {
    for cell in &mut buf.content {
        if is_picture(cell.symbol()) {
            continue;
        }
        let (fg, bg) = (cell.fg, cell.bg);
        let mut add = Modifier::empty();
        if fg == Color::Black && is_box(bg) {
            add |= Modifier::REVERSED;
        } else if is_fill(bg) {
            add |= Modifier::BOLD;
        }
        if fg == crate::palette::READ || fg == crate::palette::READ_ON_STRIPE {
            add |= Modifier::DIM;
        }
        if matches!(
            fg,
            Color::Red | Color::LightRed | Color::Yellow | Color::LightYellow
        ) {
            add |= Modifier::BOLD;
        }
        cell.fg = Color::Reset;
        cell.bg = Color::Reset;
        cell.underline_color = Color::Reset;
        cell.modifier |= add;
    }
}

/// one of the ansi colours a label sits on (not black, which is a cutout).
fn is_box(c: Color) -> bool {
    matches!(
        c,
        Color::Red
            | Color::Green
            | Color::Yellow
            | Color::Blue
            | Color::Magenta
            | Color::Cyan
            | Color::Gray
            | Color::DarkGray
            | Color::LightRed
            | Color::LightGreen
            | Color::LightYellow
            | Color::LightBlue
            | Color::LightMagenta
            | Color::LightCyan
            | Color::White
    )
}

/// a notification row's fill: the brand's dim rgb fills, not the zebra stripe.
fn is_fill(c: Color) -> bool {
    use crate::palette as p;
    [
        p::FILL_OLIVE,
        p::FILL_PURPLE,
        p::FILL_NAVY,
        p::FILL_GREEN,
        p::FILL_TEAL,
        p::FILL_RED,
    ]
    .contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    #[test]
    fn the_words_round_trip_and_nothing_else_is_a_word() {
        for w in [When::Auto, When::Never, When::Always] {
            assert_eq!(When::parse(w.as_str()), Some(w));
            assert_eq!(When::of(w.code()), Some(w));
        }
        assert_eq!(When::parse(" never "), Some(When::Never));
        assert_eq!(When::parse("off"), None);
        assert_eq!(When::parse(""), None);
        assert_eq!(When::of(0), None);
    }

    fn one(style: Style) -> ratatui::buffer::Cell {
        let mut b = Buffer::empty(Rect::new(0, 0, 1, 1));
        b.set_string(0, 0, "x", style);
        strip(&mut b);
        b.content[0].clone()
    }

    #[test]
    fn what_colour_said_moves_to_an_attribute() {
        // a label: dark text on a coloured box
        let c = one(Style::new().fg(Color::Black).bg(Color::Green));
        assert!(c.modifier.contains(Modifier::REVERSED));
        // a notification fill: bold
        let c = one(Style::new().fg(Color::White).bg(palette::FILL_OLIVE));
        assert!(c.modifier.contains(Modifier::BOLD));
        // read gray: dim; red: bold
        assert!(one(Style::new().fg(palette::READ))
            .modifier
            .contains(Modifier::DIM));
        assert!(one(Style::new().fg(Color::Red))
            .modifier
            .contains(Modifier::BOLD));
        // the zebra stripe and a black cutout say nothing
        for bg in [palette::STRIPE, Color::Black, Color::Indexed(238)] {
            let c = one(Style::new().fg(Color::White).bg(bg));
            assert_eq!(c.modifier, Modifier::empty(), "{bg:?}");
        }
        // and every one of them has no colour left
        for style in [
            Style::new().fg(Color::Red).bg(Color::Blue),
            Style::new().fg(Color::Rgb(1, 2, 3)).bg(palette::STRIPE),
            Style::new()
                .fg(Color::Indexed(9))
                .underline_color(Color::Cyan),
        ] {
            let c = one(style);
            assert_eq!(
                (c.fg, c.bg, c.underline_color),
                (Color::Reset, Color::Reset, Color::Reset)
            );
        }
    }

    #[test]
    fn an_attribute_that_was_there_stays_and_a_picture_keeps_its_id() {
        let c = one(Style::new()
            .fg(Color::Red)
            .add_modifier(Modifier::REVERSED | Modifier::CROSSED_OUT));
        assert!(c
            .modifier
            .contains(Modifier::REVERSED | Modifier::CROSSED_OUT));
        let mut b = Buffer::empty(Rect::new(0, 0, 1, 1));
        let id = Color::Rgb(0, 0, 7);
        b.set_string(
            0,
            0,
            crate::emote::kittycells::PLACEHOLDER.to_string(),
            Style::new().fg(id),
        );
        strip(&mut b);
        assert_eq!(b.content[0].fg, id);
    }

    #[test]
    fn the_flag_beats_the_setting_which_beats_the_environment() {
        use When::{Always, Auto, Never};
        assert!(
            !decide(None, Auto, true),
            "NO_COLOR with the setting on auto"
        );
        assert!(decide(None, Auto, false), "no NO_COLOR, auto: colour");
        assert!(decide(None, Always, true), "the setting beats NO_COLOR");
        assert!(!decide(None, Never, false));
        assert!(
            decide(Some(Always), Never, true),
            "the flag beats the setting"
        );
        assert!(!decide(Some(Never), Always, false));
        assert!(
            !decide(Some(Auto), Always, true),
            "the flag on auto hands it to NO_COLOR"
        );
    }

    /// every colour parameter an SGR sequence in these bytes holds (30-37, 40-47, 90-97, 100-107, 38, 48).
    fn colour_params(bytes: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(bytes);
        let mut found = Vec::new();
        let mut rest = text.as_ref();
        while let Some(i) = rest.find("\x1b[") {
            rest = &rest[i + 2..];
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ';' || c == ':'));
            let Some(end) = end else { break };
            if rest.as_bytes()[end] == b'm' {
                for p in rest[..end].split([';', ':']) {
                    if let Ok(n) = p.parse::<u16>() {
                        if matches!(n, 30..=38 | 40..=48 | 90..=97 | 100..=107) {
                            found.push(format!("{n} in ESC[{}m", &rest[..end]));
                        }
                    }
                }
            }
            rest = &rest[end..];
        }
        found
    }

    #[test]
    fn colour_params_finds_the_ones_it_should() {
        assert!(colour_params(b"\x1b[1mhi\x1b[7m\x1b[2m\x1b[39m\x1b[49m\x1b[0m").is_empty());
        assert_eq!(colour_params(b"\x1b[31m").len(), 1);
        assert_eq!(colour_params(b"\x1b[1;48;2;1;2;3m").len(), 1);
        assert_eq!(colour_params(b"\x1b[0;97;104m").len(), 2);
        assert_eq!(colour_params(b"\x1b[38:5:9m").len(), 1);
    }

    #[derive(Clone, Default)]
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// the bytes a first frame of this app writes to the terminal, colour left alone or taken out.
    fn bytes_of(app: &crate::app::App, strip_colour: bool) -> Vec<u8> {
        use ratatui::{Terminal, TerminalOptions, Viewport};
        let sink = Sink::default();
        let mut t = Terminal::with_options(
            crate::held::HeldBackend::new(sink.clone()),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, 100, 30)),
            },
        )
        .unwrap();
        t.draw(|f| {
            crate::draw::ui(f, app);
            if strip_colour {
                strip(f.buffer_mut());
            }
        })
        .unwrap();
        t.backend_mut().release().unwrap();
        let out = sink.0.lock().unwrap().clone();
        out
    }

    #[test]
    fn with_colour_off_no_screen_writes_a_colour() {
        let mut painted = 0;
        for (label, app) in &crate::conpaint::frames::cases() {
            let on = bytes_of(app, false);
            painted += usize::from(!colour_params(&on).is_empty());
            let off = bytes_of(app, true);
            assert!(!off.is_empty(), "{label}: it drew");
            let bad = colour_params(&off);
            assert!(bad.is_empty(), "{label}: colour left in the bytes: {bad:?}");
        }
        // the check can see colour: the same screens, left alone, are full of it
        assert!(
            painted > 10,
            "only {painted} of the screens wrote any colour with colour on"
        );
    }

    #[test]
    fn with_colour_off_an_event_row_and_an_error_still_read_as_what_they_are() {
        // the showcase tab holds the notification rows (live, raid, sub, gift, cheer, announce, mod…)
        let (_, app) = crate::conpaint::frames::cases().remove(0);
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        t.draw(|f| {
            crate::draw::ui(f, &app);
            strip(f.buffer_mut());
        })
        .unwrap();
        let cells = &t.backend().buffer().content;
        assert!(
            cells
                .iter()
                .any(|c| c.modifier.contains(Modifier::BOLD)
                    || c.modifier.contains(Modifier::REVERSED)),
            "the rows that were coloured are still told apart"
        );
        // the words stay: the screen is as readable as before, with nothing but the colour gone
        let text = |strip_colour: bool| {
            let mut t =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
            t.draw(|f| {
                crate::draw::ui(f, &app);
                if strip_colour {
                    strip(f.buffer_mut());
                }
            })
            .unwrap();
            t.backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol().to_string())
                .collect::<String>()
        };
        assert_eq!(text(true), text(false));
        // an error is its words, bold: red was never the only way to tell
        let (_, err) = crate::conpaint::frames::cases()
            .into_iter()
            .find(|c| c.0 == "an error in the footer")
            .unwrap();
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        t.draw(|f| {
            crate::draw::ui(f, &err);
            strip(f.buffer_mut());
        })
        .unwrap();
        let cells = &t.backend().buffer().content;
        let at = (0..cells.len() - 8)
            .find(|&i| {
                "couldn't"
                    .chars()
                    .enumerate()
                    .all(|(k, c)| cells[i + k].symbol() == c.to_string())
            })
            .expect("the error is on the screen");
        assert!(
            cells[at..at + 8]
                .iter()
                .all(|c| c.modifier.contains(Modifier::BOLD)),
            "the error stands out"
        );
    }
}
