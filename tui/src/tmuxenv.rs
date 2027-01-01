//! what tmux says about the terminal around the app, asked in ONE bounded call: who the attached client
//! is (the outer terminal, which tmux hides behind `TERM=tmux-256color`) and how tmux is set up (focus
//! events, the clipboard). the picture tier, the console look and the first-run hints all read this one
//! answer; nothing else in the app asks tmux who the client is.

use crate::emote::tmuxpass::tmux_bounded;

/// the question. tmux reads an option's name in a format like a variable (`#{focus-events}` is 1 or 0).
const FORMAT: &str =
    "#{client_termname}|#{client_termtype}|#{client_termfeatures}|#{focus-events}|#{set-clipboard}|#{allow-passthrough}|#{client_tty}";

/// the answer. an empty text is "tmux has no client attached right now" (a detached session).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Facts {
    /// the outer terminal's `TERM` (`linux` on the kernel console, `xterm-kitty`, `foot`, ...), lowercase
    pub termname: String,
    /// what the outer terminal answered when tmux asked who it is (`kitty(0.51.1)`), lowercase
    pub termtype: String,
    /// tmux's list of what that terminal can do (`sixel`, `RGB`, ...), lowercase
    pub features: String,
    /// `focus-events`: `None` = this tmux did not say (too old to have the option)
    pub focus_events: Option<bool>,
    /// `set-clipboard`: `off`, `external` (tmux's default) or `on`; empty = not said
    pub set_clipboard: String,
    /// `allow-passthrough` for this pane: `off`, `on` or `all`; empty = not said (tmux older than 3.3)
    pub passthrough: String,
    /// the client's own tty (`/dev/tty1` on the console, `/dev/pts/4` in a terminal emulator)
    pub client_tty: String,
}

impl Facts {
    /// a copy tmux keeps (`set-buffer -w`) reaches the terminal's clipboard: a terminal is attached,
    /// it is not the console (no clipboard there), and `set-clipboard` is not off.
    pub(crate) fn passes_a_copy_on(&self) -> bool {
        !self.termname.is_empty() && !self.on_the_console() && self.set_clipboard != "off"
    }

    /// the one thing tmux needs told, if anything: the locale key of the words for it. `away` = the app
    /// has something that waits on focus reports (the away bell, the title flash, a notification);
    /// `notify` = desktop notifications are on, `pictures` = the picture tier turns passthrough on itself.
    /// focus first: with it off none of the away things work at all.
    pub(crate) fn hint(&self, away: bool, notify: bool, pictures: bool) -> Option<&'static str> {
        if away && self.focus_events == Some(false) {
            Some("tmux.focus_hint")
        } else if notify && !pictures && self.passthrough == "off" {
            Some("input.status_notify_tmux")
        } else {
            None
        }
    }

    /// a picture can go around tmux to the terminal: `allow-passthrough` is on for this pane.
    pub(crate) fn passes_pictures(&self) -> bool {
        matches!(self.passthrough.as_str(), "on" | "all")
    }

    /// the attached client is the linux console itself: its terminal says `linux`, or its own tty is a
    /// console one (`/dev/tty1`; a terminal emulator's is `/dev/pts/N`).
    pub(crate) fn on_the_console(&self) -> bool {
        self.termname == "linux"
            || self
                .client_tty
                .strip_prefix("/dev/tty")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    }
}

/// read tmux's answer to [`FORMAT`].
pub(crate) fn parse(text: &str) -> Facts {
    let mut f = text.splitn(7, '|');
    let mut next = || f.next().unwrap_or("").trim().to_string();
    let (termname, termtype, features) = (next(), next(), next());
    let focus = next();
    Facts {
        termname: termname.to_lowercase(),
        termtype: termtype.to_lowercase(),
        features: features.to_lowercase(),
        focus_events: match focus.as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        },
        set_clipboard: next().to_lowercase(),
        passthrough: next().to_lowercase(),
        client_tty: next(),
    }
}

/// ask tmux now. `None` = it did not answer in time, or there is no tmux to ask.
pub(crate) fn ask() -> Option<Facts> {
    tmux_bounded(&[], &["display-message", "-p", FORMAT]).map(|t| parse(&t))
}

/// the answer from when the app started, asked once. `None` outside tmux and when tmux did not answer.
/// a test never asks: it answers for a plain terminal, whatever it is run from.
#[cfg(not(test))]
pub(crate) fn started() -> Option<&'static Facts> {
    static ONCE: std::sync::OnceLock<Option<Facts>> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| std::env::var_os("TMUX").and_then(|_| ask()))
        .as_ref()
}

