//! what the terminal can draw: asked once at start, by environment, tmux and device attributes.

use std::time::Duration;

use super::da1;
use ratatui_image::picker::ProtocolType;

/// cell size in pixels via TIOCGWINSZ (crossterm reads the tty geometry, never
/// stdin). None when the terminal reports no pixel dimensions to divide by.
pub(super) fn cell_pixels() -> Option<(u16, u16)> {
    let ws = crossterm::terminal::window_size().ok()?;
    if ws.width == 0 || ws.height == 0 || ws.columns == 0 || ws.rows == 0 {
        return None;
    }
    Some((ws.width / ws.columns, ws.height / ws.rows))
}

/// inside tmux, ask tmux for the attached client's terminal (the OUTER emulator,
/// which tmux masks behind TERM=tmux-256color) and map it to a forced graphics
/// protocol: kitty for kitty/ghostty, iterm2 for wezterm, sixel for foot/mlterm.
/// None → the outer terminal isn't a known graphics-capable one → text tier.
/// this is how we get inline emotes in tmux without a stdin-stealing query.
pub(super) fn tmux_outer_protocol() -> Option<(ProtocolType, bool)> {
    // who is attached now (the one watched answer the console look and the hints share too), the start's
    // answer until there is one: an app started on a tty is given pictures when foot attaches, later
    let f = crate::tmuxenv::live().or_else(|| crate::tmuxenv::started().cloned())?;
    outer_protocol(&f.termname, &f.termtype, &f.features)
}

/// like [`tmux_outer_protocol`], but asks again now, and keeps "couldn't ask tmux / no client
/// attached" (outer None) apart from "a client is attached and it has no
/// graphics" (Some(None)) — the runtime re-check must not flip the tier on a
/// momentary detach.
///
/// the bool is "tmux draws sixel itself": tmux >= 3.4 built with sixel lists
/// `sixel` in the client's termfeatures, parses sixel an app prints into the
/// pane, keeps it in its own grid and re-emits it on every redraw. raw sixel
/// then survives pane repaints; passthrough sixel (invisible to tmux) doesn't.
pub(super) fn tmux_outer_protocol_now() -> Option<Option<(ProtocolType, bool)>> {
    let f = crate::tmuxenv::ask()?;
    Some(outer_protocol(&f.termname, &f.termtype, &f.features))
}

/// [`tmux_outer_protocol_now`] from the watcher's last look (`tmuxenv`), for the thread that keeps the
/// picture tier honest: the one question to tmux is asked in one place, nobody asks it twice.
pub(super) fn tmux_outer_protocol_live() -> Option<Option<(ProtocolType, bool)>> {
    let f = crate::tmuxenv::live()?;
    Some(outer_protocol(&f.termname, &f.termtype, &f.features))
}

/// the protocol for the terminal around tmux. `termtype` is what the terminal answered when tmux asked
/// it who it is (xterm's version query: "kitty(0.51.1)", "ghostty 1.4.0", "WezTerm 2026…") and is the one
/// signal that survives tmux: `termname` is the outer TERM, and wezterm's is plain xterm-256color unless
/// its terminfo is installed. each is looked at, either one naming a terminal is enough.
/// the bool is "tmux draws sixel itself" (see above).
pub(super) fn outer_protocol(
    termname: &str,
    termtype: &str,
    features: &str,
) -> Option<(ProtocolType, bool)> {
    let is = |n: &str| termname.contains(n) || termtype.contains(n);
    let native = features.split(',').any(|f| f == "sixel");
    // contour is left out of the sixel list on purpose: a sixel that came around tmux lands at its own
    // cursor, the status row (measured: pictures drawn over the bar), and a tmux that draws it itself
    // is unproven
    // prefer kitty (flicker-free, in-place image updates) wherever the outer
    // terminal supports it; sixel only where that's the terminal's best option.
    if is("kitty") || is("ghostty") {
        Some((ProtocolType::Kitty, false))
    } else if is("wezterm") {
        // wezterm draws iterm2 images; its kitty support has no unicode placeholders
        Some((ProtocolType::Iterm2, false))
    } else if termname.starts_with("foot") || termtype.starts_with("foot") || is("mlterm") {
        Some((ProtocolType::Sixel, native))
    } else {
        None
    }
}

/// a terminal the environment cannot name, but called xterm: it is asked what it draws (device
/// attributes), and only one that says sixel gets pictures. st, vte and alacritty answer without it and
/// keep the names; a terminal that does not answer within the wait keeps them too.
pub(super) fn terminal_says_sixel() -> bool {
    let term = std::env::var("TERM").unwrap_or_default();
    da1::worth_asking(&term) && da1::ask_stdio(DA1_WAIT) == da1::Ask::Sixel
}

