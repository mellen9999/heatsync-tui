//! a channel tab's label. a temporary tab says so in a word (`temp`), because an underline alone
//! is not drawn on a bare linux console. the name is cut before the word ever is.

use crate::layout::fit;
use crate::palette;
use heatsync_core::i18n::tr;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

/// what a tab is called and how it stands.
pub(crate) struct Label<'a> {
    pub name: &'a str,
    /// `·tw` (tab bar) or empty (tab column).
    pub mid: &'a str,
    /// `+2` on a merged tab.
    pub plus: &'a str,
    pub heat: f64,
    pub temp: bool,
}

/// the look of the `temp` word: inside the active (reversed) tab it is part of the label; on any
/// other it is the dim grey, still underlined like the rest of a temp tab.
pub(crate) fn word_style(active: bool, tab: Style) -> Style {
    if active {
        tab
    } else {
        palette::DIM_TAG.add_modifier(Modifier::UNDERLINED)
    }
}

/// the label as spans; `width` = the room the tab has (the column), None = as long as it needs.
pub(crate) fn spans(l: &Label, width: Option<u16>, tab: Style, word: Style) -> Vec<Span<'static>> {
    let post = format!("{}{} {:.0}", l.mid, l.plus, l.heat);
    if !l.temp {
        let all = format!(" {}{post} ", l.name);
        return vec![Span::styled(
            width.map_or(all.clone(), |w| fit(all, w)),
            tab,
        )];
    }
    let word_txt = format!(" {}", tr("tab.temp"));
    let name = match width {
        Some(w) => {
            let fixed = 1 + post.width() + word_txt.width() + 1;
            let room = (w as usize).saturating_sub(fixed).max(1);
            // fit keeps one cell back for its cut mark, so ask for one more
            fit(l.name.to_string(), room as u16 + 1)
        }
        None => l.name.to_string(),
    };
    vec![
        Span::styled(format!(" {name}{post}"), tab),
        Span::styled(word_txt, word),
        Span::styled(" ", tab),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(s: &[Span]) -> String {
        s.iter().map(|s| s.content.as_ref()).collect()
    }

    fn l(name: &str, temp: bool) -> Label<'_> {
        Label {
            name,
            mid: "",
            plus: "+1",
            heat: 12.0,
            temp,
        }
    }

    #[test]
    fn a_temp_tab_says_temp_and_a_saved_one_does_not() {
        let s = Style::default();
        assert_eq!(flat(&spans(&l("xqc", true), None, s, s)), " xqc+1 12 temp ");
        assert_eq!(flat(&spans(&l("xqc", false), None, s, s)), " xqc+1 12 ");
    }

    #[test]
    fn a_narrow_column_cuts_the_name_never_the_word() {
        let s = Style::default();
        for w in 14..=20u16 {
            let t = flat(&spans(&l("averyveryverylongname", true), Some(w), s, s));
            assert!(t.trim_end().ends_with("temp"), "{w}: {t:?}");
            assert!(t.width() <= w as usize, "{w}: {t:?}");
        }
    }

    #[test]
    fn the_word_is_dim_off_the_active_tab_and_the_tabs_own_look_on_it() {
        let tab = palette::TAG;
        assert_eq!(word_style(true, tab), tab);
        let off = word_style(false, tab);
        assert_eq!(off.fg, palette::DIM_TAG.fg);
        assert!(off.add_modifier.contains(Modifier::UNDERLINED));
    }
}
