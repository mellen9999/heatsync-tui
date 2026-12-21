use super::*;
use crate::layout::{layout_message, EmoteMode, Look, RowPlan};
use crate::palette::{FILL_PURPLE, READ};
use heatsync_core::emote::EmoteSet;
use heatsync_core::{Message, Note, NoteKind, Platform, Tint};
use ratatui::layout::Rect;
use ratatui::widgets::{Paragraph, Widget};

fn msg(text: &str) -> Message {
    Message {
        platform: Platform::Twitch,
        user: "someone".into(),
        text: text.into(),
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

fn note(k: NoteKind, what: &str) -> Message {
    let mut m = msg("and a typed line @someone https://example.org");
    m.note = Some(Note {
        kind: k,
        what: what.into(),
    });
    m
}

/// every kind of line that wears a fill.
fn filled() -> Vec<(&'static str, Message)> {
    use NoteKind as K;
    let mut first = msg("hello chat");
    first.extra.first = true;
    let mut hl = msg("a highlighted line");
    hl.extra.highlight = true;
    let mut ping = msg("hey mel look");
    ping.extra.stripe = true;
    let mut raid = note(K::Raid, "12 raiders from a_long_streamer_name have joined!");
    raid.user = String::new();
    // a word rule's highlight: the plain one (no colour) and each of the seven colours it can wear
    let ruled = |ink: Option<usize>| {
        let mut m = msg("a line a word rule lit up");
        m.extra.look = heatsync_core::filter::MARKED | ink.map_or(0, |i| (i as u8 + 1) << 3);
        m
    };
    let mut rules = vec![("rule plain", ruled(None))];
    for (i, label) in [
        "rule red",
        "rule green",
        "rule yellow",
        "rule blue",
        "rule magenta",
        "rule cyan",
        "rule white",
    ]
    .into_iter()
    .enumerate()
    {
        rules.push((label, ruled(Some(i))));
    }
    let mut all = vec![
        ("live", note(K::Live, "went live")),
        ("offline", note(K::Offline, "went offline")),
        ("category", note(K::Category, "switched to Elden Ring")),
        ("hype", note(K::Hype, "hype train level 2")),
        ("raid", raid),
        ("ritual", note(K::Ritual, "is new here")),
        ("sub", note(K::Sub, "subscribed for 14 months")),
        ("gift", note(K::Gift, "is gifting 5 subs")),
        ("cheer", note(K::Cheer, "cheered 100 bits")),
        ("streak", note(K::Streak, "watched 5 streams")),
        ("milestone", note(K::Milestone, "100 viewers")),
        ("charity", note(K::Charity, "donated")),
        ("modanniv", note(K::ModAnniv, "is a mod for a year")),
        ("redeem", note(K::Redeem, "redeemed Hydrate")),
        (
            "announce plain",
            note(K::Announce(Tint::Plain), "listen up"),
        ),
        ("announce blue", note(K::Announce(Tint::Blue), "listen up")),
        (
            "announce green",
            note(K::Announce(Tint::Green), "listen up"),
        ),
        (
            "announce yellow",
            note(K::Announce(Tint::Yellow), "listen up"),
        ),
        (
            "announce magenta",
            note(K::Announce(Tint::Magenta), "listen up"),
        ),
        ("first", first),
        ("highlight", hl),
        ("for you", ping),
    ];
    all.extend(rules);
    all
}

fn me() -> Vec<String> {
    vec!["mel".to_string()]
}

fn rows_of(m: &Message) -> Vec<RowPlan> {
    let me = me();
    let look = Look {
        me: &me,
        stamps: true,
        tag_platform: true,
        ..Look::default()
    };
    let mut rows = layout_message(m, EmoteSet::none(), EmoteMode::Text, 60, &look);
    rows.retain(|r| r.h == 1);
    rows
}

fn draw(rows: Vec<RowPlan>) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, rows.len() as u16));
    for (y, r) in rows.into_iter().enumerate() {
        let area = Rect::new(0, y as u16, 60, 1);
        buf.set_style(area, r.line.style);
        Paragraph::new(r.line).render(area, &mut buf);
    }
    buf
}