/// a terminal the environment named is trusted for what it answers. one that was only asked is trusted
/// for sixel alone: wezterm and contour answer the kitty query too, and a kitty picture on them is a row
/// of empty boxes.
pub(super) fn answer_is_trusted(asked: bool, proto: ProtocolType) -> bool {
    !asked || proto == ProtocolType::Sixel
}

/// how long a terminal gets to answer the device-attributes question (slow ssh links still make it).
const DA1_WAIT: Duration = Duration::from_millis(500);

/// what `diag` prints about terminal pictures: the choice the app would make and the reason, in the same
/// order it decides. asks the terminal (device attributes) only where the app would.
pub fn tier_report() -> Vec<String> {
    let term = std::env::var("TERM").unwrap_or_default();
    if super::switch::names_only() {
        return vec![
            "pictures are OFF: the config file has emotes=names".into(),
            "(to turn them on again, delete that line or set emotes=pictures)".into(),
        ];
    }
    if let Some(bad) = crate::config::unknown_emotes_value_now() {
        // not understood, so pictures stay on: say it before the rest of the verdict
        let mut lines = vec![format!(
            "the config file has emotes={bad}, which is not understood: use emotes=names or emotes=pictures"
        )];
        lines.extend(tier_choice(&term));
        return lines;
    }
    tier_choice(&term)
}

/// the picture decision for this terminal (see [`tier_report`]).
fn tier_choice(term: &str) -> Vec<String> {
    if std::env::var_os("TMUX").is_some() {
        return vec![match tmux_outer_protocol_now() {
            None => "tmux: no client to ask, so no pictures yet".into(),
            Some(None) => {
                "tmux: the terminal around it is not one that draws pictures here: names".into()
            }
            Some(Some((p, _))) => format!("tmux: the terminal around it draws {p:?}: pictures"),
        }];
    }
    if graphics_capable_env() {
        return vec![format!(
            "TERM={term} names a terminal that draws pictures: pictures"
        )];
    }
    if da1::worth_asking(term) {
        return vec![match da1::ask_stdio(DA1_WAIT) {
            da1::Ask::Sixel => format!(
                "TERM={term} says nothing, but the terminal answers that it draws sixel: pictures"
            ),
            da1::Ask::NoSixel => {
                format!("TERM={term}: the terminal answers that it does not draw sixel: names")
            }
            da1::Ask::Silent => format!(
                "TERM={term}: the terminal did not answer in {}ms: names",
                DA1_WAIT.as_millis()
            ),
            da1::Ask::NotATerminal => format!(
                "TERM={term}: this output is not a terminal, so it was not asked (run diag in the terminal itself)"
            ),
        }];
    }
    vec![format!(
        "TERM={term} is not a terminal that draws pictures: names"
    )]
}

/// can the terminal draw kitty pictures through unicode placeholders, the only kind this app uses?
/// contour speaks the kitty protocol without them.
pub(super) fn kitty_placeholders_ok() -> bool {
    !std::env::var("TERM").is_ok_and(|t| t.contains("contour"))
}

/// heuristic: is this terminal known to support (and answer a query for) an
/// inline-graphics protocol? conservative — false for anything unrecognized,
/// including the linux tty (`TERM=linux`), which has no graphics and only 16
/// colors. detection is env-only; we never touch stdin here.
pub(super) fn graphics_capable_env() -> bool {
    let e = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let term = e("TERM").unwrap_or_default();
    let prog = e("TERM_PROGRAM").unwrap_or_default();

    // kitty graphics protocol
    if e("KITTY_WINDOW_ID").is_some() || term.contains("kitty") || term.contains("ghostty") {
        return true;
    }
    // foot (sixel)
    if term.starts_with("foot") {
        return true;
    }
    // wezterm (sixel/kitty/iterm2)
    if prog == "WezTerm" || e("WEZTERM_EXECUTABLE").is_some() {
        return true;
    }
    // iterm2 / mintty (iterm2 inline images)
    if prog == "iTerm.app" || e("ITERM_SESSION_ID").is_some() || term.contains("mintty") {
        return true;
    }
    // other sixel-capable emulators
    if term.contains("mlterm") || term.contains("contour") || term.contains("st-") {
        return true;
    }
    // VTE (gnome-terminal etc.) gained sixel in 0.78 → VTE_VERSION >= 7800
    if let Some(v) = e("VTE_VERSION") {
        if v.parse::<u32>().map(|n| n >= 7800).unwrap_or(false) {
            return true;
        }
    }
    false
}
