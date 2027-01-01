//! what a ping does outside the chat: ring the terminal bell, flash the window title, ask for a
//! desktop notification. the one decision "this line pings me" is made elsewhere (feed.rs, then
//! `special::mention`); this only turns it into bytes for the terminal.
//!
//! the bytes are queued here and written by the main loop on the backend's own writer between
//! draws (see `held.rs`), never from a thread or with a print. every word that goes into an escape
//! sequence is chat text — hostile — so [`field`] strips every control char (ESC, BEL, C1 incl.
//! 0x9c), the `;` that splits an OSC's fields, and caps the length: a line cannot end the
//! sequence it rides in and start one of its own.
//!
//! focus comes from the terminal's focus reports (`CSI ? 1004`, read as crossterm focus events).
//! a terminal or tmux that never sends them leaves the app thinking it is focused, so "only when
//! away" stays quiet there — `A` set to always rings regardless.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::sanitize;

/// at most one bell per this.
const BELL_GAP: Duration = Duration::from_secs(1);
/// at most one desktop notification per this: a ping flood must not become a notification flood.
const NOTE_GAP: Duration = Duration::from_secs(3);
const TITLE_CAP: usize = 60;
const BODY_CAP: usize = 140;
const WHO_CAP: usize = 30;

/// set once a title push has really been written (see [`wrote`]) and until its pop is: what the
/// exit path may pop. a push still queued when the app quits was never written, so it never pops.
static TITLE_PUSHED: AtomicBool = AtomicBool::new(false);

/// when the bell rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bell {
    Off,
    /// only while the terminal window is not the focused one.
    Away,
    Always,
}

impl Bell {
    /// the `A` key's order.
    pub fn next(self) -> Bell {
        match self {
            Bell::Away => Bell::Always,
            Bell::Always => Bell::Off,
            Bell::Off => Bell::Away,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Bell::Off => "off",
            Bell::Away => "away",
            Bell::Always => "always",
        }
    }

    pub fn parse(s: &str) -> Option<Bell> {
        match s.trim() {
            "off" => Some(Bell::Off),
            "away" => Some(Bell::Away),
            "always" => Some(Bell::Always),
            _ => None,
        }
    }
}

/// which escape sequence this terminal takes for a desktop notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// `OSC 777;notify;title;body` — foot, ghostty, wezterm.
    Notify777,
    /// `OSC 9;text` — iterm2.
    Text9,
    /// `OSC 99;;text` — kitty.
    Kitty99,
}

impl Style {
    pub fn pick(kitty: bool, program: Option<&str>) -> Style {
        if kitty {
            Style::Kitty99
        } else if program == Some("iTerm.app") {
            Style::Text9
        } else {
            Style::Notify777
        }
    }

    fn detect() -> Style {
        Style::pick(
            std::env::var_os("KITTY_WINDOW_ID").is_some(),
            std::env::var("TERM_PROGRAM").ok().as_deref(),
        )
    }
}

/// what pinged.
pub enum Kind<'a> {
    /// a public line: who, which room, the words.
    Ping {
        user: &'a str,
        channel: &'a str,
        text: &'a str,
    },
    /// a whisper or dm: the bell and the title count, never a desktop notification (it is a row in the chat on
    /// screen, and its words never leave the app).
    Whisper,
    /// a channel went live: which one, and the stream's own title.
    Live { channel: &'a str, title: &'a str },
}

pub struct Alerts {
    pub bell: Bell,
    pub title: bool,
    pub notify: bool,
    /// a channel going live (one you follow, or a room you have open) rings like a ping does (`live_alert`).
    pub live: bool,
    /// streamer mode (`S`, persisted, this machine only): a ping makes no sound and a notification says
    /// who and where but never the words; whisper and dm words are held back where they are drawn.
    pub streamer: bool,
    /// tabs whose pings are muted (`Q`, persisted): `platform:channel` of the tab's sources, joined with `+`.
    pub quiet: std::collections::HashSet<String>,
    /// the terminal window is known to be unfocused.
    away: bool,
    /// pings since the window was last focused (the title's count).
    unseen: u32,
    last_bell: Option<Instant>,
    last_note: Option<Instant>,
    style: Style,
    pub(crate) tmux: bool,
    told_tmux: bool,
    out: Vec<u8>,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            bell: Bell::Off,
            title: true,
            notify: false,
            live: true,
            streamer: false,
            quiet: Default::default(),
            away: false,
            unseen: 0,
            last_bell: None,
            last_note: None,
            style: Style::detect(),
            tmux: std::env::var_os("TMUX").is_some(),
            told_tmux: false,
            out: Vec::new(),
        }
    }
}