/// what the kernel shows for a cell (drivers/tty/vt/vt.c): a truecolor fg is
/// folded and SETS the intensity itself (bold we asked for is thrown away), a
/// truecolor bg keeps the top bit of each channel only; a named colour is taken
/// as written, bold makes it bright, blink makes the bg bright. (fg, bg) 0-15.
fn kernel(c: &ratatui::buffer::Cell) -> (usize, usize) {
    let ansi =
        |r: bool, g: bool, b: bool| usize::from(r) | usize::from(g) << 1 | usize::from(b) << 2;
    let fold_fg = |(r, g, b): (u8, u8, u8)| {
        let max = r.max(g).max(b);
        let hue = ansi(r > max / 2, g > max / 2, b > max / 2);
        if hue == 7 && max <= 0x55 {
            8
        } else {
            hue + if max > 0xaa { 8 } else { 0 }
        }
    };
    let fg = match c.fg {
        Color::Rgb(r, g, b) => fold_fg((r, g, b)),
        // a terminal with no COLORTERM gets the nearest of 256 (layout::rgb_color):
        // the kernel turns that index back into rgb, then folds it the same way
        Color::Indexed(n) if n >= 16 => fold_fg(from_256(n)),
        Color::Indexed(n) => usize::from(n),
        Color::Reset => {
            7 + if c.modifier.contains(Modifier::BOLD) {
                8
            } else {
                0
            }
        }
        named => eff(named, c.modifier.contains(Modifier::BOLD)),
    };
    // build_attr: no glyphs for these, so the text colour becomes the underline
    // (cyan) or italic (green) colour — italic wins — and the bright bit stays
    let fg = if c.modifier.contains(Modifier::ITALIC) {
        2 | (fg & 8)
    } else if c.modifier.contains(Modifier::UNDERLINED) {
        6 | (fg & 8)
    } else {
        fg
    };
    let fold_bg = |(r, g, b): (u8, u8, u8)| ansi(r & 0x80 != 0, g & 0x80 != 0, b & 0x80 != 0);
    let bg = match c.bg {
        Color::Rgb(r, g, b) => fold_bg((r, g, b)),
        Color::Indexed(n) if n >= 16 => fold_bg(from_256(n)),
        Color::Indexed(n) => usize::from(n) & 7,
        Color::Reset => 0,
        named => eff(named, false) & 7,
    } + if c.modifier.contains(Modifier::SLOW_BLINK) {
        8
    } else {
        0
    };
    (fg, bg)
}

/// vt.c rgb_from_256, for the cube and the grey ramp (16-255).
fn from_256(n: u8) -> (u8, u8, u8) {
    let i = u32::from(n);
    if n < 232 {
        let level = |v: u32| (v * 255 / 6) as u8;
        (
            level((i - 16) / 36),
            level((i - 16) / 6 % 6),
            level((i - 16) % 6),
        )
    } else {
        let v = (i * 10 - 2312) as u8;
        (v, v, v)
    }
}

fn eff(c: Color, bold: bool) -> usize {
    let i = NAMED.iter().position(|n| *n == c).expect("a named colour");
    if bold && i < 8 {
        i + 8
    } else {
        i
    }
}

/// the kernel's fold of what is left after settling: nothing, because nothing is
/// truecolor or indexed any more — every colour is one it takes as written.
pub(super) fn assert_settled(label: &str, buf: &Buffer, fill: bool) {
    for (i, c) in buf.content.iter().enumerate() {
        assert!(
            !c.modifier.intersects(DROPPED),
            "{label}: cell {i} still asks for an attribute the console cannot draw"
        );
        assert!(
            matches!(c.fg, Color::Reset) || NAMED.contains(&c.fg),
            "{label}: cell {i} fg {:?} is left to the kernel",
            c.fg
        );
        assert!(
            matches!(c.bg, Color::Reset) || NAMED.contains(&c.bg),
            "{label}: cell {i} bg {:?} is left to the kernel",
            c.bg
        );
        if c.bg == Color::Reset
            || c.symbol().trim().is_empty()
            || c.modifier.contains(Modifier::REVERSED)
        {
            continue;
        }
        let (over, under) = kernel(c);
        assert_ne!(
            over,
            under,
            "{label}: cell {i} {:?} is its own backdrop",
            c.symbol()
        );
    }
    if fill {
        // the last cell is the row's padding: the fill itself, and never black
        let w = buf.area.width as usize;
        for row in buf.content.chunks(w) {
            // black with blink is bright black: the console's one dark grey, a fill (the zebra's own)
            assert!(
                row[w - 1].bg != Color::Black || row[w - 1].modifier.contains(Modifier::SLOW_BLINK),
                "{label}: the fill is black"
            );
            assert_ne!(row[w - 1].bg, Color::Reset, "{label}: no fill");
        }
    }
}

