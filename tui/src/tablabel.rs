//! a channel tab's label. a temporary tab says so in a word (`temp`), because an underline alone
//! is not drawn on a bare linux console. the name is cut before the word ever is.

use crate::layout::fit;
use crate::palette;
use heatsync_core::i18n::tr;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

/// what the number after a tab's name counts (`tab_counter=`, off by default; the site and the
/// desktop app have the same setting).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Counter {
    /// no number.
    #[default]
    Off,
    /// lines since the tab was last in front; never on the tab in front.
    Unread,
    /// how hot the room is, on any tab.
    Heat,
}

/// a busy channel must not keep widening its tab
const MAX: u32 = 999;

impl Counter {
    /// the `#` key's order.
    pub fn next(self) -> Counter {
        match self {
            Counter::Off => Counter::Unread,
            Counter::Unread => Counter::Heat,
            Counter::Heat => Counter::Off,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Counter::Off => "off",
            Counter::Unread => "unread",
            Counter::Heat => "heat",
        }
    }

    pub fn parse(s: &str) -> Option<Counter> {
        match s.trim() {
            "off" => Some(Counter::Off),
            "unread" => Some(Counter::Unread),
            "heat" => Some(Counter::Heat),
            _ => None,
        }
    }

    /// the locale key of the line the key says.
    pub fn status_key(self) -> &'static str {
        match self {
            Counter::Off => "input.status_tabnum_off",
            Counter::Unread => "input.status_tabnum_unread",
            Counter::Heat => "input.status_tabnum_heat",
        }
    }

    /// the number for one tab, empty = none (a cold tab shows nothing). `unread` = lines unseen,
    /// `heat` = the room's heat.
    pub fn text(self, active: bool, unread: u32, heat: f64) -> String {
        let n = match self {
            Counter::Off => return String::new(),
            Counter::Unread if active => 0,
            Counter::Unread => unread,
            Counter::Heat => heat.round() as u32,
        };
        match n {
            0 => String::new(),
            n if n > MAX => format!("{MAX}+"),
            n => n.to_string(),
        }
    }
}

/// what a tab is called and how it stands.
pub(crate) struct Label<'a> {
    pub name: &'a str,
    /// `·tw` (tab bar) or empty (tab column).
    pub mid: &'a str,
    /// `+2` on a merged tab.
    pub plus: &'a str,
    /// the number after the name (`Counter::text`), empty = none.
    pub count: &'a str,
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
    let sep = if l.count.is_empty() { "" } else { " " };
    let post = format!("{}{}{sep}{}", l.mid, l.plus, l.count);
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
            count: "12",
            temp,
        }
    }

    #[test]
    fn the_default_label_has_no_number_and_no_double_space() {
        assert_eq!(Counter::default(), Counter::Off);
        let s = Style::default();
        let n = Counter::default().text(false, 7, 12.0);
        let mut x = l("xqc", false);
        x.count = &n;
        assert_eq!(flat(&spans(&x, None, s, s)), " xqc+1 ");
        x.temp = true;
        assert_eq!(flat(&spans(&x, None, s, s)), " xqc+1 temp ");
        x.plus = "";
        assert_eq!(flat(&spans(&x, None, s, s)), " xqc temp ");
    }

    #[test]
    fn unread_shows_when_there_is_some_never_in_front_and_caps() {
        let u = Counter::Unread;
        assert_eq!(u.text(false, 0, 9.0), "");
        assert_eq!(u.text(false, 3, 9.0), "3");
        assert_eq!(u.text(true, 3, 9.0), "", "never on the tab in front");
        assert_eq!(u.text(false, 5000, 9.0), "999+");
    }

    #[test]
    fn heat_is_todays_number_on_every_tab() {
        assert_eq!(Counter::Heat.text(true, 0, 12.4), "12");
        assert_eq!(Counter::Heat.text(false, 0, 12.6), "13");
        assert_eq!(
            Counter::Heat.text(false, 0, 0.3),
            "",
            "a cold tab shows nothing"
        );
    }

    #[test]
    fn the_key_cycles_off_unread_heat() {
        let c = Counter::Off;
        assert_eq!(c.next(), Counter::Unread);
        assert_eq!(c.next().next(), Counter::Heat);
        assert_eq!(c.next().next().next(), Counter::Off);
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
