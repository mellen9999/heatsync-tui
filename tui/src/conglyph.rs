//! the linux console's glyphs: ONE table. a console font is 256 or 512 glyphs and has none of the marks
//! the app draws (`▏ ▌ ★ ↪ ▸ ◇ ⚑ ● ❯ ✓ ✗` are in no font the kernel ships, and `▌` is missing in terminus);
//! where a font lacks a glyph the kernel draws a placeholder box instead, so a line read `u# hello`.
//! on the console (bare, or the console seen through tmux: `zebra::console`) every one becomes a plain
//! ascii mark of the same width, so a line never moves, and each keeps its own colour. only `░ █ ■ │ · ↑ ↓ → »` are
//! in every font and are left alone.
//!
//! the name marks: after a name `:` is a line, `|` (yellow) is their first line since you opened the app,
//! `@` (blue) is a line that said your name. the flame is an `H` (a picture where the console draws pictures, the `H`
//! holding its place: layout/emojislot.rs), a heat bar is `=`, links are not underlined
//! (the underline eats the colour on the console, so a link is its blue alone).
//!
//! the text underneath is never touched: copy, search and sending read the message, not the screen.

use ratatui::buffer::Buffer;

/// what the heatsync flame is on the console where no picture draws it (the colour emoji is two cells: `H` and a space).
pub(crate) const FLAME: &str = "H";
/// what every level of a heat bar is on the console; its colour says how hot.
pub(crate) const HEAT_BAR: char = '=';
/// does a link keep its underline on the console? no: fbcon draws the underline in the foreground and eats it.
pub(crate) const LINK_UNDERLINE: bool = false;

/// each glyph the fonts lack and the one ascii character that stands in for it. one cell each.
const TABLE: &[(char, char)] = &[
    // the name marks: a first line keeps the plain `:` and says so by its yellow alone (a `|` after
    // nearly every name once the app opens read as noise); a line that said your name is `@`
    ('▏', ':'),
    ('▌', '@'),
    // event marks and badges
    ('★', '*'),
    ('✦', '+'),
    ('✧', '+'),
    ('✪', '*'),
    ('⚑', '!'),
    ('◆', '+'),
    ('◇', 'o'),
    ('◈', '+'),
    ('◊', 'o'),
    ('♥', '*'),
    ('♦', '+'),
    ('▲', '^'),
    ('●', '*'),
    ('○', 'o'),
    ('≈', '~'),
    // chrome
    ('↪', '>'),
    ('▸', '>'),
    ('▾', 'v'),
    ('❯', '>'),
    ('✓', '+'),
    ('✗', 'x'),
    ('×', 'x'),
    ('…', '~'),
];

/// the ascii stand-in for a glyph the console fonts lack; `None` = draw it as it is.
pub(crate) fn plain(c: char) -> Option<char> {
    TABLE.iter().find(|(g, _)| *g == c).map(|(_, a)| *a)
}

/// the whole console frame pass, in its order: the glyphs the fonts lack, then the emoji they cannot draw,
/// then the colours (which fold last, over the final text).
pub(crate) fn console_frame(buf: &mut Buffer) {
    settle(buf);
    crate::conemoji::stand_in(buf);
    crate::conpaint::settle_in(buf, crate::conpal::tier());
}