#[test]
fn every_filled_row_kind_reads_on_the_console_and_keeps_its_fill() {
    for (label, m) in filled() {
        for console in [false, true] {
            let mut rows = rows_of(&m);
            if console {
                if let Some(f) = crate::fill::of(&m, crate::layout::mentions_any(&m.text, &me())) {
                    crate::fill::paint(&mut rows, f, true);
                }
            }
            let mut buf = draw(rows);
            settle(&mut buf);
            assert_settled(label, &buf, true);
        }
    }
}

#[test]
fn a_dim_purple_name_on_the_raid_fill_is_not_the_fill() {
    // the kernel folded this fg to console 5 (not bold) on a bg of 5: invisible
    let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
    for c in &mut buf.content {
        c.set_symbol("x")
            .set_fg(Color::Rgb(128, 0, 128))
            .set_bg(FILL_PURPLE);
        c.modifier.insert(Modifier::BOLD);
    }
    settle(&mut buf);
    for c in &buf.content {
        assert_eq!(c.bg, Color::Magenta);
        assert_ne!(eff(c.fg, false), 5, "never the fill's own colour");
        assert_eq!(
            c.fg,
            Color::LightMagenta,
            "a bright twin, not the kernel's fold"
        );
    }
}

#[test]
fn the_dim_red_fill_is_red_not_black() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
    buf.set_style(
        Rect::new(0, 0, 2, 1),
        ratatui::style::Style::new().bg(crate::palette::FILL_RED),
    );
    settle(&mut buf);
    assert_eq!(buf.content[0].bg, Color::Red);
}

#[test]
fn the_zebra_stripe_and_default_text_are_left_as_they_are() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
    let stripe = ratatui::style::Style::new()
        .bg(Color::Black)
        .add_modifier(Modifier::SLOW_BLINK);
    buf.set_style(Rect::new(0, 0, 2, 1), stripe);
    buf.content[0].set_symbol("a").set_fg(READ);
    settle(&mut buf);
    let c = &buf.content[0];
    assert_eq!(c.bg, Color::Black);
    assert!(c.modifier.contains(Modifier::SLOW_BLINK));
    assert_eq!(c.fg, Color::Gray);
    let plain = Buffer::empty(Rect::new(0, 0, 2, 1));
    let mut after = plain.clone();
    settle(&mut after);
    assert_eq!(plain, after, "a blank default cell stays as it is");
}

#[test]
fn a_dark_grey_backdrop_is_black_with_blink_and_its_text_still_reads() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 3, 1));
    for c in &mut buf.content {
        c.set_symbol("x").set_bg(Color::Rgb(0x44, 0x44, 0x44));
    }
    buf.content[0].set_fg(Color::Rgb(0x44, 0x44, 0x44));
    buf.content[1].set_fg(Color::Rgb(255, 255, 255));
    settle(&mut buf);
    for c in &buf.content {
        assert_eq!(c.bg, Color::Black);
        assert!(c.modifier.contains(Modifier::SLOW_BLINK), "bright black");
        assert_ne!(kernel(c).0, kernel(c).1, "text is not its own backdrop");
    }
    assert_eq!(kernel(&buf.content[1]), (15, 8));
    // a light or mid grey stays the plain light grey, no blink
    let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
    buf.content[0]
        .set_symbol("x")
        .set_bg(Color::Rgb(0xaa, 0xaa, 0xaa));
    settle(&mut buf);
    assert_eq!(buf.content[0].bg, Color::Gray);
    assert!(!buf.content[0].modifier.contains(Modifier::SLOW_BLINK));
}

#[test]
fn bold_becomes_the_bright_colour() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
    buf.content[0].set_symbol("a").set_fg(Color::Yellow);
    buf.content[0].modifier.insert(Modifier::BOLD);
    settle(&mut buf);
    assert_eq!(buf.content[0].fg, Color::LightYellow);
    assert!(!buf.content[0].modifier.contains(Modifier::BOLD));
}

