//! the mouse, only where the terminal reports clicks: a click on a link opens it, a click on a name opens
//! that person's card. nothing else listens. the terminal is asked for button press and release in the
//! plain form and nothing more (no motion, no drag), so shift-drag still selects text the way it always did.
//! the bare linux console has no mouse and is never asked.

use crate::app::{App, InputMode};
use heatsync_core::Platform;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

/// ask for presses and releases, sgr-encoded.
pub(crate) const ON: &str = "\x1b[?1000h\x1b[?1006h";
/// give the mouse back (also written by the panic hook, so safe twice).
pub(crate) const OFF: &str = "\x1b[?1006l\x1b[?1000l";

pub(crate) enum What {
    /// the word that is a link, as drawn.
    Link(String),
    Name(Platform, String),
}

/// a clickable stretch of one screen row: columns `x0..x1` on row `y`.
pub(crate) struct Hit {
    pub(crate) y: u16,
    pub(crate) x0: u16,
    pub(crate) x1: u16,
    pub(crate) what: What,
}

/// is the mouse asked for this run: only when the config opted in, and the terminal can.
pub(crate) fn wanted(pref: bool, term: &str, console: bool) -> bool {
    pref && available(term, console)
}

/// does this terminal report clicks at all? a real terminal, not the console or a dumb one.
pub(crate) fn available(term: &str, console: bool) -> bool {
    !console && !matches!(term, "" | "linux" | "dumb")
}

/// the clickable stretches of one message's rows. `rows` are its text lines top to bottom with the screen
/// row each sits on; the name is looked for on the first, links on every one.
pub(crate) fn marks(
    rows: &[(u16, &ratatui::text::Line<'_>)],
    who: Option<(Platform, &str)>,
) -> Vec<Hit> {
    let mut out = Vec::new();
    let mut named = false;
    for (n, (y, line)) in rows.iter().enumerate() {
        let mut x = 0u16;
        let spans: Vec<(u16, &str, bool)> = line
            .spans
            .iter()
            .map(|s| {
                let at = x;
                x = x.saturating_add(UnicodeWidthStr::width(s.content.as_ref()) as u16);
                let link = s.style.add_modifier.contains(Modifier::UNDERLINED)
                    && !s.style.add_modifier.contains(Modifier::REVERSED)
                    && crate::linkstyle::is_link(s.content.trim());
                (at, s.content.as_ref(), link)
            })
            .collect();
        for (i, (at, text, link)) in spans.iter().enumerate() {
            if *link {
                let lead = text.len() - text.trim_start().len();
                let w = UnicodeWidthStr::width(text.trim()) as u16;
                let x0 = at + UnicodeWidthStr::width(&text[..lead]) as u16;
                out.push(Hit {
                    y: *y,
                    x0,
                    x1: x0 + w,
                    what: What::Link(text.trim().to_string()),
                });
            } else if n == 0 && !named {
                let Some((p, user)) = who else { continue };
                // a painted name is several spans; the first run of them that spells it is the name
                let mut acc = String::new();
                for (_, t, _) in &spans[i..] {
                    acc.push_str(t);
                    if acc == user {
                        out.push(Hit {
                            y: *y,
                            x0: *at,
                            x1: at + UnicodeWidthStr::width(user) as u16,
                            what: What::Name(p, user.to_string()),
                        });
                        named = true;
                        break;
                    }
                    if !user.starts_with(acc.as_str()) {
                        break;
                    }
                }
            }
        }
    }
    out
}

/// a left click at screen cell (col, row). only while composing or reading chat: a list, card or
/// picker owns the screen then and a click through it would be a surprise.
pub(crate) fn click(app: &mut App, col: u16, row: u16) {
    if !matches!(
        app.mode,
        InputMode::Normal | InputMode::Insert | InputMode::Cursor
    ) || app.tab_pick.is_some()
    {
        return;
    }
    let hit = app.hits.borrow().iter().find_map(|h| {
        (h.y == row && (h.x0..h.x1).contains(&col)).then(|| match &h.what {
            What::Link(w) => What::Link(w.clone()),
            What::Name(p, u) => What::Name(*p, u.clone()),
        })
    });
    match hit {
        Some(What::Link(word)) => {
            if let Some(l) = heatsync_core::links::find(&word).into_iter().next() {
                crate::input::open_link(app, &l.url);
            }
        }
        Some(What::Name(p, user)) => crate::card::open_named_on(app, p, &user),
        None => {}
    }
}

#[cfg(test)]
mod tests;