fn due(slot: &mut Option<Instant>, now: Instant, gap: Duration) -> bool {
    if slot.is_some_and(|t| now.saturating_duration_since(t) < gap) {
        return false;
    }
    *slot = Some(now);
    true
}

/// chat text made safe for the inside of an OSC: no control chars of any kind (ESC, BEL, newlines,
/// C1 such as 0x9c), no bidi tricks, no `;` (it splits fields), trimmed and cut at `cap` chars.
pub fn field(s: &str, cap: usize) -> String {
    let clean: String = sanitize::clean(s)
        .chars()
        .filter(|c| !is_invisible(*c))
        .collect::<String>()
        .replace(';', ",");
    let clean = clean.trim();
    if clean.chars().count() <= cap {
        return clean.to_string();
    }
    let mut cut: String = clean.chars().take(cap.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// characters that draw nothing or reorder text, which `sanitize::clean` leaves: arabic letter
/// mark, word joiner and invisible operators, line and paragraph separators, soft hyphen, tags.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{061c}' | '\u{2060}'..='\u{2064}' | '\u{2028}' | '\u{2029}' | '\u{00ad}'
        | '\u{e0000}'..='\u{e007f}')
}

/// a sequence inside tmux's passthrough envelope: `ESC P tmux ;` + the sequence with every ESC
/// doubled + `ESC \`. tmux hands the inside to the outer terminal. only a notification needs it.
pub fn tmux_wrap(seq: &[u8]) -> Vec<u8> {
    let mut out = b"\x1bPtmux;".to_vec();
    for &b in seq {
        out.push(b);
        if b == 0x1b {
            out.push(b);
        }
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

/// one notification as one OSC, closed by ST (ESC \).
pub fn notify_seq(style: Style, title: &str, body: &str) -> Vec<u8> {
    let (title, body) = (field(title, TITLE_CAP), field(body, BODY_CAP));
    let joined = if body.is_empty() {
        title.clone()
    } else {
        format!("{title}: {body}")
    };
    match style {
        Style::Notify777 => format!("\x1b]777;notify;{title};{body}\x1b\\"),
        Style::Text9 => format!("\x1b]9;{joined}\x1b\\"),
        Style::Kitty99 => format!("\x1b]99;;{joined}\x1b\\"),
    }
    .into_bytes()
}

fn set_title(n: u32) -> Vec<u8> {
    format!("\x1b]2;({n}) heatsync\x1b\\").into_bytes()
}

impl Alerts {
    pub fn from_config(bell: Bell, title: bool, notify: bool) -> Alerts {
        Alerts {
            bell,
            title,
            notify,
            ..Alerts::default()
        }
    }

    /// tests: no tmux, the default notification style, whatever the environment says.
    #[cfg(test)]
    pub(crate) fn plain(mut self) -> Alerts {
        self.tmux = false;
        self.style = Style::Notify777;
        self
    }

    /// the terminal window gained or lost focus.
    pub fn focus(&mut self, on: bool) {
        self.away = !on;
        if on {
            self.put_title_back();
        }
    }

    /// the `W` key: turning the flash off mid-flash gives the title back at once.
    pub fn set_title_on(&mut self, on: bool) {
        self.title = on;
        if !on {
            self.put_title_back();
        }
    }

    fn put_title_back(&mut self) {
        if self.unseen > 0 {
            self.out.extend_from_slice(b"\x1b[23;2t");
        }
        self.unseen = 0;
    }

    /// a live line pinged me (or a whisper came, or a channel went live). queues what the settings ask for.
    pub fn ping(&mut self, kind: Kind, now: Instant) {
        if matches!(kind, Kind::Live { .. }) && !self.live {
            return;
        }
        let ring = match self.bell {
            Bell::Off => false,
            Bell::Away => self.away,
            Bell::Always => true,
        } && !self.streamer;
        if ring && due(&mut self.last_bell, now, BELL_GAP) {
            self.out.push(0x07);
        }
        if !self.away {
            return;
        }
        if self.title {
            if self.unseen == 0 {
                // remember the title it had: a terminal with a title stack gives it back
                self.out.extend_from_slice(b"\x1b[22;2t");
            }
            self.unseen = self.unseen.saturating_add(1);
            self.out.extend(set_title(self.unseen));
        }
        if self.notify && !matches!(kind, Kind::Whisper) && due(&mut self.last_note, now, NOTE_GAP)
        {
            let (title, body) = match kind {
                Kind::Ping {
                    user,
                    channel,
                    text,
                } => (
                    trf(
                        "alert.pinged",
                        &[
                            ("who", &field(user, WHO_CAP)),
                            ("where", &format!("#{}", field(channel, WHO_CAP))),
                        ],
                    ),
                    if self.streamer { "" } else { text },
                ),
                Kind::Whisper => return,
                Kind::Live { channel, title } => (
                    trf("alert.went_live", &[("who", &field(channel, WHO_CAP))]),
                    if self.streamer { "" } else { title },
                ),
            };
            let seq = notify_seq(self.style, &title, body);
            self.out
                .extend(if self.tmux { tmux_wrap(&seq) } else { seq });
        }
    }

    /// everything queued, for the main loop to write.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    /// `D` just switched notifications on: inside tmux, say once what tmux needs.
    pub fn tmux_hint_due(&mut self) -> bool {
        self.tmux && !std::mem::replace(&mut self.told_tmux, true)
    }
}

/// the main loop wrote `bytes` to the terminal: now a title push is really there to pop.
pub fn wrote(bytes: &[u8]) {
    let at = |pat: &[u8]| bytes.windows(pat.len()).rposition(|w| w == pat);
    match (at(b"\x1b[22;2t"), at(b"\x1b[23;2t")) {
        (Some(p), Some(q)) => TITLE_PUSHED.store(p > q, Ordering::SeqCst),
        (Some(_), None) => TITLE_PUSHED.store(true, Ordering::SeqCst),
        (None, Some(_)) => TITLE_PUSHED.store(false, Ordering::SeqCst),
        (None, None) => {}
    }
}

/// the terminal stops reporting focus and gets its title back. runs on a normal exit and in the
/// panic hook; safe to run twice.
pub fn restore_terminal() {
    use std::io::Write;
    let mut o = std::io::stdout();
    restore_terminal_to(&mut o);
    let _ = o.flush();
}

/// the bytes `restore_terminal` writes: focus reporting and bracketed paste off, the mouse off, the title back, the cursor's shape back, the console's colours back.
pub(crate) fn restore_terminal_to(o: &mut impl std::io::Write) {
    let _ = o.write_all(b"\x1b[?1004l");
    let _ = o.write_all(b"\x1b[?2004l");
    let _ = o.write_all(crate::mouse::OFF.as_bytes());
    if TITLE_PUSHED.swap(false, Ordering::SeqCst) {
        let _ = o.write_all(b"\x1b[23;2t");
    }
    // the terminal's own cursor shape back (nothing when the app never asked for the bar)
    crate::cursorbar::release(o);
    // a terminal that needed DECSET 8452 for a picture on the last row gets it turned off again
    crate::emote::lastrow::release(o);
    // the linux console gets its own colours back (nothing when the app never set them)
    crate::conpal::release(o);
}

#[cfg(test)]
fn pushed() -> bool {
    TITLE_PUSHED.load(Ordering::SeqCst)
}

/// ask the terminal to report focus and to hand over a paste whole, and make sure a panic gives that (and a flashed title) back.
pub fn enable_focus() {
    enable_reports();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        prev(info);
        // last: the terminal is whole again before tmux is asked anything
        crate::emote::tmuxpass::restore();
    }));
}