/// the same rows, left to the kernel as they were drawn: a dim fg lands on its own
/// fill, and the dim red fill is black. this is the bug, pinned.
#[test]
fn unsettled_the_kernel_shows_a_label_on_its_own_fill_and_no_red_fill() {
    let mut invisible = 0;
    let mut black_fill = false;
    for (_, m) in filled() {
        let mut rows = rows_of(&m);
        if let Some(f) = crate::fill::of(&m, crate::layout::mentions_any(&m.text, &me())) {
            crate::fill::paint(&mut rows, f, true);
        }
        let buf = draw(rows);
        for c in &buf.content {
            let (fg, bg) = kernel(c);
            if !c.symbol().trim().is_empty() && !c.modifier.contains(Modifier::REVERSED) && fg == bg
            {
                invisible += 1;
            }
        }
        black_fill |= buf
            .content
            .iter()
            .any(|c| c.bg == crate::palette::FILL_RED && kernel(c).1 == 0);
    }
    // a dim purple name on the purple fill, bold asked for and thrown away
    let mut raid = ratatui::buffer::Cell::default();
    raid.set_symbol("x")
        .set_fg(Color::Rgb(128, 0, 128))
        .set_bg(FILL_PURPLE);
    raid.modifier.insert(Modifier::BOLD);
    invisible += usize::from(kernel(&raid).0 == kernel(&raid).1);
    assert!(
        invisible > 0,
        "no invisible cell left to prove the fold bites"
    );
    assert!(black_fill, "the dim red fill is black to the kernel");
}

fn one(symbol: &str, fg: Color, bg: Color, m: Modifier) -> ratatui::buffer::Cell {
    let mut c = ratatui::buffer::Cell::default();
    c.set_symbol(symbol).set_fg(fg).set_bg(bg);
    c.modifier.insert(m);
    c
}

fn settled(c: ratatui::buffer::Cell) -> ratatui::buffer::Cell {
    let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
    buf.content[0] = c;
    settle(&mut buf);
    buf.content[0].clone()
}

/// the kernel shows text that matches its backdrop as nothing.
fn reads(c: &ratatui::buffer::Cell) -> bool {
    let (fg, bg) = kernel(c);
    fg != bg
}

#[test]
fn an_underlined_dark_label_on_the_teal_fill_is_not_the_underline_colour() {
    let raw = one(
        "x",
        Color::Rgb(0, 128, 128),
        crate::palette::FILL_TEAL,
        Modifier::UNDERLINED,
    );
    assert!(!reads(&raw), "the kernel makes it cyan on cyan");
    let c = settled(raw);
    assert!(reads(&c) && !c.modifier.intersects(DROPPED), "{c:?}");
    // a bright label stays bright and cyan, drawn as our colour
    let bright = settled(one(
        "x",
        Color::White,
        crate::palette::FILL_TEAL,
        Modifier::UNDERLINED,
    ));
    assert_eq!(bright.fg, Color::LightCyan);
}

#[test]
fn an_italic_line_on_the_green_fill_keeps_its_own_colour() {
    let raw = one(
        "x",
        Color::Yellow,
        crate::palette::FILL_GREEN,
        Modifier::ITALIC,
    );
    assert!(!reads(&raw), "the kernel makes it green on green");
    let c = settled(raw);
    assert!(reads(&c), "{c:?}");
    assert_eq!(
        c.fg,
        Color::LightYellow,
        "its own yellow (the bright one), no surprise green"
    );
}

#[test]
fn bold_in_a_reversed_cell_does_not_brighten_the_text_colour() {
    let c = settled(one(
        "x",
        Color::Rgb(0, 128, 128),
        Color::Rgb(0, 0, 128),
        Modifier::REVERSED | Modifier::BOLD,
    ));
    assert!(!c.modifier.contains(Modifier::BOLD));
    assert_eq!((c.bg, c.fg), (Color::Blue, Color::Cyan), "the plain hues");
}

#[test]
fn a_reversed_cell_with_no_colour_gets_an_explicit_grey_backdrop() {
    let c = settled(one("x", Color::Reset, Color::Reset, Modifier::REVERSED));
    assert_eq!(c.fg, Color::Gray);
}

