//! filled notification rows: which dim fill a line wears, and painting it.
//! olive = stream notes (offline, hype, polls), stream = went live / switched, purple = new people, navy = support, green = mod anniversaries, teal = channel
//! points + the broadcaster's voice, red = aimed at you. the fill is the dim
//! twin of the row's meaning; body text goes white and the name sits on a black
//! cutout. a filled row is never zebra-striped (see zebra.rs): it keeps its turn in
//! the pattern and wears its fill instead.

use crate::palette;
use crate::streamrow;
use heatsync_core::{Message, NoteKind};
use ratatui::style::{Color, Modifier, Style};

pub(crate) use crate::palette::Fill;

/// the fill this line wears, if any. a line aimed at you outranks the rest. `first` is the first-message
/// switch: off, a first message is a plain line (no purple, as on the extension and the desktop app).
pub(crate) fn of(m: &Message, pinged: bool, first: bool) -> Option<Fill> {
    if m.gone.is_some() {
        return None;
    }
    if pinged {
        return Some(Fill::Red);
    }
    // a highlight rule: the dim twin of its colour (the for-you red above still wins)
    if heatsync_core::filter::marked(m) {
        return Some(Fill::of_ink(heatsync_core::filter::mark_ink(m.extra.look)));
    }
    if streamrow::is_row(m) {
        // went live and switched wear the stream fill; the offline row stays olive
        return Some(
            if m.note.as_ref().is_some_and(|n| n.kind != NoteKind::Offline) {
                Fill::Stream
            } else {
                Fill::Olive
            },
        );
    }
    // a twitch line that carried bits is a said line with its art, as the site draws it: no fill. kick's kicks and
    // a youtube super chat are the paid rows of their rooms (no bits on them) and stay navy
    let cheered = m.extra.bits > 0;
    if let Some(n) = m
        .note
        .as_ref()
        .filter(|n| !(cheered && n.kind == NoteKind::Cheer))
    {
        use NoteKind as K;
        return match n.kind {
            K::Live | K::Category => Some(Fill::Stream),
            K::Offline | K::Hype | K::Emotes | K::Shout => Some(Fill::Olive),
            K::Raid | K::Ritual => Some(Fill::Purple),
            K::Sub | K::Gift | K::Cheer | K::Streak | K::Milestone | K::Charity => Some(Fill::Navy),
            K::ModAnniv => Some(Fill::Green),
            K::Redeem | K::Announce(_) => Some(Fill::Teal),
            K::Notice | K::Quiet | K::Spike | K::Mod | K::Mode => None,
        };
    }
    if first && m.extra.first {
        return Some(Fill::Purple);
    }
    m.extra.highlight.then_some(Fill::Teal)
}

/// paint every row of a laid-out line: background on the whole row, gray text
/// lifted to white (body text is white on a fill). on the linux console every span
/// is bold: fbcon draws bold as the bright colour, and the dim fill folds to a
/// console colour that an unbright label (yellow on olive, cyan on teal) equals.
pub(crate) fn paint(rows: &mut [crate::layout::RowPlan], f: Fill, console: bool) {
    for r in rows {
        r.line.style = r.line.style.bg(f.bg());
        for sp in &mut r.line.spans {
            if console {
                sp.style = sp.style.add_modifier(Modifier::BOLD);
            }
            if sp.style.fg == Some(palette::READ) {
                sp.style = sp.style.fg(Color::White);
            }
        }
    }
}

