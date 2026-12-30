//! the mouse, only where the terminal reports clicks: a click on a link opens it, a click on a name opens
//! that person's card, a click on the × of a prediction row closes it, a click on a send chip sends to that
//! channel alone (ctrl or shift + click adds it). nothing else listens. the terminal is asked for button press and release in the
//! plain form and nothing more (no motion, no drag). it is opt-in (`mouse=on`) because while it is on a plain
//! drag stops selecting text: the terminal hands presses to the app, and shift-drag selects instead.
//! the bare linux console has no mouse and is never asked.

use crate::app::{App, InputMode};
use crossterm::event::KeyModifiers;
use heatsync_core::Platform;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

/// ask for presses and releases, sgr-encoded.
pub(crate) const ON: &str = "\x1b[?1000h\x1b[?1006h";
/// give the mouse back (also written by the panic hook, so safe twice).
pub(crate) const OFF: &str = "\x1b[?1006l\x1b[?1000l";

#[derive(PartialEq)]
pub(crate) enum What {
    /// the whole url of the link, however many rows it wraps onto.
    Link(String),
    Name(Platform, String),
    /// the × on the prediction row: close the prediction with this id.
    ClosePred(String),
    /// a send chip of the box, by its place among the tab's chips.
    Chip(usize),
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

/// the terminal's name as the mouse and the links read it: inside tmux `TERM` is tmux's own setting, not the screen's.
pub(crate) fn term_name() -> String {
    if std::env::var_os("TMUX").is_some() {
        String::from("tmux-256color")
    } else {
        std::env::var("TERM").unwrap_or_default()
    }
}

/// the setting was flipped while the program runs: ask the terminal for clicks, or give them back, at once. nothing is
/// written when the answer is the one it already had (a terminal that cannot report clicks stays as it was).
pub(crate) fn follow(app: &mut App, term: &str) {
    let want = wanted(app.mouse_pref, term, app.fb.is_some());
    if want == app.mouse {
        return;
    }
    app.mouse = want;
    emit(if want { ON } else { OFF });
}

#[cfg(not(test))]
fn emit(bytes: &str) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(bytes.as_bytes());
    let _ = std::io::stdout().flush();
}

#[cfg(test)]
thread_local! {
    /// what a test run would have written to the terminal.
    pub(crate) static WROTE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

#[cfg(test)]
fn emit(bytes: &str) {
    WROTE.with(|w| w.borrow_mut().push_str(bytes));
}

/// does this terminal report clicks at all? a real terminal, not the console or a dumb one.
pub(crate) fn available(term: &str, console: bool) -> bool {
    !console && !matches!(term, "" | "linux" | "dumb")
}

/// the clickable stretches of one message's rows. `rows` are its text lines top to bottom with the screen
/// row each sits on; `text` is the whole message. the finder runs once over the whole text, so a link that
/// wraps onto a second row is one link: every row it sits on carries its full url. the name is looked for
/// on the first row.
pub(crate) fn marks(
    rows: &[(u16, &ratatui::text::Line<'_>)],
    who: Option<(Platform, &str)>,
    text: &str,
) -> Vec<Hit> {
    let mut out = Vec::new();
    let mut named = false;
    // every underlined fragment, in reading order: (row, x0, x1, its words)
    let mut frags: Vec<(u16, u16, u16, &str)> = Vec::new();
    for (n, (y, line)) in rows.iter().enumerate() {
        let mut x = 0u16;
        let spans: Vec<(u16, &str, bool)> = line
            .spans
            .iter()
            .map(|s| {
                let at = x;
                x = x.saturating_add(UnicodeWidthStr::width(s.content.as_ref()) as u16);
                let under = s.style.add_modifier.contains(Modifier::UNDERLINED)
                    && !s.style.add_modifier.contains(Modifier::REVERSED);
                (at, s.content.as_ref(), under)
            })
            .collect();
        for (i, (at, t, under)) in spans.iter().enumerate() {
            if *under && !t.trim().is_empty() {
                let lead = t.len() - t.trim_start().len();
                let x0 = at + UnicodeWidthStr::width(&t[..lead]) as u16;
                frags.push((
                    *y,
                    x0,
                    x0 + UnicodeWidthStr::width(t.trim()) as u16,
                    t.trim(),
                ));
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
    if frags.is_empty() {
        return out;
    }
    // the links of the whole line, as the `o` list finds them; each is laid out as one or more fragments
    let links = heatsync_core::links::find(text);
    let (mut k, mut off) = (0usize, 0usize);
    for (y, x0, x1, word) in frags {
        let body = |l: &heatsync_core::links::Link| text.get(l.range.clone()).unwrap_or("");
        if off == 0 {
            // a new link starts here: the next one whose words begin with this fragment
            match (k..links.len()).find(|&j| body(&links[j]).starts_with(word)) {
                Some(j) => k = j,
                None => continue,
            }
        }
        let Some(link) = links.get(k) else { continue };
        if !body(link)[off..].starts_with(word) {
            off = 0; // not the rest of that link: drop it, this fragment is no link
            continue;
        }
        off += word.len();
        if off >= body(link).len() {
            off = 0;
            k += 1;
        }
        out.push(Hit {
            y,
            x0,
            x1,
            what: What::Link(link.url.clone()),
        });
    }
    out
}

/// the click on a line's youtube logo: the cells of its picture, on the first row that holds one, open the video.
/// `rows` are each row's screen row and its reserved picture slots. the picture is drawn only once it is built, so
/// a click before that finds nothing (the letter stands in the slot until then)
pub(crate) fn logo_hit(rows: &[(u16, &[crate::layout::Place])], url: &str) -> Option<Hit> {
    let own = crate::emote::logo::url(Platform::Youtube);
    rows.iter().find_map(|(y, places)| {
        places.iter().find(|p| p.key.starts_with(own)).map(|p| Hit {
            y: *y,
            x0: p.col,
            x1: p.col + p.w,
            what: What::Link(url.to_string()),
        })
    })
}

/// a left click at screen cell (col, row) with nothing held.
#[cfg(test)]
pub(crate) fn click(app: &mut App, col: u16, row: u16) {
    click_with(app, col, row, KeyModifiers::NONE);
}

/// a left click with `mods` held (the terminal says them when it can). only while composing or reading chat: a
/// list, card or picker owns the screen then and a click through it would be a surprise. ctrl or shift only
/// mean something on a send chip (add it beside the rest); on anything else a held key is no click.
pub(crate) fn click_with(app: &mut App, col: u16, row: u16, mods: KeyModifiers) {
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
            What::ClosePred(id) => What::ClosePred(id.clone()),
            What::Chip(i) => What::Chip(*i),
        })
    });
    if let Some(What::Chip(i)) = hit {
        let add =
            mods.intersects(KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::SUPER);
        return crate::input::press_chip(app, i, add);
    }
    if !mods.is_empty() {
        return;
    }
    match hit {
        Some(What::ClosePred(id)) => app.preds.close(&id),
        Some(What::Link(url)) => crate::input::open_link(app, &url),
        Some(What::Name(p, user)) => crate::card::open_named_on(app, p, &user),
        Some(What::Chip(_)) | None => {}
    }
}

#[cfg(test)]
mod tests;
