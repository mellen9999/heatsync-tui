//! the one place colors live: the 8 ansi names (so the user's terminal palette
//! rules) plus vt320 attributes. the exact rgb consts below are only ever drawn as
//! truecolor on a truecolor terminal: `depth::settle` lowers every other frame to the
//! nearest xterm-256 (the console tier has its own fold in `conpaint`).
//! non-ansi colors allowed, exactly these and no others (a test pins the list):
//! the twitch marker, heatsync's orange (the heatsync source label only), the read-tab gray, the zebra stripe, and the brand's six dim row fills (olive, purple, navy, green, teal, dim red) —
//! solid backgrounds for notification rows, never text colors.

use crate::zebra::STRIPE_PX;
use heatsync_core::heat::{Hue, Look, Tier};
use heatsync_core::{Badge, BadgeKind, NoteKind, Platform, TabKind, Tint, Unread};
use ratatui::style::{Color, Modifier, Style};

static READABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// dark name colours are lifted to read on the zebra stripe (`readable=off` in the config turns it off).
pub fn readable() -> bool {
    READABLE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_readable(on: bool) {
    READABLE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// secondary text.
pub const DIM: Style = Style::new().fg(Color::White);
/// body text: chat messages, the input line.
pub const TEXT: Style = Style::new().fg(Color::White);
/// headers and key hints: bold.
pub const HEAD: Style = Style::new().fg(Color::White).add_modifier(Modifier::BOLD);
/// selection / mode tags / cursor block: inverse video.
pub const SEL: Style = Style::new().add_modifier(Modifier::REVERSED);
pub const TAG: Style = Style::new().add_modifier(Modifier::REVERSED.union(Modifier::BOLD));
/// text past what the platform takes (composer).
pub const OVER: Style = Style::new().fg(Color::Red);
/// a line you sent that the room turned down.
pub const SEND_REFUSED: Style = Style::new().fg(Color::Red);
/// status messages, errors, pending.
pub const WARN: Style = Style::new().fg(Color::Yellow);
pub const WARN_BOLD: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
/// a tab's live mark: red, the on-air light (its owner's call).
pub const LIVE: Style = Style::new().fg(Color::Red);
/// connected, done: green.
pub const OK: Style = Style::new().fg(Color::Green);

/// a tab with nothing unread: the extension's #808080, the read gray.
pub const READ: Color = Color::Rgb(128, 128, 128);

/// the read gray on a zebra stripe: #808080 sinks into #444444 (about 2.5:1), #bcbcbc reads (about 5:1). the stamp and
/// every dim word of a striped row wear it, as on the other apps.
pub const READ_STRIPE: Color = Color::Rgb(188, 188, 188);

/// the word of a message action in the cursor's row of keys: bold, in its kind's colour. one map for
/// every heatsync app (heatsync_core::menuact): reply blue, mention magenta, copy green, open
/// cyan, mod yellow, delete and ban red, the rest white. the ansi names, so the terminal's palette rules.
pub const fn act(kind: heatsync_core::menuact::Kind) -> Style {
    use heatsync_core::menuact::Kind;
    let c = match kind {
        Kind::Reply => Color::Blue,
        Kind::Mention => Color::Magenta,
        Kind::Copy => Color::Green,
        Kind::Open => Color::Cyan,
        Kind::Mod => Color::Yellow,
        Kind::Danger => Color::Red,
        Kind::Plain => Color::White,
    };
    Style::new().fg(c).add_modifier(Modifier::BOLD)
}

/// reply context + `◇ first message`: the #808080 dim the thread line uses.
pub const DIM_TAG: Style = Style::new().fg(READ);
/// the `HH:MM` line prefix.
pub const STAMP: Style = Style::new().fg(READ);

/// a line a mod removed: gray, struck through; its `[deleted]` tag is gray only.
pub const GONE: Style = Style::new().fg(READ).add_modifier(Modifier::CROSSED_OUT);
pub const GONE_TAG: Style = Style::new().fg(READ);

/// a background tab by what it holds: read = gray, unread = bold white, a stream
/// event = bold yellow, a ping = bold red, but a whisper waiting on the whispers tab = bold cyan (the
/// desktop app's tab bar: something waiting is bold in its call colour, a read tab is plain gray).
/// the focused tab is `TAG` (reversed, bold).
pub fn tab(kind: TabKind, u: Unread) -> Style {
    let bold = Modifier::BOLD;
    match u {
        Unread::Ping if kind == TabKind::Whispers => {
            Style::new().fg(Color::Cyan).add_modifier(bold)
        }
        Unread::None => Style::new().fg(READ),
        Unread::Chat => TEXT.add_modifier(bold),
        Unread::Event => Style::new().fg(Color::Yellow).add_modifier(bold),
        Unread::Ping => Style::new().fg(Color::Red).add_modifier(bold),
    }
}

/// the 1-cell line after each tab of a horizontal bar: the desktop app ends every tab with a white line.
pub const TAB_SEP: Style = TEXT;

/// a notification row's solid fill: the dim twin of the row's meaning.
/// olive = stream notes (offline, hype, polls), stream = went live / switched (a darker yellow, so the green and
/// cyan words read), purple = new people, navy = support, green = mod anniversaries, teal = channel
/// points + announcements, red = aimed at you.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Olive,
    Stream,
    Purple,
    Navy,
    Green,
    Teal,
    Red,
    /// a rule's white: the zebra gray.
    Gray,
}

pub const FILL_OLIVE: Color = Color::Rgb(128, 128, 0);
/// went live / switched (the brand token fills.stream, #5f5f00: the same xterm step as the dim red)
pub const FILL_STREAM: Color = Color::Rgb(95, 95, 0);
pub const FILL_PURPLE: Color = Color::Rgb(128, 0, 128);
pub const FILL_NAVY: Color = Color::Rgb(0, 0, 128);
pub const FILL_GREEN: Color = Color::Rgb(0, 128, 0);
pub const FILL_TEAL: Color = Color::Rgb(0, 128, 128);
pub const FILL_RED: Color = Color::Rgb(95, 0, 0);

impl Fill {
    /// the fill a highlight rule wears: the dim twin of its colour (an index into `rules::INKS`),
    /// teal when it has none. red is the one dim red the palette has.
    pub fn of_ink(ink: Option<usize>) -> Fill {
        match ink {
            Some(0) => Fill::Red,
            Some(1) => Fill::Green,
            Some(2) => Fill::Olive,
            Some(3) => Fill::Navy,
            Some(4) => Fill::Purple,
            Some(6) => Fill::Gray,
            _ => Fill::Teal,
        }
    }

    pub fn bg(self) -> Color {
        match self {
            Fill::Olive => FILL_OLIVE,
            Fill::Stream => FILL_STREAM,
            Fill::Purple => FILL_PURPLE,
            Fill::Navy => FILL_NAVY,
            Fill::Green => FILL_GREEN,
            Fill::Teal => FILL_TEAL,
            Fill::Red => FILL_RED,
            Fill::Gray => STRIPE,
        }
    }
}

/// the zebra stripe behind every other message.
pub const STRIPE: Color = Color::Rgb(STRIPE_PX[0], STRIPE_PX[1], STRIPE_PX[2]);

/// twitch's brand purple — a non-ansi color (see top).
/// a cheer's amount: one palette colour per tier (core's rungs), the line's own white under 100.
pub fn cheer_amount(amount: u32) -> Style {
    match heatsync_core::cheer::rung(amount) {
        5 => WARN,
        4 => OVER,
        3 => Style::new().fg(Color::Cyan),
        2 => LIVE,
        1 => Style::new().fg(Color::Magenta),
        _ => TEXT,
    }
}

pub const TWITCH: Color = Color::Rgb(200, 168, 255);

/// heatsync's brand orange, the heatsync source label's fill alone (the one place it is drawn).
pub const HS_ORANGE: Color = Color::Rgb(255, 135, 0);

/// the plate of an emote's source label, from its words (`emote::source`): a solid fill in the source's colour with
/// black text, as the extension and the desktop app draw it. yours is white (a state of the emote, whoever
/// made it), heatsync the brand orange, twitch its purple, 7tv cyan, bttv red, ffz blue, kick green, youtube
/// white (its red is trade dress, and red is bttv's), emoji yellow. no fill for words that name no source.
/// reads the words in place: nothing allocated, nothing looked up.
pub fn source(word: &str) -> Style {
    let fill = if word.contains("yours") {
        Color::White
    } else {
        match word.split(' ').next().unwrap_or("") {
            "heatsync" => HS_ORANGE,
            "twitch" => TWITCH,
            "7tv" => Color::Cyan,
            "bttv" => Color::Red,
            "ffz" => Color::Blue,
            "kick" => Color::Green,
            "youtube" => Color::White,
            "emoji" => Color::Yellow,
            _ => return DIM,
        }
    };
    Style::new().fg(Color::Black).bg(fill)
}

fn color(h: Hue) -> Color {
    match h {
        Hue::Black => Color::Black,
        Hue::Red => Color::Red,
        Hue::Green => Color::Green,
        Hue::Yellow => Color::Yellow,
        Hue::Blue => Color::Blue,
        Hue::Magenta => Color::Magenta,
        Hue::Cyan => Color::Cyan,
        Hue::White => Color::White,
    }
}

fn style(l: Look) -> Style {
    let mut s = Style::new().fg(color(l.hue));
    if l.bold {
        s = s.add_modifier(Modifier::BOLD);
    }
    if l.reversed {
        s = s.add_modifier(Modifier::REVERSED);
    }
    if l.blink {
        s = s.add_modifier(Modifier::SLOW_BLINK);
    }
    s
}

/// a tier's style on the heat ladder.
pub fn heat(t: Tier) -> Style {
    style(t.look())
}

/// the merged-tab line marker. youtube's red is trade dress no one may borrow (only its unmodified logo),
/// so its letter is plain white, as on the site.
pub fn platform(p: Platform) -> Style {
    Style::new().fg(match p {
        Platform::Twitch => TWITCH,
        Platform::Kick => Color::Green,
        Platform::Youtube => Color::White,
    })
}

/// role badge: a filled one-cell glyph in the role's color.
pub fn badge(b: Badge) -> Style {
    use BadgeKind as K;
    let s = Style::new().add_modifier(Modifier::BOLD);
    match b.kind {
        K::Broadcaster => s.fg(Color::Black).bg(Color::Red),
        K::Moderator => s.fg(Color::Black).bg(Color::Green),
        K::Vip => s.fg(Color::Black).bg(Color::Magenta),
        K::Subscriber | K::Member => Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD),
        K::Founder => s.fg(Color::Black).bg(Color::Yellow),
        K::Staff | K::GlobalMod => s.fg(Color::Black).bg(Color::White),
        K::Verified => s.fg(Color::Black).bg(Color::Cyan),
        K::Og => s
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::UNDERLINED),
        K::Premium | K::Predictions | K::Hype => {
            Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD)
        }
        K::Bits | K::Artist => Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        K::Gifter | K::Turbo => Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD),
        K::Other(_) => Style::new().add_modifier(Modifier::BOLD),
    }
}

