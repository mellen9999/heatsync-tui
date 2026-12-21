//! what tmux says about the terminal around the app, asked in ONE bounded call: who the attached client
//! is (the outer terminal, which tmux hides behind `TERM=tmux-256color`) and how tmux is set up (focus
//! events, the clipboard). the picture tier, the console look and the first-run hints all read this one
//! answer; nothing else in the app asks tmux who the client is.

use crate::emote::tmuxpass::tmux_bounded;

/// the question. tmux reads an option's name in a format like a variable (`#{focus-events}` is 1 or 0).
const FORMAT: &str =
    "#{client_termname}|#{client_termtype}|#{client_termfeatures}|#{focus-events}|#{set-clipboard}|#{allow-passthrough}";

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

    /// the attached client is the linux console itself.
    pub(crate) fn on_the_console(&self) -> bool {
        self.termname == "linux"
    }
}

/// read tmux's answer to [`FORMAT`].
pub(crate) fn parse(text: &str) -> Facts {
    let mut f = text.splitn(6, '|');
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

#[cfg(test)]
mod tests {
    use super::*;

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