#[test]
fn default_coloured_text_is_light_grey_out_loud_and_a_blank_stays_as_it_is() {
    let c = settled(one("x", Color::Reset, Color::Reset, Modifier::empty()));
    assert_eq!(c.fg, Color::Gray);
    let blank = settled(one(" ", Color::Reset, Color::Reset, Modifier::empty()));
    assert_eq!(blank.fg, Color::Reset);
    let picture = settled(one("\u{a0}", Color::Reset, Color::Reset, Modifier::empty()));
    assert_eq!(picture.fg, Color::Reset);
}

/// a name's colour keeps its hue whichever way the terminal was handed it: exact
/// rgb (COLORTERM says truecolor) or the nearest of 256 (a bare tty). plain
/// nearest-colour maths sent these to grey, and bold made that white: the name
/// looked like the words after it.
#[test]
fn a_name_keeps_its_hue_in_both_colour_modes() {
    // (the colour, its nearest-of-256 index, what the console shows)
    let names = [
        (0xa675ff_u32, 141_u8, Color::LightBlue),
        (0xe57373, 174, Color::LightRed),
        (0x33d9b2, 79, Color::LightCyan),
        (0xffd24d, 221, Color::LightYellow),
        (0xd76bcb, 170, Color::LightMagenta),
        (0x5fd75f, 77, Color::LightGreen),
    ];
    for (rgb, idx, want) in names {
        let exact = Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
        for (how, fg) in [("truecolor", exact), ("256", Color::Indexed(idx))] {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            buf.content[0].set_symbol("a").set_fg(fg);
            buf.content[0].modifier.insert(Modifier::BOLD);
            settle(&mut buf);
            assert_eq!(buf.content[0].fg, want, "#{rgb:06x} as {how}");
        }
    }
}

/// what has no hue stays on the grey ladder, and a fill keeps its hue.
#[test]
fn greys_stay_grey_and_fills_keep_their_hue() {
    let fg = |c: Color| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.content[0].set_symbol("a").set_fg(c);
        settle(&mut buf);
        buf.content[0].fg
    };
    assert_eq!(fg(Color::Rgb(255, 255, 255)), Color::White);
    assert_eq!(fg(Color::Rgb(128, 128, 128)), Color::Gray);
    assert_eq!(fg(Color::Rgb(68, 68, 68)), Color::DarkGray);
    assert_eq!(fg(Color::Rgb(0, 0, 0)), Color::Black);
    assert_eq!(
        fg(Color::Rgb(136, 136, 255)),
        Color::LightBlue,
        "the link blue"
    );
    let bg = |c: Color| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.content[0].set_bg(c);
        settle(&mut buf);
        buf.content[0].bg
    };
    assert_eq!(bg(Color::Rgb(128, 128, 0)), Color::Yellow);
    assert_eq!(bg(Color::Rgb(128, 0, 128)), Color::Magenta);
    assert_eq!(bg(Color::Rgb(0, 0, 128)), Color::Blue);
    assert_eq!(bg(Color::Rgb(0, 128, 128)), Color::Cyan);
    assert_eq!(bg(Color::Rgb(0x5f, 0, 0)), Color::Red);
    assert_eq!(bg(Color::Rgb(0x87, 0, 0)), Color::Red);
    assert_eq!(
        bg(Color::Indexed(52)),
        Color::Red,
        "the dim red as a 256 index"
    );
}

/// a folded run of timeouts / bans: green while all were timeouts, red once anyone was banned, closed and open.
#[test]
fn the_folded_timeout_rows_read_on_the_console() {
    use heatsync_core::runs::Run;
    let run = |ban: bool, open: bool| {
        let mut r = Run::new("bob", "bob timed out 60s", false);
        r.add(&Run::new("cat", "cat was banned", ban));
        r.add(&Run::new("dan", "dan timed out 60s", false));
        r.open = open;
        let mut m = msg("");
        m.user = String::new();
        m.extra.run = Some(Box::new(r));
        m
    };
    for (label, m) in [
        ("run timeouts", run(false, false)),
        ("run bans", run(true, false)),
        ("run timeouts open", run(false, true)),
        ("run bans open", run(true, true)),
    ] {
        let mut b = crate::layout::Rows::new(60);
        crate::runrow::lay(&mut b, m.extra.run.as_deref().unwrap());
        let rows: Vec<RowPlan> = b.finish();
        let mut buf = draw(rows);
        settle(&mut buf);
        assert_settled(label, &buf, false);
    }
}