/// the name's cutout: black behind the name so it reads on any fill.
pub(crate) fn cutout(s: Style) -> Style {
    s.bg(Color::Black)
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::{Note, Platform};

    /// the fill with the first-message switch on
    fn of(m: &Message, pinged: bool) -> Option<Fill> {
        super::of(m, pinged, true)
    }
    use ratatui::text::Span;

    fn msg() -> Message {
        Message {
            platform: Platform::Twitch,
            user: "u".into(),
            text: "hi".into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            heat: 0.0,
            uid: None,
            tags: Vec::new(),
        }
    }

    fn note(k: NoteKind) -> Message {
        let mut m = msg();
        m.note = Some(Note {
            kind: k,
            what: "x".into(),
        });
        m
    }

    #[test]
    fn a_cheered_line_stays_plain_and_a_paid_row_stays_navy() {
        // twitch bits: the site draws the line with its cheer art and no fill
        let mut cheer = note(NoteKind::Cheer);
        cheer.extra.bits = 100;
        assert_eq!(of(&cheer, false), None);
        // the paid rows of kick and youtube carry no bits: still navy
        let mut kicks = note(NoteKind::Cheer);
        kicks.platform = Platform::Kick;
        assert_eq!(of(&kicks, false), Some(Fill::Navy));
        // a first message that cheered keeps its purple
        cheer.extra.first = true;
        assert_eq!(of(&cheer, false), Some(Fill::Purple));
        // the first-message switch off: it is a plain line again, and a ping still reds it
        assert_eq!(super::of(&cheer, false, false), None);
        assert_eq!(super::of(&cheer, true, false), Some(Fill::Red));
    }

    #[test]
    fn each_family_wears_its_dim_twin() {
        assert_eq!(of(&note(NoteKind::Live), false), Some(Fill::Stream));
        assert_eq!(of(&note(NoteKind::Offline), false), Some(Fill::Olive));
        assert_eq!(of(&note(NoteKind::Raid), false), Some(Fill::Purple));
        assert_eq!(of(&note(NoteKind::Sub), false), Some(Fill::Navy));
        assert_eq!(of(&note(NoteKind::Cheer), false), Some(Fill::Navy));
        assert_eq!(of(&note(NoteKind::ModAnniv), false), Some(Fill::Green));
        assert_eq!(of(&note(NoteKind::Redeem), false), Some(Fill::Teal));
        assert_eq!(
            of(&note(NoteKind::Announce(heatsync_core::Tint::Plain)), false),
            Some(Fill::Teal)
        );
        assert_eq!(
            of(&note(NoteKind::Mod), false),
            None,
            "mod actions stay plain"
        );
        let mut first = msg();
        first.extra.first = true;
        assert_eq!(of(&first, false), Some(Fill::Purple));
        assert_eq!(of(&msg(), false), None, "plain chat never gets a fill");
    }

    #[test]
    fn a_went_live_row_is_the_stream_fill_with_a_green_dot_and_words_and_a_switched_row_the_same_in_cyan(
    ) {
        for (k, ink) in [
            (NoteKind::Live, Color::Green),
            (NoteKind::Category, Color::Cyan),
        ] {
            let named = note(k);
            assert!(streamrow::is_row(&named));
            assert_eq!(of(&named, false), Some(Fill::Stream), "{k:?}");
            let (words, style) = streamrow::parts(named.note.as_ref().unwrap());
            assert!(words.starts_with("● "), "{words}");
            assert_eq!(style.fg, Some(ink), "{k:?}");
            // a row with no name still wears the fill and its dot
            let mut nameless = note(k);
            nameless.user = String::new();
            assert_eq!(of(&nameless, false), Some(Fill::Stream), "{k:?} nameless");
            assert_eq!(palette::note(k), ("●", Style::new().fg(ink)), "{k:?}");
        }
    }

    #[test]
    fn a_new_chatters_ritual_is_purple_and_a_hype_train_is_olive() {
        assert_eq!(of(&note(NoteKind::Ritual), false), Some(Fill::Purple));
        assert_eq!(of(&note(NoteKind::Hype), false), Some(Fill::Olive));
        assert_eq!(
            of(&note(NoteKind::Shout), false),
            Some(Fill::Olive),
            "a shoutout is a stream event"
        );
        assert_eq!(
            of(&note(NoteKind::Spike), false),
            None,
            "a heat spike stays plain"
        );
    }

    fn rows_of(spans: Vec<Span<'static>>) -> Vec<crate::layout::RowPlan> {
        vec![crate::layout::RowPlan {
            line: ratatui::text::Line::from(spans),
            places: Vec::new(),
            h: 1,
        }]
    }

    #[test]
    fn on_the_console_every_span_of_a_filled_row_is_bold_elsewhere_nothing_changes() {
        let spans = || {
            vec![
                Span::styled("◆ switched —", Style::new().fg(Color::Yellow)),
                Span::styled("◈", Style::new().fg(Color::Cyan)),
                Span::raw("body"),
            ]
        };
        let mut con = rows_of(spans());
        paint(&mut con, Fill::Olive, true);
        for sp in &con[0].line.spans {
            assert!(sp.style.add_modifier.contains(Modifier::BOLD), "{sp:?}");
        }
        assert_eq!(con[0].line.spans[0].style.fg, Some(Color::Yellow));
        let mut plain = rows_of(spans());
        paint(&mut plain, Fill::Olive, false);
        assert!(plain[0]
            .line
            .spans
            .iter()
            .all(|s| !s.style.add_modifier.contains(Modifier::BOLD)));
    }

    /// the linux console's 8 colours (0-7); bold fg is the bright twin (8-15).
    const CONSOLE: [(u8, u8, u8); 8] = [
        (0, 0, 0),
        (170, 0, 0),
        (0, 170, 0),
        (170, 85, 0),
        (0, 0, 170),
        (170, 0, 170),
        (0, 170, 170),
        (170, 170, 170),
    ];

    fn console_index(c: (u8, u8, u8)) -> usize {
        let d = |k: &(u8, u8, u8)| {
            let sq = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
            sq(k.0, c.0) + sq(k.1, c.1) + sq(k.2, c.2)
        };
        (0..8).min_by_key(|&i| d(&CONSOLE[i])).unwrap()
    }

    #[test]
    fn an_unbright_label_equals_its_own_fill_on_the_console_and_bold_cannot() {
        // olive folds to console 3 (brown), the same cell yellow (3) is: invisible.
        // cyan (6) is the teal fill's fold. bold lifts the fg to 8+i, never equal.
        assert_eq!(console_index((128, 128, 0)), 3);
        assert_eq!(console_index((0, 128, 128)), 6);
        for fill in [
            (128, 128, 0),
            (0, 128, 128),
            (128, 0, 128),
            (0, 0, 128),
            (0, 128, 0),
        ] {
            assert!(
                console_index(fill) < 8,
                "a fill is a dim console colour, bold fg is 8+"
            );
        }
    }

    #[test]
    fn aimed_at_you_is_red_and_beats_the_rest() {
        let mut first = msg();
        first.extra.first = true;
        assert_eq!(of(&first, true), Some(Fill::Red));
        assert_eq!(of(&msg(), true), Some(Fill::Red));
    }

    #[test]
    fn a_highlight_rule_wears_the_dim_twin_of_its_colour_and_a_ping_still_wins() {
        let mut m = msg();
        assert_eq!(of(&m, false), None);
        for (ink, fill) in [
            (None, Fill::Teal),
            (Some(0), Fill::Red),
            (Some(1), Fill::Green),
            (Some(2), Fill::Olive),
            (Some(3), Fill::Navy),
            (Some(4), Fill::Purple),
            (Some(5), Fill::Teal),
            (Some(6), Fill::Gray),
        ] {
            m.extra.look = heatsync_core::filter::MARKED | ink.map_or(0, |i| (i as u8 + 1) << 3);
            assert_eq!(of(&m, false), Some(fill), "{ink:?}");
        }
        assert_eq!(of(&m, true), Some(Fill::Red), "for-you outranks a rule");
    }

    #[test]
    fn a_removed_line_loses_its_fill() {
        let mut m = note(NoteKind::Sub);
        m.gone = Some("deleted".into());
        assert_eq!(of(&m, false), None);
    }
}