#[cfg(test)]
pub(crate) fn started() -> Option<&'static Facts> {
    None
}

// ---- the client NOW ---------------------------------------------------------------------------------
//
// `started()` is who was attached when the app began. a tmux session outlives its client: it is detached
// on the console and attached again from a terminal emulator (or the other way round), and everything
// that is true of "the console" only (the stripe's blink, the palette, the white `: `, the stand-ins, the
// pictures drawn into the framebuffer) has to follow the terminal that is there now. one watcher asks
// tmux (the one question above) and keeps the answer; every reader below reads it, none asks again.

#[cfg(not(test))]
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
#[cfg(not(test))]
use std::sync::Mutex;

/// the answer the watcher read last.
#[cfg(not(test))]
static LIVE: Mutex<Option<Facts>> = Mutex::new(None);
/// what that answer said of the screen: 0 = not asked yet, 1 = the console, 2 = something else (or nobody).
#[cfg(not(test))]
static SCREEN: AtomicU8 = AtomicU8::new(0);
/// counts every move of the client (another terminal, another tty, a detach). the main loop compares it
/// with the one it drew for, and draws everything again when they differ.
#[cfg(not(test))]
static EPOCH: AtomicU32 = AtomicU32::new(0);

/// how often the client is asked. one fork, ~2ms, off the draw thread.
#[cfg(not(test))]
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_millis(750);

/// did the client move between two answers: a different terminal or a different tty. what only tmux's
/// own settings say (focus, clipboard) is not a move.
fn moved(old: Option<&Facts>, new: &Facts) -> bool {
    old.is_none_or(|o| o.termname != new.termname || o.client_tty != new.client_tty)
}

/// keep `f` as the answer. says whether the client moved.
#[cfg(not(test))]
fn publish(f: Facts) -> bool {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let moved = moved(live.as_ref(), &f);
    SCREEN.store(if f.on_the_console() { 1 } else { 2 }, Ordering::SeqCst);
    *live = Some(f);
    if moved {
        EPOCH.fetch_add(1, Ordering::SeqCst);
    }
    moved
}

/// the attached client as of the last look. `None` before the first.
#[cfg(not(test))]
pub(crate) fn live() -> Option<Facts> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// how many times the client has moved since the app started.
#[cfg(not(test))]
pub(crate) fn epoch() -> u32 {
    EPOCH.load(Ordering::SeqCst)
}