/// the `[T]` of a twitch line is twitch's purple on every terminal; the console's fold would send it to
/// blue (its blue channel is the strong one), so it is magenta there, the nearest console colour to purple.
/// the other terminals keep the exact `#c8a8ff` (this pass runs on the console tier only).
#[test]
fn the_twitch_tag_is_magenta_on_the_console() {
    let fg = |c: Color, bg: Color| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.content[0].set_symbol("T").set_fg(c).set_bg(bg);
        settle(&mut buf);
        (buf.content[0].fg, buf.content[0].bg)
    };
    assert_eq!(fg(crate::palette::TWITCH, Color::Reset).0, Color::Magenta);
    // on the dark fills: the text never lands on its own background
    assert_eq!(fg(crate::palette::TWITCH, Color::Black).0, Color::Magenta);
    assert_eq!(
        fg(crate::palette::TWITCH, FILL_PURPLE).0,
        Color::White,
        "magenta on the purple fill would vanish: the fill rule takes it to white"
    );
    // a colour that merely sits near it is still folded by hue, not caught by the twitch rule
    assert_eq!(
        fg(Color::Rgb(200, 168, 250), Color::Black).0,
        Color::LightBlue
    );
}

/// plain colour 3 is BROWN on the linux console (only the bright twin is yellow), so the heat bar's fill and
/// every other yellow text read orange there. yellow is the bright one on the console, and only there.
#[test]
fn yellow_text_is_the_bright_yellow_on_the_console() {
    let fg = |c: Color| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.content[0].set_symbol("\u{2588}").set_fg(c);
        settle(&mut buf);
        buf.content[0].fg
    };
    assert_eq!(fg(Color::Yellow), Color::LightYellow, "the heat bar's fill");
    assert_eq!(fg(Color::Indexed(3)), Color::LightYellow);
    assert_eq!(fg(Color::LightYellow), Color::LightYellow);
    // the dim yellow of a fill (olive) is a background, and stays the console's dark yellow
    let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
    buf.content[0].set_bg(Color::Rgb(128, 128, 0));
    settle(&mut buf);
    assert_eq!(buf.content[0].bg, Color::Yellow);
    // yellow on a yellow-backed cell is still told apart from it
    let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
    buf.content[0]
        .set_symbol("x")
        .set_fg(Color::Yellow)
        .set_bg(Color::Yellow);
    settle(&mut buf);
    assert_ne!(buf.content[0].fg, buf.content[0].bg);
}

/// tmux hands its console client 8 colours and drops a bright one to its dark twin: bright cyan text on the
/// cyan fill came out cyan on cyan (the audit counted 105 such cells). through tmux a bright text colour is
/// its dark twin made bold, which tmux passes on and the console draws bright. the same colours, said another way.
#[test]
fn through_tmux_a_bright_text_colour_is_its_dark_twin_made_bold() {
    let cell = |fg: Color, bg: Color, via_tmux: bool| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        buf.content[0].set_symbol("o").set_fg(fg).set_bg(bg);
        settle_in(&mut buf, via_tmux);
        buf.content[0].clone()
    };
    let teal = crate::palette::FILL_TEAL;
    // the console itself keeps the bright colour as a colour
    let bare = cell(Color::LightCyan, teal, false);
    assert_eq!(bare.fg, Color::LightCyan);
    assert!(!bare.modifier.contains(Modifier::BOLD));
    // through tmux it is cyan + bold on the cyan fill: tmux keeps both, the console draws it bright
    let t = cell(Color::LightCyan, teal, true);
    assert_eq!((t.fg, t.bg), (Color::Cyan, Color::Cyan));
    assert!(
        t.modifier.contains(Modifier::BOLD),
        "bold is what tells it from its backdrop"
    );
    // a dark colour stays plain, and yellow (brown on the console) is bold yellow
    let d = cell(Color::Green, Color::Black, true);
    assert_eq!(d.fg, Color::Green);
    assert!(!d.modifier.contains(Modifier::BOLD));
    let y = cell(Color::Yellow, Color::Black, true);
    assert_eq!(y.fg, Color::Yellow);
    assert!(y.modifier.contains(Modifier::BOLD));
}
