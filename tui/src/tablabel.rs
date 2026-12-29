//! a channel tab's label: its name and the optional counter. a merged tab is its first channel's name alone. no platform
//! letter: the desktop app's tab is the name alone.

use crate::layout::fit;
use ratatui::style::Style;
use ratatui::text::Span;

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
    /// the number after the name (`Counter::text`), empty = none.
    pub count: &'a str,
    /// one of the tab's channels is live: a `●` just after the tab.
    pub live: bool,
}

/// a channel's name as its tab draws it: lowercase, whatever case it was kept in (a youtube channel's own name, a
/// saved one). drawn that way here only; the name the tab keeps is never rewritten
pub(crate) fn shown(name: &str) -> String {
    name.to_lowercase()
}

/// the label as spans; `width` = the room the tab has (the column), None = as long as it needs.
pub(crate) fn spans(l: &Label, width: Option<u16>, tab: Style) -> Vec<Span<'static>> {
    let sep = if l.count.is_empty() { "" } else { " " };
    let all = format!(" {}{sep}{} ", shown(l.name), l.count);
    if !l.live {
        return vec![Span::styled(
            width.map_or(all.clone(), |w| fit(all, w)),
            tab,
        )];
    }
    // the live mark sits just after the tab, outside its colours: red is live (the on-air light), and
    // the glyph says it with no colour at all
    let width = width.map(|w| w.saturating_sub(1));
    vec![
        Span::styled(width.map_or(all.clone(), |w| fit(all, w)), tab),
        Span::styled(LIVE, crate::palette::LIVE),
    ]
}

/// the chat's speed for the end of a horizontal tab bar: `237/m` in yellow, flush right. None when
/// the room is quiet (`lines` = 0) or when it does not fit beside the tabs: the tabs, `used` columns
/// of the `width`, always win, so the speed is the first thing dropped.
pub(crate) fn rate(lines: u32, used: usize, width: usize) -> Option<(Span<'static>, u16)> {
    let text = heatsync_core::rate::label(lines);
    let w = unicode_width::UnicodeWidthStr::width(text.as_str());
    (w > 0 && used + w <= width).then(|| (Span::styled(text, crate::palette::WARN), w as u16))
}

/// the live mark.
pub(crate) const LIVE: &str = "\u{25cf}";

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    fn flat(s: &[Span]) -> String {
        s.iter().map(|s| s.content.as_ref()).collect()
    }

    fn l(name: &str) -> Label<'_> {
        Label {
            name,
            count: "12",
            live: false,
        }
    }

    #[test]
    fn the_default_label_has_no_number_and_no_double_space() {
        assert_eq!(Counter::default(), Counter::Off);
        let s = Style::default();
        let n = Counter::default().text(false, 7, 12.0);
        let mut x = l("x_7");
        x.count = &n;
        assert_eq!(flat(&spans(&x, None, s)), " x_7 ");
    }

    #[test]
    fn a_name_draws_lowercase_and_is_kept_as_it_was() {
        let s = Style::default();
        let mut x = l("DrDisrespect");
        x.count = "";
        assert_eq!(flat(&spans(&x, None, s)), " drdisrespect ");
        assert_eq!(
            flat(&spans(&l("Dr Disrespect"), None, s)),
            " dr disrespect 12 "
        );
        assert_eq!(flat(&spans(&l("ÄÖ_Ñame"), None, s)), " äö_ñame 12 ");
        assert_eq!(x.name, "DrDisrespect");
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
    fn a_live_tab_wears_the_mark_after_it_and_still_fits_its_column() {
        let s = Style::default();
        let mut x = l("x_7");
        x.live = true;
        let sp = spans(&x, None, s);
        assert_eq!(flat(&sp), " x_7 12 \u{25cf}");
        assert_eq!(
            sp[1].style,
            crate::palette::LIVE,
            "outside the tab's own colours"
        );
        for w in 8..=20u16 {
            let mut y = l("averyveryverylongname");
            y.live = true;
            let t = flat(&spans(&y, Some(w), s));
            assert!(
                t.width() <= w as usize && t.ends_with('\u{25cf}'),
                "{w}: {t:?}"
            );
        }
    }

    #[test]
    fn a_narrow_column_cuts_the_name() {
        let s = Style::default();
        for w in 8..=20u16 {
            let t = flat(&spans(&l("averyveryverylongname"), Some(w), s));
            assert!(t.width() <= w as usize, "{w}: {t:?}");
        }
    }
}