/// a picked heatsync badge: its glyph in its ansi hue.
pub fn hs_badge(b: &heatsync_core::hsbadge::HsBadge) -> Style {
    Style::new().fg(color(b.hue))
}

/// the heatsync plus mark's text form: a `+` in the colour of its step's globe, bold + reverse video for the last.
pub fn plus_mark(months: u32) -> Style {
    let ink = heatsync_core::plustenure::ink(months);
    let s = Style::new().fg(color(ink.hue));
    if ink.bold && ink.reverse {
        s.add_modifier(Modifier::BOLD | Modifier::REVERSED)
    } else {
        s
    }
}

/// glyph + style per event kind (an empty glyph draws no mark). red=live+mod/danger, yellow=money+hype,
/// magenta=social, cyan=info, white=gone.
pub fn note(k: NoteKind) -> (&'static str, Style) {
    use NoteKind as K;
    let s = Style::new();
    match k {
        K::Sub => ("★", s.fg(Color::Yellow)),
        K::Gift => ("✦", s.fg(Color::Magenta)),
        K::Cheer => ("◆", s.fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        K::Raid => ("⚑", s.fg(Color::Magenta).add_modifier(Modifier::BOLD)),
        K::Redeem => ("◇", s.fg(Color::Cyan)),
        // a went-live row's dot is green and a switch's cyan, with their words (red does not read on the stream fill)
        K::Live => ("●", s.fg(Color::Green)),
        // no mark: the stream-event fill says it (the desktop draws none either)
        K::Offline => ("", s.fg(Color::White)),
        K::Category => ("●", s.fg(Color::Cyan)),
        K::Notice => ("»", s.fg(Color::Cyan)),
        K::Hype => ("▲", s.fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        // "chat is exploding": plain yellow like the other apps; the row draws a volcano, this is its plain stand-in
        K::Spike => ("▲", s.fg(Color::Yellow)),
        K::Mod => ("×", s.fg(Color::Red)),
        K::Announce(t) => (
            "!",
            match t {
                Tint::Plain => s.add_modifier(Modifier::BOLD),
                Tint::Blue => s.fg(Color::Blue),
                Tint::Green => s.fg(Color::Green),
                Tint::Yellow => s.fg(Color::Yellow),
                Tint::Magenta => s.fg(Color::Magenta),
            },
        ),
        K::Streak => ("≈", s.fg(Color::Yellow)),
        K::Milestone => ("♦", s.fg(Color::Magenta)),
        K::Charity => ("♥", s.fg(Color::Magenta)),
        K::ModAnniv => ("✪", s.fg(Color::White)),
        K::Ritual => ("✧", s.fg(Color::Green)),
        K::Mode => ("◈", s.fg(Color::Cyan)),
        K::Emotes => ("◊", s.fg(Color::Yellow)),
        K::Shout => ("→", s.fg(Color::Cyan)),
        // the desktop app's dim system line: read gray, no mark
        K::Quiet => ("", s.fg(READ)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtubes_letter_is_white_never_its_red() {
        assert_eq!(platform(Platform::Youtube).fg, Some(Color::White));
    }

    #[test]
    fn the_sanctioned_rgb_set_is_exactly_this() {
        // the doctrine: ansi 0-7 plus these. adding a colour means editing this
        // list on purpose — and the count below catches one slipping in unlisted.
        let allowed = [
            (128, 128, 128), // read gray
            (188, 188, 188), // read gray on a zebra stripe
            (200, 168, 255), // twitch
            (255, 135, 0),   // heatsync orange, the heatsync source label
            (128, 128, 0),   // olive
            (95, 95, 0),     // stream
            (128, 0, 128),   // purple
            (0, 0, 128),     // navy
            (0, 128, 0),     // green
            (0, 128, 128),   // teal
            (95, 0, 0),      // dim red
            (68, 68, 68),    // zebra stripe
        ];
        for c in [
            READ,
            READ_STRIPE,
            TWITCH,
            HS_ORANGE,
            FILL_OLIVE,
            FILL_STREAM,
            FILL_PURPLE,
            FILL_NAVY,
            FILL_GREEN,
            FILL_TEAL,
            FILL_RED,
            STRIPE,
        ] {
            let Color::Rgb(r, g, b) = c else {
                panic!("{c:?}")
            };
            assert!(allowed.contains(&(r, g, b)), "{c:?}");
        }
        let src = include_str!("palette.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        assert_eq!(code.matches("Color::Rgb(").count(), allowed.len());
        for f in [
            Fill::Olive,
            Fill::Stream,
            Fill::Purple,
            Fill::Navy,
            Fill::Green,
            Fill::Teal,
            Fill::Red,
        ] {
            assert!(matches!(f.bg(), Color::Rgb(..)));
        }
    }

    #[test]
    fn each_source_label_is_a_solid_fill_of_its_colour_with_black_text() {
        for (word, fill) in [
            ("heatsync", HS_ORANGE),
            ("twitch global", TWITCH),
            ("twitch sub", TWITCH),
            ("7tv", Color::Cyan),
            ("7tv global", Color::Cyan),
            ("bttv", Color::Red),
            ("ffz global", Color::Blue),
            ("kick", Color::Green),
            ("youtube", Color::White),
            ("emoji", Color::Yellow),
            ("yours", Color::White),
            ("7tv \u{b7} yours", Color::White),
        ] {
            let s = source(word);
            assert_eq!((s.fg, s.bg), (Some(Color::Black), Some(fill)), "{word}");
        }
        assert_eq!(HS_ORANGE, Color::Rgb(255, 135, 0));
        // a word that names no source gets no plate
        assert_eq!(source("elsewhere"), DIM);
    }

    #[test]
    fn gone_is_gray_and_crossed_out_but_its_tag_is_not() {
        assert_eq!(GONE.fg, Some(READ));
        assert!(GONE.add_modifier.contains(Modifier::CROSSED_OUT));
        assert!(!GONE_TAG.add_modifier.contains(Modifier::CROSSED_OUT));
    }

    #[test]
    fn tab_states_read_gray_plain_unread_bold_in_its_call_colour() {
        assert_eq!(tab(TabKind::Channel, Unread::None).fg, Some(READ));
        assert!(!tab(TabKind::Channel, Unread::None)
            .add_modifier
            .contains(Modifier::BOLD));
        assert_eq!(
            tab(TabKind::Channel, Unread::Chat),
            TEXT.add_modifier(Modifier::BOLD)
        );
        assert_eq!(tab(TabKind::Channel, Unread::Event).fg, Some(Color::Yellow));
        assert!(tab(TabKind::Channel, Unread::Event)
            .add_modifier
            .contains(Modifier::BOLD));
        let p = tab(TabKind::Channel, Unread::Ping);
        assert_eq!(p.fg, Some(Color::Red));
        assert!(p.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn a_whisper_waiting_on_the_whispers_tab_is_bold_cyan_never_red() {
        let w = tab(TabKind::Whispers, Unread::Ping);
        assert_eq!(w.fg, Some(Color::Cyan));
        assert!(w.add_modifier.contains(Modifier::BOLD));
        // a mention stays red, a read whispers tab stays gray
        assert_eq!(tab(TabKind::Mentions, Unread::Ping).fg, Some(Color::Red));
        assert_eq!(tab(TabKind::Whispers, Unread::None).fg, Some(READ));
    }
}