/// focus reports and bracketed paste on (again, after a resume: no second panic hook).
pub fn enable_reports() {
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::event::EnableFocusChange,
        crossterm::event::EnableBracketedPaste
    );
}

/// the words `A` says for the new state.
pub fn bell_status(b: Bell) -> &'static str {
    tr(match b {
        Bell::Off => "input.status_bell_off",
        Bell::Away => "input.status_bell_away",
        Bell::Always => "input.status_bell_always",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_gets_paste_and_focus_reports_back_on_the_way_out() {
        let _s = crate::conpal::SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut o = Vec::new();
        restore_terminal_to(&mut o);
        let out = String::from_utf8(o).unwrap();
        assert!(out.contains("\x1b[?1004l"), "focus reports off");
        assert!(out.contains("\x1b[?2004l"), "bracketed paste off");
    }

    fn t(n: u64) -> Instant {
        // a fixed base so gaps are exact
        static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BASE.get_or_init(Instant::now) + Duration::from_millis(n)
    }

    fn pinged(a: &mut Alerts, at: u64) {
        a.ping(
            Kind::Ping {
                user: "amy",
                channel: "x_7",
                text: "hey you",
            },
            t(at),
        );
    }

    /// the one OSC in `b`: starts `ESC ]`, ends `ESC \`, nothing in between that a terminal could
    /// read as control.
    fn assert_one_osc(b: &[u8]) {
        let s = std::str::from_utf8(b).expect("utf8");
        assert!(s.starts_with("\x1b]"), "{s:?}");
        assert!(s.ends_with("\x1b\\"), "{s:?}");
        assert_eq!(s.matches('\x1b').count(), 2, "one open, one close: {s:?}");
        let inner = &s[2..s.len() - 2];
        assert!(
            !inner.chars().any(|c| c.is_control()),
            "a control char inside: {s:?}"
        );
    }

    const ATTACK: &str =
        "hi\x1b]0;pwned\x07\x1b\\\u{9c}\u{9d}x\u{85}\r\n\x1b]777;notify;evil;boo\x1b\\;;end\u{61c}\u{2060}\u{2064}\u{2028}\u{2029}\u{ad}\u{e0041}\u{e007f}";

    #[test]
    fn an_attack_line_cannot_end_the_notification_or_start_its_own() {
        for style in [Style::Notify777, Style::Text9, Style::Kitty99] {
            let seq = notify_seq(style, ATTACK, ATTACK);
            assert_one_osc(&seq);
            let s = String::from_utf8(seq).unwrap();
            assert!(!s.contains('\u{9c}') && !s.contains('\x07'), "{s:?}");
        }
        // 777 keeps exactly its three semicolons: no field the line added
        let s = String::from_utf8(notify_seq(Style::Notify777, ATTACK, ATTACK)).unwrap();
        assert_eq!(s.matches(';').count(), 3, "{s:?}");
    }

    #[test]
    fn an_attack_name_channel_and_line_through_a_real_ping_is_still_one_sequence() {
        let mut a = Alerts::from_config(Bell::Off, false, true).plain();
        a.focus(false);
        a.ping(
            Kind::Ping {
                user: ATTACK,
                channel: ATTACK,
                text: ATTACK,
            },
            t(0),
        );
        assert_one_osc(&a.take());
    }

    #[test]
    fn invisible_and_reordering_chars_are_stripped() {
        let s = "a\u{61c}b\u{2060}c\u{2064}d\u{2028}e\u{2029}f\u{ad}g\u{e0041}h";
        assert_eq!(field(s, 50), "abcdefgh");
    }

    #[test]
    fn in_tmux_a_notification_rides_one_passthrough_envelope_and_still_cannot_break_out() {
        let seq = notify_seq(Style::Notify777, ATTACK, ATTACK);
        let w = tmux_wrap(&seq);
        let s = std::str::from_utf8(&w).unwrap();
        assert!(s.starts_with("\x1bPtmux;"));
        assert!(s.ends_with("\x1b\\"));
        assert_eq!(s.matches("\x1bPtmux;").count(), 1, "one envelope");
        // the inner sequence has two ESC (open, ST): both doubled, plus the envelope's two
        assert_eq!(s.matches('\x1b').count(), 2 + 4);
        let inner = &s["\x1bPtmux;".len()..s.len() - 2];
        assert!(inner.starts_with("\x1b\x1b]777;"));
        assert!(inner.ends_with("\x1b\x1b\\"));
        // nothing from the chat text is an ESC: undoubled, the inside is one sequence
        let undoubled = inner.replace("\x1b\x1b", "\x1b");
        assert_one_osc(undoubled.as_bytes());
        assert_eq!(tmux_wrap(b"\x1b"), b"\x1bPtmux;\x1b\x1b\x1b\\");
    }

    #[test]
    fn only_the_notification_is_wrapped_in_tmux() {
        let mut a = Alerts::from_config(Bell::Always, true, true).plain();
        a.tmux = true;
        a.focus(false);
        pinged(&mut a, 0);
        let s = String::from_utf8(a.take()).unwrap();
        assert!(s.starts_with('\u{7}'), "the bell is bare: {s:?}");
        assert!(
            s.contains("\x1b]2;(1) heatsync\x1b\\"),
            "the title is bare: {s:?}"
        );
        assert_eq!(s.matches("\x1bPtmux;").count(), 1, "{s:?}");
        a.tmux = false;
        pinged(&mut a, 9000);
        assert!(!String::from_utf8(a.take()).unwrap().contains("tmux;"));
    }

    #[test]
    fn the_tmux_hint_is_due_once_and_only_in_tmux() {
        let mut a = Alerts::default().plain();
        assert!(!a.tmux_hint_due());
        a.tmux = true;
        assert!(a.tmux_hint_due());
        assert!(!a.tmux_hint_due());
    }

    #[test]
    fn a_title_push_that_was_never_written_is_never_popped() {
        let mut a = Alerts::from_config(Bell::Off, true, false).plain();
        a.focus(false);
        pinged(&mut a, 0);
        assert!(!pushed(), "queued is not written");
        wrote(&a.take());
        assert!(pushed(), "written: the exit path may pop it");
        a.focus(true);
        wrote(&a.take());
        assert!(!pushed(), "popped on focus");
    }

    #[test]
    fn a_long_line_is_cut() {
        let long = "x".repeat(5000);
        let s = String::from_utf8(notify_seq(Style::Text9, "t", &long)).unwrap();
        assert!(s.chars().count() < BODY_CAP + 40, "{}", s.len());
    }

    #[test]
    fn a_whisper_raises_no_desktop_notification_but_still_rings_and_counts() {
        let mut a = Alerts::from_config(Bell::Always, true, true).plain();
        a.focus(false);
        a.ping(Kind::Whisper, t(0));
        let s = String::from_utf8(a.take()).unwrap();
        assert!(s.starts_with('\u{7}'), "the bell rang: {s:?}");
        assert!(
            s.contains("\x1b]2;(1) heatsync\x1b\\"),
            "the title counted: {s:?}"
        );
        assert!(
            !s.contains("\x1b]9;") && !s.contains("\x1b]777;") && !s.contains("\x1b]99;"),
            "no popup: {s:?}"
        );
    }

    fn went_live(a: &mut Alerts, at: u64) {
        a.ping(
            Kind::Live {
                channel: "x_7",
                title: "ranked grind",
            },
            t(at),
        );
    }

    #[test]
    fn a_channel_going_live_rings_flashes_and_notifies_like_a_ping() {
        let mut a = Alerts::from_config(Bell::Always, true, true).plain();
        a.focus(false);
        went_live(&mut a, 0);
        let s = String::from_utf8(a.take()).unwrap();
        assert!(s.starts_with('\u{7}'), "the bell rang: {s:?}");
        assert!(
            s.contains("\x1b]2;(1) heatsync\x1b\\"),
            "the title counted: {s:?}"
        );
        assert!(s.contains("x_7 went live"), "{s:?}");
        assert!(
            s.contains("ranked grind"),
            "the stream's title rides along: {s:?}"
        );
    }

    #[test]
    fn the_live_switch_off_silences_a_go_live_and_leaves_pings_alone() {
        let mut a = Alerts::from_config(Bell::Always, true, true).plain();
        a.focus(false);
        a.live = false;
        went_live(&mut a, 0);
        assert!(a.take().is_empty(), "nothing queued, not even the title");
        pinged(&mut a, 5000);
        assert!(!a.take().is_empty(), "a ping still rings");
    }

    #[test]
    fn streamer_mode_keeps_a_go_lives_title_and_sound_off_the_stream() {
        let mut a = Alerts::from_config(Bell::Always, false, true).plain();
        a.streamer = true;
        a.focus(false);
        went_live(&mut a, 0);
        let s = String::from_utf8(a.take()).unwrap();
        assert!(!s.contains('\u{7}'), "no sound: {s:?}");
        assert!(!s.contains("ranked grind"), "no words: {s:?}");
        assert!(s.contains("x_7 went live"), "who still shows: {s:?}");
    }

    #[test]
    fn the_style_follows_the_terminal() {
        assert_eq!(Style::pick(true, None), Style::Kitty99);
        assert_eq!(Style::pick(false, Some("iTerm.app")), Style::Text9);
        assert_eq!(Style::pick(false, Some("WezTerm")), Style::Notify777);
        assert_eq!(Style::pick(false, None), Style::Notify777);
    }

    #[test]
    fn the_bell_follows_focus_and_its_setting() {
        let mut a = Alerts::from_config(Bell::Away, false, false).plain();
        pinged(&mut a, 0);
        assert!(a.take().is_empty(), "focused: no bell in away");
        a.focus(false);
        pinged(&mut a, 2000);
        assert_eq!(a.take(), [7]);
        a.bell = Bell::Off;
        pinged(&mut a, 5000);
        assert!(a.take().is_empty());
        a.bell = Bell::Always;
        a.focus(true);
        pinged(&mut a, 9000);
        assert_eq!(a.take(), [7], "always rings while focused");
    }

    #[test]
    fn a_flood_of_pings_is_one_bell_a_second() {
        let mut a = Alerts::from_config(Bell::Always, false, false).plain();
        for ms in (0..900).step_by(10) {
            pinged(&mut a, ms);
        }
        assert_eq!(a.take(), [7]);
        pinged(&mut a, 1000);
        assert_eq!(a.take(), [7]);
    }

    #[test]
    fn a_flood_of_pings_is_one_notification_per_gap() {
        let mut a = Alerts::from_config(Bell::Off, false, true).plain();
        a.focus(false);
        for ms in (0..2900).step_by(100) {
            pinged(&mut a, ms);
        }
        let n = String::from_utf8(a.take())
            .unwrap()
            .matches("\x1b]777")
            .count();
        assert_eq!(n, 1);
    }

    #[test]
    fn the_title_counts_while_away_and_comes_back_on_focus() {
        let mut a = Alerts::from_config(Bell::Off, true, false).plain();
        pinged(&mut a, 0);
        assert!(a.take().is_empty(), "focused: the title is left alone");
        a.focus(false);
        pinged(&mut a, 10);
        pinged(&mut a, 20);
        let s = String::from_utf8(a.take()).unwrap();
        assert!(s.starts_with("\x1b[22;2t"), "{s:?}");
        assert!(s.contains("\x1b]2;(1) heatsync\x1b\\"), "{s:?}");
        assert!(s.ends_with("\x1b]2;(2) heatsync\x1b\\"), "{s:?}");
        assert_eq!(s.matches("22;2t").count(), 1, "pushed once");
        a.focus(true);
        assert_eq!(a.take(), b"\x1b[23;2t");
        a.focus(true);
        assert!(a.take().is_empty(), "nothing to give back twice");
    }

    #[test]
    fn nothing_is_queued_when_every_setting_is_off() {
        let mut a = Alerts::from_config(Bell::Off, false, false).plain();
        a.focus(false);
        pinged(&mut a, 0);
        assert!(a.take().is_empty());
    }

    #[test]
    fn bell_settings_round_trip_and_cycle() {
        for b in [Bell::Off, Bell::Away, Bell::Always] {
            assert_eq!(Bell::parse(b.as_str()), Some(b));
        }
        assert_eq!(Bell::parse("loud"), None);
        assert_eq!(Bell::Away.next().next().next(), Bell::Away);
    }
}