/// on the finished console frame, before its colours are settled: every cell holding one of the table's
/// glyphs shows its stand-in instead. a cell is one glyph or a longer cluster (an emoji), and only the
/// lone glyph is swapped.
pub(crate) fn settle(buf: &mut Buffer) {
    for cell in &mut buf.content {
        let mut it = cell.symbol().chars();
        if let (Some(c), None) = (it.next(), it.next()) {
            if let Some(a) = plain(c) {
                let mut b = [0; 4];
                cell.set_symbol(a.encode_utf8(&mut b));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;
    use ratatui::style::{Color, Style};
    use unicode_width::UnicodeWidthChar;

    /// glyphs every console font has, drawn as they are.
    const SAFE: &str = "░█■│·↑↓→»";

    #[test]
    fn every_stand_in_is_one_ascii_cell_so_no_line_moves() {
        for (g, a) in TABLE {
            assert!(a.is_ascii() && !a.is_control(), "{g} -> {a:?}");
            assert_eq!(a.width(), Some(1), "{g}");
            assert_eq!(g.width(), Some(1), "{g} is not one cell wide");
        }
        let mut seen = std::collections::BTreeSet::new();
        assert!(
            TABLE.iter().all(|(g, _)| seen.insert(g)),
            "a glyph is in the table twice"
        );
    }

    #[test]
    fn a_first_line_is_a_plain_colon_on_the_console_and_a_ping_stands_apart() {
        let after = |g| plain(g).unwrap();
        // the first-line mark is told by its yellow (layout draws it in palette::WARN), not its shape
        assert_eq!([after('▏'), after('▌')], [':', '@']);
    }

    #[test]
    fn a_frame_loses_every_glyph_the_fonts_lack_and_keeps_its_colours() {
        let all: String = TABLE.iter().map(|(g, _)| *g).collect();
        let mut buf = Buffer::empty(Rect::new(0, 0, all.chars().count() as u16, 1));
        let st = Style::new().fg(Color::Yellow).bg(Color::Blue);
        buf.set_string(0, 0, &all, st);
        let safe = format!("{SAFE}é");
        let mut keep = Buffer::empty(Rect::new(0, 0, 16, 1));
        keep.set_string(0, 0, &safe, st);
        settle(&mut buf);
        settle(&mut keep);
        let got: String = buf.content.iter().map(|c| c.symbol()).collect();
        let want: String = TABLE.iter().map(|(_, a)| *a).collect();
        assert_eq!(got, want);
        assert!(
            buf.content
                .iter()
                .all(|c| c.fg == Color::Yellow && c.bg == Color::Blue),
            "colours kept"
        );
        let kept: String = keep.content.iter().map(|c| c.symbol()).collect();
        assert_eq!(kept.trim_end(), safe, "safe glyphs and letters are left");
    }

    #[test]
    fn an_emoji_cluster_is_not_a_glyph_to_swap() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        buf.set_string(0, 0, "♥\u{fe0f}", Style::new());
        let before = buf.clone();
        settle(&mut buf);
        assert_eq!(buf, before);
    }

    /// the chat view's own glyphs, read from the source of the files that draw them: any non-ascii
    /// character in their code must be in the table or be one every font has. a new mark added to the
    /// app without a stand-in fails here, not on someone's console.
    #[test]
    fn every_glyph_the_chat_view_draws_has_a_stand_in_or_is_safe() {
        let files = [
            ("layout", include_str!("./layout.rs")),
            ("palette", include_str!("./palette.rs")),
            ("draw", include_str!("./draw.rs")),
            ("streamrow", include_str!("./streamrow.rs")),
            ("runrow", include_str!("./runrow.rs")),
            ("userheat", include_str!("./userheat.rs")),
            ("tablabel", include_str!("./tablabel.rs")),
            ("picker", include_str!("./picker.rs")),
            ("sendmark", include_str!("./sendmark.rs")),
            ("fill", include_str!("./fill.rs")),
        ];
        // heat bar levels are partial blocks: the console draws `HEAT_BAR` for every one
        let ok = |c: char| {
            c.is_ascii()
                || SAFE.contains(c)
                || plain(c).is_some()
                || ('\u{2581}'..='\u{258f}').contains(&c)
                // a dash and a quote are in every console font
                || matches!(c, '—' | '–' | '’' | '“' | '”' | 'é')
        };
        let mut bad = Vec::new();
        // the badge catalogue's glyphs (in core, beside the crate when published, so read from the list)
        bad.extend(
            heatsync_core::hsbadge::BADGES
                .iter()
                .filter(|b| !ok(b.glyph))
                .map(|b| format!("badge {}: {}", b.id, b.glyph)),
        );
        for (name, src) in files {
            // the code, not its tests: a test's text is not drawn
            let code = src.split("#[cfg(test)]").next().unwrap_or(src);
            for line in code.lines() {
                let line = line.trim_start();
                if line.starts_with("//") {
                    continue;
                }
                let line = line.split(" // ").next().unwrap_or(line);
                bad.extend(
                    line.chars()
                        .filter(|c| !ok(*c))
                        .map(|c| format!("{name}: {c} U+{:04X}", c as u32)),
                );
            }
        }
        bad.sort();
        bad.dedup();
        assert!(bad.is_empty(), "no console stand-in: {bad:#?}");
    }
    /// a real frame of the app: a first line, a line that pinged, a reply, a sub event, a live dot. the
    /// console pass leaves none of the glyphs the fonts lack, and the name marks read `|` and `@`.
    #[test]
    fn a_drawn_console_frame_writes_none_of_the_missing_glyphs() {
        use heatsync_core::{Note, NoteKind, Platform};
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let mut a = crate::special::tests::app();
        a.me = vec!["me".into()];
        let line = |user: &str, text: &str| {
            let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", user, text, 1);
            m.extra.send = None;
            m
        };
        let mut first = line("amy", "hello");
        first.extra.session_first = true;
        let ping = line("bob", "hey @me");
        let mut reply = line("cat", "yes");
        reply.reply_to = Some("amy".into());
        reply.extra.reply_text = "hello".into();
        let mut sub = line("dan", "");
        sub.note = Some(Note {
            kind: NoteKind::Sub,
            what: "subscribed".into(),
        });
        for m in [first, ping, reply, sub] {
            a.channels[0].record(m, 1);
        }
        a.focus = 0;
        let mut t = Terminal::new(TestBackend::new(60, 12)).unwrap();
        t.draw(|f| crate::draw::ui(f, &a)).unwrap();
        let mut buf = t.backend().buffer().clone();
        let raw: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(
            raw.contains('▏') && raw.contains('★'),
            "the frame draws them: {raw}"
        );
        console_frame(&mut buf);
        let rows: Vec<String> = (0..12)
            .map(|y| (0..60).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        let text = rows.join("\n");
        let left: Vec<char> = TABLE
            .iter()
            .map(|(g, _)| *g)
            .filter(|g| text.contains(*g))
            .collect();
        assert!(left.is_empty(), "still drawn: {left:?}\n{text}");
        assert!(text.contains("amy: hello"), "{text}");
        assert!(text.contains("bob@ hey"), "{text}");
        assert!(text.contains("* dan"), "{text}");
    }
}
