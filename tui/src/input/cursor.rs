//! the line-by-line message cursor: reply, yank, delete, follow, links.

use super::modrun::{row_room, run_mod_in};
use super::{visual, Flow};
use crate::app::{App, InputMode};
use crate::{hsauth, modcmd, talk};
use crossterm::event::{KeyCode, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::Message;
use heatsync_core::{scroll, TabKind};

/// the message cursor: j/k step a line, ctrl-d/u half a page, g top, G (or esc)
/// back to live. r replies, y yanks, d deletes (mod) — on the line under it; m mutes, B blocks, w
/// whispers its sender, W dms them, @ mentions them, T times them out and X bans them (mod).
pub(super) fn cursor_key(app: &mut App, k: crossterm::event::KeyEvent) -> Flow {
    if app.channels.get(app.focus).is_none() {
        app.mode = InputMode::Normal;
        return Flow::Continue;
    }
    // a ban that was asked for waits on its second X, or a digit naming a ban reason: any other key is a
    // no (the line menu's own keys are not: its ban row is that X)
    if !super::linemenu::is_up(app) && super::lineact::reason_key(app, k.code) {
        return Flow::Continue;
    }
    if k.code != KeyCode::Char('X') && k.code != KeyCode::Enter && !super::linemenu::is_up(app) {
        super::lineact::withdraw(app);
    }
    // so does a delete of your own post or dm line, on its second d
    let second_d = k.code == KeyCode::Char('d') && !k.modifiers.contains(KeyModifiers::CONTROL);
    if !second_d && k.code != KeyCode::Enter && !super::linemenu::is_up(app) {
        crate::ownact::withdraw(app);
    }
    let half = i64::from((app.view_h.get() / 2).max(1));
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let mv = |app: &mut App, d: i64| crate::filters::step_cursor(app, d);
    // the emote menu of the line, while it is up: it takes the keys
    if app.emote_menu.is_some() {
        crate::emotemenu::key(app, k);
        return Flow::Continue;
    }
    // the line's menu, while it is up: it takes the keys, and a pick is that row's key
    if super::linemenu::is_up(app) {
        return match super::linemenu::key(app, k) {
            Some(k) => cursor_key(app, k),
            None => Flow::Continue,
        };
    }
    // the links of the line, while that list is up: it takes the keys
    if app.tab_pick.as_ref().is_some_and(|p| p.is_links()) {
        link_list_key(app, k.code);
        return Flow::Continue;
    }
    // a count before a move (`5j`): the digits wait for it, and any other key spends it
    if !ctrl && visual::digit(app, k.code) {
        return Flow::Continue;
    }
    let n = visual::take_count(app);
    // inside a thread the lines are the chain's: the cursor walks those, `t` / esc go back to the tab
    if app.thread.is_some() {
        match k.code {
            KeyCode::Esc | KeyCode::Char('t') => {
                app.thread = None;
                return Flow::Continue;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                crate::thread::step(app, n);
                return Flow::Continue;
            }
            KeyCode::Char('k') | KeyCode::Up => {
                crate::thread::step(app, -n);
                return Flow::Continue;
            }
            KeyCode::Char('d') if ctrl => {
                crate::thread::step(app, half * n);
                return Flow::Continue;
            }
            KeyCode::Char('u') if ctrl => {
                crate::thread::step(app, -half * n);
                return Flow::Continue;
            }
            KeyCode::Char('g') | KeyCode::Home => {
                crate::thread::step(app, i64::MIN);
                return Flow::Continue;
            }
            _ => {}
        }
    }
    match k.code {
        // a range up: esc ends the range, the cursor stays
        KeyCode::Esc if app.range.is_some() => {
            app.range = None;
            app.status = None;
        }
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('G') => {
            app.thread = None;
            app.range = None;
            app.mode = InputMode::Normal;
        }
        KeyCode::Char('v') if !ctrl => visual::toggle(app),
        KeyCode::Char('t') => crate::thread::open(app),
        KeyCode::Char('c') => crate::card::open(app),
        KeyCode::Char('Y') => crate::copyto::name(app),
        KeyCode::Char('L') => {
            if !visual::links(app) {
                crate::copyto::link_key(app)
            }
        }
        KeyCode::Char('d') if ctrl => mv(app, half * n),
        KeyCode::Char('u') if ctrl => mv(app, -half * n),
        // one step at a time: a count of shown lines, never of the hidden ones between them
        KeyCode::Char('j') | KeyCode::Down => (0..n).for_each(|_| mv(app, 1)),
        KeyCode::Char('k') | KeyCode::Up => (0..n).for_each(|_| mv(app, -1)),
        KeyCode::Char('g') | KeyCode::Home => mv(app, i64::MIN),
        // the mod log: Enter goes to the room of the row under the cursor; the mentions: to that line in
        // its room; anywhere else it folds a run, or opens the line's menu
        KeyCode::Enter
            if app
                .channels
                .get(app.focus)
                .is_some_and(|c| matches!(c.kind, TabKind::ModLog | TabKind::Mentions)) =>
        {
            if let Some(m) = cursor_line(app).cloned() {
                if app.channels[app.focus].kind == TabKind::Mentions && m.note.is_none() {
                    crate::modtab::jump_to_line(app, &m);
                } else {
                    crate::modtab::jump(app, &m);
                }
            }
        }
        KeyCode::Enter => {
            if !crate::runrow::toggle(app) {
                super::linemenu::open(app);
            }
        }
        KeyCode::Char('r') => cursor_reply(app),
        KeyCode::Char('i') if !ctrl => into_box(app),
        KeyCode::Char('C') if !ctrl => visual::copy_thread(app),
        KeyCode::Char('y') => {
            if !visual::yank(app) {
                cursor_yank(app)
            }
        }
        // your own post (or dm line) first; a room's line is a mod's delete
        KeyCode::Char('d') if k.kind != crossterm::event::KeyEventKind::Repeat => {
            if !crate::ownact::delete_key(app) {
                cursor_delete(app)
            }
        }
        KeyCode::Char('d') => {}
        KeyCode::Char('E') if !ctrl && k.kind != crossterm::event::KeyEventKind::Repeat => {
            crate::ownact::edit_key(app)
        }
        KeyCode::Char('E') => {}
        KeyCode::Char('b') => cursor_block_emote(app),
        KeyCode::Char('o') => cursor_links(app),
        KeyCode::Char('e') => crate::emotemenu::open(app),
        KeyCode::Char('h') => crate::eventhide::run(app),
        // the person behind the line: mute, block, whisper, dm, mention; a mod's timeout and ban
        KeyCode::Char(c @ ('m' | 'B' | 'w' | 'W' | '@' | 'T' | 'X')) if !ctrl => {
            return super::lineact::cursor(app, KeyCode::Char(c));
        }
        KeyCode::Char('p') => crate::paintoff::toggle(app),
        // a mod pins the line for the room
        // (a held key repeats: only the press asks or pins)
        KeyCode::Char('P') if !ctrl && k.kind != crossterm::event::KeyEventKind::Repeat => {
            crate::pin::line(app)
        }
        KeyCode::Char('P') if !ctrl => {}
        // a held key repeats: only the press follows
        KeyCode::Char('f') if k.kind != crossterm::event::KeyEventKind::Repeat => {
            cursor_follow(app)
        }
        KeyCode::Char('f') => {}
        // a feed post's own actions; a held key repeats, only the press acts
        KeyCode::Char(c @ ('+' | 's' | 'S' | 'R' | '!' | 'Q'))
            if !ctrl && k.kind != crossterm::event::KeyEventKind::Repeat =>
        {
            match c {
                '+' => crate::feedact::vote(app),
                's' => crate::feedact::save(app, true),
                'S' => crate::feedact::save(app, false),
                'R' => crate::feedact::start(app, "react"),
                'Q' => crate::feedact::quote_key(app),
                // a feed post is reported as a post; a chat line reports the person who said it
                _ if crate::feedact::post_here(app).is_none() => crate::card::report_person(app),
                _ => crate::feedact::start(app, "report"),
            }
        }
        KeyCode::Char('+' | 's' | 'S' | 'R' | '!' | 'Q') => {}
        // a feed post's tag: follow it
        KeyCode::Char('#') if !ctrl && k.kind != crossterm::event::KeyEventKind::Repeat => {
            crate::tagact::key(app)
        }
        KeyCode::Char('#') => {}
        _ => {}
    }
    Flow::Continue
}

/// `i`: the line's words go into the box at the caret, the draft around them kept (the site's
/// copy → input). the cursor ends; the box is where you type.
fn into_box(app: &mut App) {
    let Some(text) = cursor_line(app)
        .filter(|m| m.note.is_none())
        .map(|m| m.text.trim().to_string())
        .filter(|t| !t.is_empty())
    else {
        app.status = Some(tr("input.into_box_none").into());
        return;
    };
    app.thread = None;
    app.range = None;
    app.mode = InputMode::Insert;
    let at = app.line.cursor();
    let draft: Vec<char> = app.line.text().chars().collect();
    // a space between the words and the draft on either side, never two
    let pad = |c: Option<&char>| {
        if c.is_some_and(|c| !c.is_whitespace()) {
            " "
        } else {
            ""
        }
    };
    let put = format!(
        "{}{text}{}",
        pad(at.checked_sub(1).and_then(|i| draft.get(i))),
        pad(draft.get(at))
    );
    app.line.replace_range(at, at, &put);
    app.line.focus();
    app.status = None;
}

/// `f`: follow whoever sent the line under the cursor (`/unfollow` takes it back).
fn cursor_follow(app: &mut App) {
    if let Some(m) = cursor_line(app).cloned() {
        crate::follow::line(app, &m);
    }
}

/// `o`: the links of the line under the cursor, listed with the host each opens (a lookalike shows in
/// its `xn--` form) — enter opens the highlighted one, esc closes. none, or none that may open, says so.
fn cursor_links(app: &mut App) {
    let Some(text) = cursor_line(app).map(|m| m.text.clone()) else {
        return;
    };
    let found = heatsync_core::links::find(&text);
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut refusal = None;
    for l in &found {
        match crate::openurl::target(&l.url) {
            Ok(t) if !rows.iter().any(|r| r.1 == t.url) => rows.push((t.host, t.url)),
            Ok(_) => {}
            Err(e) => {
                refusal.get_or_insert(e);
            }
        }
    }
    app.tab_pick = crate::tablist::Pick::open_links(rows, &app.line.text(), app.focus);
    app.status = match (&app.tab_pick, refusal) {
        (Some(_), _) => None,
        // links were there but none may open: say why, in the refusal's own words
        (None, Some(why)) => Some(why),
        (None, None) => Some(tr("input.status_link_none").into()),
    };
}

/// a key while the list of links is up: arrows, j/k or tab move, enter opens, esc closes.
fn link_list_key(app: &mut App, code: KeyCode) {
    let Some(p) = app.tab_pick.as_mut() else {
        return;
    };
    match code {
        KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => p.step(1),
        KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => p.step(-1),
        KeyCode::Enter => {
            let url = p.link().map(str::to_string);
            app.tab_pick = None;
            if let Some(url) = url {
                open_link(app, &url);
            }
        }
        KeyCode::Esc | KeyCode::Char('q') => app.tab_pick = None,
        _ => {}
    }
}

/// open one link now: the host first in the status line, then the browser; a failure replaces it.
pub(crate) fn open_link(app: &mut App, url: &str) {
    let target = crate::openurl::target(url);
    let host = target.as_ref().map(|t| t.host.clone()).unwrap_or_default();
    // a video link plays in mpv when it is installed; everything else, the browser
    if let Ok(t) = &target {
        if crate::player::try_play(&t.url, &app.open_tx) {
            app.status = Some(trf("input.status_playing", &[("host", &host)]));
            return;
        }
    }
    app.status = Some(trf("input.status_link_opening", &[("host", &host)]));
    if let Err(e) = crate::openurl::open(url, &app.open_tx) {
        app.status = Some(e);
    }
}

/// an opener that exited without success, or mpv that gave a link to the browser (its thread said so):
/// the opening line gives way to the truth.
pub(crate) fn drain_open_fails(app: &mut App) {
    while let Ok(line) = app.open_rx.try_recv() {
        app.status = Some(line);
    }
}

/// the line under the cursor.
pub(crate) fn cursor_line(app: &App) -> Option<&Message> {
    let ch = app.channels.get(app.focus)?;
    let i = scroll::index_of(ch.seq, ch.messages.len(), app.cursor)?;
    ch.messages.get(i)
}

/// `b`: block an emote on the line under the cursor.
fn cursor_block_emote(app: &mut App) {
    let Some((text, refs)) = cursor_line(app).map(|m| (m.text.clone(), m.refs().clone())) else {
        return;
    };
    crate::blocks::cursor_block(app, &text, &refs);
}

/// `r`: compose a reply to the line under the cursor.
fn cursor_reply(app: &mut App) {
    let target = cursor_line(app)
        .filter(|m| m.note.is_none() && !m.user.is_empty())
        // a feed post's row in a chat tab has no room id: its answer goes to the post
        .and_then(|m| {
            let id =
                m.id.clone()
                    .or_else(|| (!m.extra.post.is_empty()).then(|| m.extra.post.clone()))?;
            Some((id, m.user.clone()))
        });
    // a group dm's line is the group's: the answer goes to its thread
    if let Some(m) = cursor_line(app).filter(|m| {
        m.tags
            .iter()
            .any(|t| t.kind == heatsync_core::TagKind::Group)
    }) {
        match group_prefill(m) {
            Some(cmd) => super::lineact::prefill(app, &cmd),
            None => app.status = Some(tr("special.group_reply").into()),
        }
        return;
    }
    // a whispers / dm row has no message id: `r` fills in `/w <them> ` instead.
    if let Some(cmd) = cursor_line(app).and_then(talk::reply_prefill) {
        super::lineact::prefill(app, &cmd);
        return;
    }
    match target {
        Some(t) => {
            app.reply = Some(t);
            app.mode = InputMode::Insert;
            app.line.focus();
            app.status = None;
        }
        None => app.status = Some(tr("input.status_cant_reply").into()),
    }
}

/// what `r` on a group's line puts in the box: `/group #<thread> `, when the line knows its thread.
pub(crate) fn group_prefill(m: &Message) -> Option<String> {
    let t = &m.extra.dm_thread;
    (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())).then(|| format!("/group #{t} "))
}

/// `y`: copy the line's text.
fn cursor_yank(app: &mut App) {
    let Some(m) = cursor_line(app) else { return };
    let text = if m.text.is_empty() {
        m.note.as_ref().map(|n| n.what.clone()).unwrap_or_default()
    } else {
        m.text.clone()
    };
    app.status = Some(match crate::copyto::clip(&text) {
        Ok(via) => crate::copyto::said(via, trf("input.status_yanked", &[("via", via)])),
        Err(e) => e,
    });
}

/// `d`: delete the line (a mod action) — only when it has an id.
fn cursor_delete(app: &mut App) {
    // the line's own room: a delete never lands in some other channel of the tab
    let line = cursor_line(app)
        .and_then(|m| Some((m.id.clone()?, row_room(app.channels.get(app.focus)?, m)?)));
    match line {
        Some((id, room)) => run_mod_in(
            app,
            modcmd::Parsed::Run(hsauth::ModAction::Delete, id),
            false,
            Some(room),
        ),
        None => app.status = Some(tr("input.status_cant_delete").into()),
    }
}
