//! colour depth, settled on the finished frame (the console tier has `conpaint` instead).
//! the palette's exact rgb (stripe, fills, read gray, twitch) is only sent as 24-bit on a
//! truecolor terminal; anywhere else it becomes the nearest xterm-256 index, because a
//! terminal that can't parse `38;2` turns the escape into garbage. one pass, one place.

use crate::layout::nearest_256;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

fn lower(c: Color) -> Color {
    if let Color::Rgb(r, g, b) = c {
        Color::Indexed(nearest_256(r, g, b))
    } else {
        c
    }
}

/// one colour as `settle` will leave it: for what is written outside the frame's cells (a picture's
/// background), which must be the very colour the cell around it ends up with.
pub(crate) fn lowered(c: Color, truecolor: bool) -> Color {
    if truecolor {
        c
    } else {
        lower(c)
    }
}

/// a frame as this terminal takes it: untouched on truecolor, else every rgb lowered.
pub(crate) fn settle(buf: &mut Buffer, truecolor: bool) {
    if truecolor {
        return;
    }
    for cell in &mut buf.content {
        // a kitty picture's cell carries the picture's id in its colour: exact, whatever the terminal
        if !cell
            .symbol()
            .starts_with(crate::emote::kittycells::PLACEHOLDER)
        {
            cell.fg = lower(cell.fg);
        }
        cell.bg = lower(cell.bg);
        cell.underline_color = lower(cell.underline_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    /// every non-ansi colour the palette names, as fg and as bg.
    fn frame() -> Buffer {
        let all = [
            palette::READ,
            palette::TWITCH,
            palette::FILL_OLIVE,
            palette::FILL_STREAM,
            palette::FILL_PURPLE,
            palette::FILL_NAVY,
            palette::FILL_GREEN,
            palette::FILL_TEAL,
            palette::FILL_RED,
            palette::STRIPE,
            palette::HS_ORANGE,
        ];
        let mut buf = Buffer::empty(Rect::new(0, 0, all.len() as u16, 1));
        for (i, c) in all.iter().enumerate() {
            buf.set_style(Rect::new(i as u16, 0, 1, 1), Style::new().fg(*c).bg(*c));
        }
        buf
    }

    #[test]
    fn truecolor_keeps_the_exact_rgb() {
        let (mut got, want) = (frame(), frame());
        settle(&mut got, true);
        assert_eq!(got, want);
        assert!(matches!(got.content[0].fg, Color::Rgb(128, 128, 128)));
    }

    #[test]
    fn a_kitty_picture_keeps_its_exact_id_colour_on_a_256_terminal() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
        buf.cell_mut((0, 0))
            .unwrap()
            .set_symbol("\u{10EEEE}\u{305}\u{305}\u{305}")
            .set_fg(Color::Rgb(12, 34, 56));
        buf.cell_mut((1, 0)).unwrap().set_fg(Color::Rgb(12, 34, 56));
        settle(&mut buf, false);
        assert_eq!(buf.content[0].fg, Color::Rgb(12, 34, 56));
        assert!(matches!(buf.content[1].fg, Color::Indexed(_)));
    }

    #[test]
    fn a_256_terminal_never_gets_a_24_bit_escape() {
        let mut buf = frame();
        settle(&mut buf, false);
        for c in &buf.content {
            assert!(matches!(c.fg, Color::Indexed(_)), "{:?}", c.fg);
            assert!(matches!(c.bg, Color::Indexed(_)), "{:?}", c.bg);
        }
        // the stripe is 238, the one zebra.rs already writes for non-truecolor
        assert_eq!(buf.content[8].bg, Color::Indexed(238));
        assert_eq!(buf.content[0].fg, Color::Indexed(244));
    }

    #[test]
    fn a_colour_written_outside_the_cells_is_lowered_the_way_the_cells_are() {
        let c = Color::Rgb(95, 0, 0);
        assert_eq!(lowered(c, true), c);
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.set_style(Rect::new(0, 0, 1, 1), Style::new().bg(c));
        settle(&mut buf, false);
        assert_eq!(lowered(c, false), buf.content[0].bg);
        assert!(matches!(lowered(c, false), Color::Indexed(_)));
    }

    #[test]
    fn ansi_names_are_left_alone() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.set_style(
            Rect::new(0, 0, 1, 1),
            Style::new().fg(Color::Red).bg(Color::Indexed(5)),
        );
        settle(&mut buf, false);
        assert_eq!(buf.content[0].fg, Color::Red);
        assert_eq!(buf.content[0].bg, Color::Indexed(5));
    }

    /// raw `Color::Rgb(` in non-test code lives only where it is lowered or folded:
    /// palette (the consts), layout (name colours, already gated), paintruns (a painted name, cut for the depth it is asked for), conpaint (the
    /// console fold), kittycells (a picture's id, exact on purpose: `settle` leaves it alone). a new one
    /// anywhere else would bypass the depth gate's claim.
    #[test]
    fn no_raw_rgb_outside_the_gated_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![dir];
        let mut seen = Vec::new();
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if !name.ends_with(".rs") || name.contains("tests") {
                    continue;
                }
                let src = std::fs::read_to_string(&p).unwrap();
                let code = src.split("#[cfg(test)]").next().unwrap();
                if code.contains("Color::Rgb(")
                    && !matches!(
                        name.trim_end_matches(".rs"),
                        "palette"
                            | "layout"
                            | "conpaint"
                            | "slots"
                            | "depth"
                            | "kittycells"
                            | "paintruns"
                    )
                {
                    seen.push(name);
                }
            }
        }
        assert!(
            seen.is_empty(),
            "raw Color::Rgb( outside the gated files: {seen:?}"
        );
    }
}
