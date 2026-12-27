//! `w` on the whispers tab: the list of your conversations, newest first (the site's dm inbox) — who, how
//! many of theirs you have not read, their newest line and how long ago. j/k move, enter opens one: the tab
//! then shows only that conversation, both ways (its lines are asked for when none were loaded), and what you
//! type there goes to them. esc shows every conversation again. twitch whispers and heatsync dms are listed
//! alike; a group is not (the site's list of two-person threads).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::social::{self, Contact, Convo};
use heatsync_core::TabKind;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, InputMode};
use crate::palette;

fn on_whispers(app: &App) -> bool {
    app.channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Whispers)
}

/// the one plain line an empty whispers tab says, whichever login there is (`devwhispers::empty_line`): what
/// fills it, or what is missing and the one command that gets it. none once the tab holds a line.
pub(crate) fn signed_out(app: &App) -> Option<&str> {
    let ch = app.channels.get(app.focus)?;
    if ch.kind != TabKind::Whispers || !ch.messages.is_empty() {
        return None;
    }
    crate::devwhispers::empty_line(app)
}

/// `w`: open the list (on the whispers tab only, once the history has said who).
pub(crate) fn open(app: &mut App) {
    if !on_whispers(app) {
        app.status = Some(tr("convos.only_whispers").into());
        return;
    }
    if crate::talk::client(app).is_none() {
        // the list is the heatsync inbox: a twitch login alone has its whispers, and none of this
        app.status = Some(
            if crate::devwhispers::dms_need_heatsync(app) {
                tr("whispers.need_heatsync")
            } else {
                tr("input.talk_no_login")
            }
            .into(),
        );
        return;
    }
    if app.special.inbox.is_none() {
        app.status = Some(tr("input.status_working").into());
        return;
    }
    app.special.convos = Some(0);
    app.mode = InputMode::Convos;
    app.status = None;
}

fn list(app: &App) -> &[Convo] {
    app.special.inbox.as_deref().unwrap_or_default()
}

pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let Some(mut at) = app.special.convos else {
        app.mode = InputMode::Normal;
        return;
    };
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let half = (app.view_h.get() as usize / 2).max(1);
    let end = list(app).len().saturating_sub(1);
    match k.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            app.special.convos = None;
            app.mode = InputMode::Normal;
            return;
        }
        KeyCode::Enter => {
            if let Some(c) = list(app).get(at) {
                let who = c.who.clone();
                app.special.convos = None;
                app.mode = InputMode::Normal;
                show(app, who);
            }
            return;
        }
        KeyCode::Char('j') | KeyCode::Down => at = (at + 1).min(end),
        KeyCode::Char('k') | KeyCode::Up => at = at.saturating_sub(1),
        KeyCode::Char('d') if ctrl => at = (at + half).min(end),
        KeyCode::Char('u') if ctrl => at = at.saturating_sub(half),
        KeyCode::Char('g') | KeyCode::Home => at = 0,
        KeyCode::Char('G') | KeyCode::End => at = end,
        _ => {}
    }
    app.special.convos = Some(at);
}

/// the whispers tab shows only the conversation with `who`, from its newest line; theirs are read now.
fn show(app: &mut App, who: Contact) {
    let Some(ch) = app.channels.get_mut(app.focus) else {
        return;
    };
    app.search.from = ch.view;
    ch.view = None;
    if let Some(c) = app
        .special
        .inbox
        .as_mut()
        .and_then(|l| l.iter_mut().find(|c| same(&c.who, &who)))
    {
        c.unread = 0;
    }
    crate::talk::older_of(app, &who);
    app.search.open_with(who);
}

fn same(a: &Contact, b: &Contact) -> bool {
    a.dm == b.dm && a.id == b.id
}

/// a line in a conversation, live (`theirs`: from them, not your own told back): the list moves it to the
/// top; one of theirs is unread unless that conversation is open in front of you.
pub(crate) fn heard(app: &mut App, who: &Contact, text: &str, theirs: bool) {
    let open = on_whispers(app) && app.search.with.as_ref().is_some_and(|w| same(w, who));
    let now = crate::clock::now_secs() as i64;
    if let Some(l) = app.special.inbox.as_mut() {
        social::heard(l, who, text, now, theirs && !open);
    }
}

/// the header, then a row per conversation that fits in `h`, scrolled to keep the cursor row on screen:
/// `name  3 new  newest line  5h`. the cursor row is reversed.
pub(crate) fn lines(app: &App, w: u16, h: u16) -> Vec<Line<'static>> {
    let l = list(app);
    let cursor = app.special.convos.unwrap_or(0);
    let mut out = vec![Line::from(Span::styled(
        format!(" {} ", trf("convos.head", &[("n", &l.len().to_string())])),
        palette::TAG,
    ))];
    if l.is_empty() {
        out.push(Line::from(Span::styled(
            format!(" {}", tr("convos.empty")),
            palette::DIM,
        )));
        return out;
    }
    let room = (h as usize).saturating_sub(out.len()).max(1);
    let start = (cursor + 1).saturating_sub(room);
    let now = crate::clock::now_secs() as i64;
    let name_w = l
        .iter()
        .map(|c| c.who.name.width())
        .max()
        .unwrap_or(0)
        .min(20);
    for (i, c) in l.iter().enumerate().skip(start).take(room) {
        let mut name = c.who.name.clone();
        while name.width() > name_w {
            name.pop();
        }
        let pad = " ".repeat(name_w - name.width());
        let new = if c.unread > 0 {
            format!(
                "  {}",
                trf("convos.unread", &[("n", &c.unread.to_string())])
            )
        } else {
            String::new()
        };
        let when = if c.at > 0 {
            format!("  {}", crate::card::ago(now, c.at))
        } else {
            String::new()
        };
        let head = format!(" {name}{pad}{new}  ");
        let room_for_line = (w as usize).saturating_sub(head.width() + when.width());
        let mut last = c.last.clone();
        while last.width() > room_for_line {
            last.pop();
        }
        let sel = i == cursor;
        let style = |s| if sel { palette::SEL } else { s };
        out.push(Line::from(vec![
            Span::styled(format!(" {name}{pad}"), style(palette::TEXT)),
            Span::styled(new, style(palette::HEAD)),
            Span::styled(format!("  {last}"), style(palette::TEXT)),
            Span::styled(when, style(palette::DIM)),
        ]));
    }
    out
}

#[cfg(test)]
mod tests;
