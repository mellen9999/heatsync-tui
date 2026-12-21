//! how a link in chat text looks: blue + underlined, so it reads as something `o` opens.
//!
//! - plain row: palette blue, underlined.
//! - filled row (a notice, a for-you line): white + underlined, never blue on a fill.
//! - linux console: the underline attr eats the foreground there, so no underline;
//!   blue is the bright one (plain blue 4 is near-black on fbcon and unreadable on a
//!   stripe), and a filled row keeps white.

use ratatui::style::{Color, Modifier, Style};

/// the style a link word wears.
pub(crate) fn style(base: Style, filled: bool, console: bool) -> Style {
    let fg = if filled {
        Color::White
    } else if console {
        Color::LightBlue
    } else {
        Color::Blue
    };
    let s = base.fg(fg);
    if console && !crate::conglyph::LINK_UNDERLINE {
        s
    } else {
        s.add_modifier(Modifier::UNDERLINED)
    }
}

/// is this word a link `o` would open?
pub(crate) fn is_link(word: &str) -> bool {
    !heatsync_core::links::find(word).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blue_and_underlined_on_a_plain_row() {
        let s = style(Style::new(), false, false);
        assert_eq!(s.fg, Some(Color::Blue));
        assert!(s.add_modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn white_underlined_on_a_filled_row() {
        let s = style(Style::new(), true, false);
        assert_eq!(s.fg, Some(Color::White));
        assert!(s.add_modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn the_console_gets_bright_blue_and_no_underline() {
        let s = style(Style::new(), false, true);
        assert_eq!(s.fg, Some(Color::LightBlue));
        assert!(!s.add_modifier.contains(Modifier::UNDERLINED));
        let f = style(Style::new(), true, true);
        assert_eq!(f.fg, Some(Color::White));
        assert!(!f.add_modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn only_links_count() {
        assert!(is_link("https://example.com/a"));
        assert!(!is_link("hello"));
    }
}