/// is the screen the kernel console now? `None` = not in tmux (or tmux was never asked): the caller's
/// own `TERM` is the answer.
#[cfg(not(test))]
pub(crate) fn console_now() -> Option<bool> {
    match SCREEN.load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// the thread that wakes the watcher early (a focus report says the client may have changed).
#[cfg(not(test))]
static WATCHER: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();

/// start watching, in tmux only: what the app started with is the first answer, so there is never a
/// moment with none, then one thread asks again and again. outside tmux the screen cannot change.
#[cfg(not(test))]
pub(crate) fn watch() {
    if std::env::var_os("TMUX").is_none() {
        return;
    }
    if let Some(f) = started() {
        publish(f.clone());
    }
    WATCHER.get_or_init(|| {
        std::thread::Builder::new()
            .name("tmux-client".into())
            .spawn(|| loop {
                // nothing answered (tmux busy, or gone): the last answer stands
                if let Some(f) = ask() {
                    publish(f);
                }
                std::thread::park_timeout(WATCH_EVERY);
            })
            .map(|h| h.thread().clone())
            .unwrap_or_else(|_| std::thread::current())
    });
}

/// ask again now (a focus report, a key to redraw): the client may have just moved.
#[cfg(not(test))]
pub(crate) fn nudge() {
    if let Some(t) = WATCHER.get() {
        t.unpark();
    }
}

/// a test never watches tmux: its client is pretended.
#[cfg(test)]
pub(crate) fn watch() {}

#[cfg(test)]
pub(crate) fn nudge() {}

// a test's attached client: what tmux would say about it, on this test's thread only (tests share a
// process, and the real answer comes from the process's own tmux, whatever the suite is run from).
#[cfg(test)]
thread_local! {
    static PRETEND: std::cell::RefCell<Option<Facts>> = const { std::cell::RefCell::new(None) };
    static MOVES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// the pretend client goes when this does.
#[cfg(test)]
pub(crate) struct Pretend;

#[cfg(test)]
impl Drop for Pretend {
    fn drop(&mut self) {
        PRETEND.with(|p| *p.borrow_mut() = None);
    }
}

/// the attached client is `termname` on `tty` (`linux` on `/dev/tty1`, `foot` on `/dev/pts/4`). called
/// again, the client moves: the same running app, another terminal.
#[cfg(test)]
pub(crate) fn pretend_client(termname: &str, tty: &str) -> Pretend {
    pretend_facts(parse(&format!("{termname}|||1|external|on|{tty}")))
}

/// the pretend client, as tmux answered in full.
#[cfg(test)]
pub(crate) fn pretend_facts(f: Facts) -> Pretend {
    PRETEND.with(|p| *p.borrow_mut() = Some(f));
    MOVES.with(|m| m.set(m.get() + 1));
    Pretend
}

#[cfg(test)]
pub(crate) fn live() -> Option<Facts> {
    PRETEND.with(|p| p.borrow().clone())
}

#[cfg(test)]
pub(crate) fn epoch() -> u32 {
    MOVES.with(|m| m.get())
}

#[cfg(test)]
pub(crate) fn console_now() -> Option<bool> {
    live().map(|f| f.on_the_console())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_is_another_terminal_or_another_tty_and_nothing_else() {
        let on = |t: &str, tty: &str| parse(&format!("{t}|||1|external|on|{tty}"));
        let tty1 = on("linux", "/dev/tty1");
        assert!(moved(None, &tty1), "the first answer is a move");
        assert!(!moved(Some(&tty1), &on("linux", "/dev/tty1")));
        assert!(moved(Some(&tty1), &on("foot", "/dev/pts/4")));
        assert!(moved(Some(&tty1), &on("linux", "/dev/tty2")));
        // nobody attached is a move too: the screen is gone
        assert!(moved(Some(&tty1), &parse("")));
        // tmux's own settings changing is not
        assert!(!moved(Some(&tty1), &parse("linux|||0|off|off|/dev/tty1")));
    }

    #[test]
    fn the_clients_own_tty_is_read_from_the_answer() {
        let f = parse("linux|||1|external|on|/dev/tty3");
        assert_eq!(f.client_tty, "/dev/tty3");
        assert_eq!(parse("foot|foot(1)|sixel|1|on|on").client_tty, "");
    }

    #[test]
    fn a_console_client_around_tmux_is_read_from_the_answer() {
        let f = parse("linux||| 0|external\n");
        assert!(f.on_the_console());
        assert_eq!(f.focus_events, Some(false));
        assert_eq!(f.set_clipboard, "external");
    }

    #[test]
    fn a_picture_terminal_is_named_in_lowercase() {
        let f = parse("xterm-256color|Kitty(0.40.0)|256,RGB,sixel|1|on");
        assert!(!f.on_the_console());
        assert_eq!(f.termtype, "kitty(0.40.0)");
        assert_eq!(f.features, "256,rgb,sixel");
        assert_eq!(f.focus_events, Some(true));
    }

    #[test]
    fn a_detached_tmux_and_an_old_tmux_say_less_never_more() {
        assert_eq!(parse(""), Facts::default());
        assert_eq!(parse("||||").focus_events, None);
        assert_eq!(parse("foot|foot(1.2)|sixel").set_clipboard, "");
    }
    #[test]
    fn tmux_is_told_what_it_must_pass_on_once_and_focus_comes_first() {
        let off = parse("xterm-kitty|||0|external|off");
        assert_eq!(off.hint(true, true, false), Some("tmux.focus_hint"));
        // nothing waits on focus: nothing to say
        assert_eq!(off.hint(false, false, false), None);
        // focus is fine: a notification needs passthrough, unless the picture tier turns it on itself
        let ok = parse("xterm-kitty|||1|external|off");
        assert_eq!(ok.hint(true, true, false), Some("input.status_notify_tmux"));
        assert_eq!(ok.hint(true, true, true), None);
        assert_eq!(ok.hint(true, false, false), None);
        // all set, or a tmux too old to say: no nagging
        assert_eq!(
            parse("xterm-kitty|||1|external|on").hint(true, true, false),
            None
        );
        assert_eq!(parse("a|||||").hint(true, true, false), None);
    }
}
