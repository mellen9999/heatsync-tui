//! keys: which mode a keypress goes to, the normal-mode keys, tab moves, paste.
//! the work they start lives in the files beside this one.

#[cfg(test)]
mod boxkeys_tests;
mod cursor;
#[cfg(test)]
mod dmmention_tests;
mod lineact;
#[cfg(test)]
mod lineact_tests;
mod linemenu;
#[cfg(test)]
mod linemenu_tests;
mod lists;
mod modrun;
mod nuke;
#[cfg(test)]
mod nuke_tests;
mod send;
#[cfg(test)]
mod slash_tests;
mod status;
mod tabs;
#[cfg(test)]
mod tests;
mod visual;
#[cfg(test)]
mod visual_tests;
mod watch;

use crate::app::{App, Feed, InputMode};
use crate::pager::Step;
use crate::save_state;
use crate::{key, special};
use crossterm::event::{KeyCode, KeyModifiers};
use cursor::cursor_key;
pub(crate) use cursor::{cursor_line, drain_open_fails, group_prefill, open_link};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{edit, scroll};
pub(crate) use lineact::{
    key as person_key, prefill, reason_key as ban_reason_key, withdraw as withdraw_ban, Who,
};
#[cfg(test)]
pub(crate) use lists::local_walk;
use lists::{
    complete_step, emotes_key, follow_cmd_list, list_key, open_picker, open_tab_list, pick_key,
};
pub(crate) use lists::{drain_picker, drop_stale_list, request_list_pics, tab_again};
pub(crate) use modrun::{mod_room, row_room};
#[cfg(test)]
pub(crate) use send::kick_text;
pub(crate) use send::send_focused;
pub(crate) use send::{
    answered_from, can_send, give_back, legs_here, press_chip, record_use, sits_out,
};
use send::{resend_refused, send_to_key};
use tabs::{close_channel, manage_delete, manage_move};
pub(crate) use tabs::{open_channel, start_sub};
pub(crate) use visual::bounds as range_bounds;

#[derive(PartialEq)]
pub(crate) enum Flow {
    Continue,
    Quit,
}

/// dispatch a keypress by mode. Normal = navigation; Insert = compose a message;
/// Pick = the live-channel picker, Search = type a `/` pattern. in normal mode j/k and h/l
/// (and the arrows) all change channel; the line-by-line cursor is `v`.
pub(crate) fn handle_key(app: &mut App, k: crossterm::event::KeyEvent) -> Flow {
    let rev = app.line.history_rev();
    let from = crate::pager::tab_id(app);
    let whispers = app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == heatsync_core::TabKind::Whispers);
    app.line.set_whispering(whispers);
    let flow = handle_key_inner(app, k);
    crate::found::note_key(app, std::time::Instant::now());
    crate::pager::left(app, from);
    // the demo keeps no history: its sent lines are not the person's
    if app.line.history_rev() != rev && matches!(app.feed, Feed::Live { .. }) {
        crate::config::save_history_later(&app.line.saved_history());
    }
    flow
}

/// the longest paste taken: a chat line is a few hundred characters, so a page of text pasted by
/// mistake lands as its first part instead of a wall.
const PASTE_MAX: usize = 2000;

/// text pasted into the terminal (bracketed paste, so it arrives whole and not as keystrokes). it goes
/// into the box as text: line breaks and tabs become one space, other control characters go, nothing is
/// sent and no key in it does anything. the composer, the search box, the `o` box and a channel being
/// renamed take text; anywhere else a paste is dropped, never read as commands.
pub(crate) fn paste(app: &mut App, text: &str) {
    let mut flat = String::new();
    for c in text.chars().take(PASTE_MAX) {
        match c {
            '\n' | '\r' | '\t' => {
                if !flat.ends_with(' ') {
                    flat.push(' ');
                }
            }
            c if c.is_control() => {}
            c => flat.push(c),
        }
    }
    if flat.is_empty() {
        return;
    }
    match app.mode {
        InputMode::Insert => {
            let at = app.line.cursor();
            app.line.replace_range(at, at, &flat);
            app.completion = None;
            app.tab_pick = None;
            crate::found::end_walk(app);
            app.picks.prune(&app.line.text());
            app.status = None;
            crate::found::note_key(app, std::time::Instant::now());
        }
        InputMode::Search => {
            let mut q = app.search.query.clone();
            q.push_str(&flat);
            app.search.set(&q);
            if let Some(ch) = app.channels.get_mut(app.focus) {
                ch.view = None;
            }
        }
        // the `o` box and a channel being renamed take a pasted name or channel address
        InputMode::Pick => {
            if let Some(p) = app.picker.as_mut() {
                p.paste(flat.trim());
            }
        }
        // a pasted address names the whole channel: it replaces the name being edited
        InputMode::SlotEdit(_) => {
            let t = flat.trim();
            if crate::picker::is_address(t) {
                app.input = t.to_string();
            } else {
                app.input.push_str(t);
            }
        }
        _ => {}
    }
}

fn handle_key_inner(app: &mut App, k: crossterm::event::KeyEvent) -> Flow {
    // the one question a sign-in asks (bring this machine's emotes into the account?) while it shows
    if crate::listsync::answer(app, &k) {
        return Flow::Continue;
    }
    if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
        return Flow::Quit;
    }
    // the shell's own key for "put this in the background": raw mode hands it to us as a key
    if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('z') {
        crate::intr::ask_stop();
        return Flow::Continue;
    }
    // the hint letters are up: this key picks one, or ends them
    if app.hints {
        crate::hints::key(app, k.code);
        return Flow::Continue;
    }
    // a `/nuke` asked: only enter answers it
    if k.code != KeyCode::Enter {
        app.nuke_ask = None;
    }
    if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('l') {
        crate::intr::ask_redraw();
        return Flow::Continue;
    }
    // f1 or ctrl+/ (most terminals send ctrl+/ as ctrl+7) opens the key list from the chat, the box or
    // the cursor, as `?` does in the chat; again closes it
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if k.code == KeyCode::F(1) || (ctrl && matches!(k.code, KeyCode::Char('/' | '7'))) {
        match app.mode {
            InputMode::Keys(_) => app.mode = InputMode::Normal,
            InputMode::Normal | InputMode::Insert | InputMode::Cursor => {
                app.mode = InputMode::Keys(0);
                app.status = None;
            }
            _ => {}
        }
        return Flow::Continue;
    }
    match app.mode {
        // the composer is a vi line editor: it owns insert vs normal, and only
        // tells us when the line should be sent or put away.
        InputMode::Insert => {
            // alt-enter sends the legs of the last refused line again
            if k.code == KeyCode::Enter && k.modifiers.contains(KeyModifiers::ALT) {
                resend_refused(app);
                return Flow::Continue;
            }
            // an open emote list takes its keys first; any other key closes it and types.
            if app.tab_pick.is_some() && list_key(app, k.code) {
                return Flow::Continue;
            }
            // tab walks emote/username completion; any other key ends the walk.
            match k.code {
                KeyCode::Tab => {
                    if app.tab_list && open_tab_list(app) {
                        return Flow::Continue;
                    }
                    complete_step(app, 1);
                    return Flow::Continue;
                }
                KeyCode::BackTab => {
                    complete_step(app, -1);
                    return Flow::Continue;
                }
                _ => {
                    app.completion = None;
                    crate::found::end_walk(app);
                }
            }
            if !matches!(k.code, KeyCode::Esc | KeyCode::Enter) {
                app.status = None; // typing dismisses the last command's reply
            }
            if send_to_key(app, &k) {
                return Flow::Continue;
            }
            // Keys core has no vocabulary for (F-keys, Insert) are dropped
            // rather than widening the editing model to carry them.
            let Some(ck) = key::to_core(k) else {
                return Flow::Continue;
            };
            let before = app.line.text();
            // the box's pictures are its editor's positions: read as drawn, before the key moves over them
            crate::boxpics::sync(app);
            match app.line.key(ck) {
                edit::Act::Continue => {
                    // a pick whose word left the box is over: the name typed again is a typed word
                    app.picks.prune(&app.line.text());
                    follow_cmd_list(app, before)
                }
                edit::Act::Send => return send_focused(app),
                edit::Act::Leave => {
                    app.mode = InputMode::Normal;
                    app.reply = None;
                }
            }
        }
        InputMode::Pick => pick_key(app, k),
        InputMode::Emotes => emotes_key(app, k),
        InputMode::Panel => crate::panel::key(app, k),
        InputMode::Sets => crate::setact::key(app, k),
        InputMode::Convos => crate::convos::key(app, k),
        InputMode::Archive => crate::archive::key(app, k),
        InputMode::Keys(at) => keys_key(app, k, at),
        InputMode::Card => crate::card::key(app, k),
        InputMode::Settings => crate::settings::key(app, k),
        InputMode::FollowEvents => crate::followevents::key(app, k),
        InputMode::Tour => crate::tour::key(app, k),
        InputMode::Search => crate::searchkeys::key(app, k),
        InputMode::Cursor => return cursor_key(app, k),
        // rover-style channel manager: j/k move, enter open, a add, x leave,
        // e edit slots, K/J reorder, esc back.
        InputMode::Manage => {
            let last = app.channels.len().saturating_sub(1);
            match k.code {
                KeyCode::Esc | KeyCode::Char('q') => app.mode = InputMode::Normal,
                KeyCode::Char('j') | KeyCode::Down => {
                    app.manage_cursor = (app.manage_cursor + 1).min(last)
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    app.manage_cursor = app.manage_cursor.saturating_sub(1)
                }
                KeyCode::Char('g') | KeyCode::Home => app.manage_cursor = 0,
                KeyCode::Char('G') | KeyCode::End => app.manage_cursor = last,
                KeyCode::Enter | KeyCode::Char('l') => {
                    if !app.channels.is_empty() {
                        app.focus = app.manage_cursor.min(last);
                        app.mode = InputMode::Normal;
                    }
                }
                // o joins here too — same key as normal mode.
                KeyCode::Char('a') | KeyCode::Char('o') => open_picker(app),
                KeyCode::Char('x') => manage_delete(app),
                KeyCode::Char('e') => {
                    // a virtual tab has no sources to retype.
                    let real = app
                        .channels
                        .get(app.manage_cursor)
                        .is_some_and(|c| !c.kind.is_special());
                    if real {
                        app.mode = InputMode::SlotPick;
                        app.status = None;
                    }
                }
                KeyCode::Char('K') => manage_move(app, -1),
                KeyCode::Char('J') => manage_move(app, 1),
                _ => {}
            }
        }
        // which of the row's source slots to edit, or `+` for another channel.
        InputMode::SlotPick => crate::slots::pick_key(app, k),
        // retype one slot's name; enter applies, empty clears, esc backs out.
        InputMode::SlotEdit(slot) => crate::slots::edit_key(app, k, slot),
        InputMode::Normal => return normal_key(app, k),
    }
    Flow::Continue
}

/// move the focused tab's view by `step` (a page, half a page, the top, live).
fn scrollback(app: &mut App, step: Step) -> Flow {
    crate::pager::go(app, step);
    // past the oldest whisper held: ask for older ones
    if matches!(step, Step::Top | Step::Page(..=-1) | Step::Half(..=-1))
        && app
            .channels
            .get(app.focus)
            .is_some_and(|c| c.kind == heatsync_core::TabKind::Whispers)
        && crate::pager::at_top(app)
    {
        crate::talk::older(app);
    }
    Flow::Continue
}

/// Normal mode: switch channels and enter the other modes. j/k and h/l (and
/// arrows, tab/shift-tab) move between tabs; `v` starts the message cursor. a letter held with ctrl or
/// alt is not that letter's key (only ctrl-u / ctrl-d are bound).
fn normal_key(app: &mut App, k: crossterm::event::KeyEvent) -> Flow {
    if let Some(i) = alt_tab_index(&k) {
        if i < app.channels.len() {
            app.focus = i;
        }
        return Flow::Continue;
    }
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    // the keys with ctrl are the ones the key list shows (ctrl-u, ctrl-d, below); every other letter is
    // the plain key, so ctrl-x never closes the tab and ctrl-l never flips the list. ctrl and alt together
    // is how windows reports AltGr, which types characters, so that pair still counts as typing one.
    let chord = ctrl != alt || k.modifiers.contains(KeyModifiers::SUPER);
    if crate::replay::key(app, k) {
        return Flow::Continue;
    }
    match k.code {
        KeyCode::Char('u') if ctrl && !alt => scrollback(app, Step::Half(-1)),
        KeyCode::Char('d') if ctrl && !alt => scrollback(app, Step::Half(1)),
        // the site's search key: the whole archive, without leaving the app
        KeyCode::Char('k') if ctrl && !alt => {
            crate::archive::open(app);
            Flow::Continue
        }
        // the lines that said your name while you were away
        KeyCode::Char('@') if !chord => {
            crate::named::open(app);
            Flow::Continue
        }
        KeyCode::Char(_) if chord => Flow::Continue,
        // the empty follows tab's way in: your twitch follows, read from here (a no-op on other tabs)
        KeyCode::Char('I') => {
            crate::feedimport::key(app);
            Flow::Continue
        }
        KeyCode::Char('q') => Flow::Quit,
        KeyCode::PageUp => scrollback(app, Step::Page(-1)),
        KeyCode::PageDown => scrollback(app, Step::Page(1)),
        KeyCode::Char('/') => {
            crate::searchkeys::open(app);
            Flow::Continue
        }
        KeyCode::Char('n') => {
            crate::searchkeys::step(app, 1);
            Flow::Continue
        }
        KeyCode::Char('N') => {
            crate::searchkeys::step(app, -1);
            Flow::Continue
        }
        KeyCode::Char('r') => scrollback(app, Step::ReadLine),
        KeyCode::Char('R') => {
            if let Some(ch) = app.channels.get_mut(app.focus) {
                ch.read = None;
            }
            Flow::Continue
        }
        KeyCode::Char('g') | KeyCode::Home => scrollback(app, Step::Top),
        KeyCode::Char('G') | KeyCode::End => scrollback(app, Step::Live),
        // j/l/down/right/tab → next channel; k/h/up/left/shift-tab → previous.
        KeyCode::Char('j') | KeyCode::Char('l') | KeyCode::Down | KeyCode::Right | KeyCode::Tab => {
            tab_and_continue(app, 1)
        }
        KeyCode::Char('k')
        | KeyCode::Char('h')
        | KeyCode::Up
        | KeyCode::Left
        | KeyCode::BackTab => tab_and_continue(app, -1),
        KeyCode::Char('i') | KeyCode::Char('a') => {
            app.mode = InputMode::Insert;
            app.line.focus();
            app.status = None;
            Flow::Continue
        }
        KeyCode::Char('o') => {
            open_picker(app);
            Flow::Continue
        }
        // on the mentions tab: jump to where the newest mention came from.
        KeyCode::Enter => {
            special::enter(app);
            Flow::Continue
        }
        KeyCode::Char('x') => {
            close_channel(app);
            Flow::Continue
        }
        // on the whispers tab: every whisper read, on the other devices too
        KeyCode::Char('U') => {
            crate::devsync::whispers_read(app);
            Flow::Continue
        }
        // on the whispers tab: the list of conversations, to open one
        KeyCode::Char('w') => {
            crate::convos::open(app);
            Flow::Continue
        }
        KeyCode::Char('m') => {
            app.mode = InputMode::Manage;
            app.manage_cursor = app.focus;
            Flow::Continue
        }
        KeyCode::Char('f') => {
            crate::hints::start(app);
            Flow::Continue
        }
        KeyCode::Char('v') => {
            if let Some(ch) = app
                .channels
                .get(app.focus)
                .filter(|c| !c.messages.is_empty())
            {
                // from where the view is parked, else from the newest line
                app.cursor = ch.view.unwrap_or_else(|| {
                    scroll::abs_of(ch.seq, ch.messages.len(), ch.messages.len() - 1)
                });
                app.mode = InputMode::Cursor;
                app.status = None;
                (app.count, app.range) = (0, None);
            }
            Flow::Continue
        }
        KeyCode::Char('P') => {
            let hid = app
                .channels
                .get_mut(app.focus)
                .is_some_and(|c| c.dismiss_pin());
            app.status = Some(
                if hid {
                    tr("input.status_pin_hidden")
                } else {
                    tr("input.status_no_pin")
                }
                .into(),
            );
            Flow::Continue
        }
        KeyCode::Char('X') => {
            let now = crate::clock::now_secs() as i64;
            let hid = app
                .channels
                .get(app.focus)
                .and_then(crate::prednet::login_of)
                .filter(|_| app.events.get(heatsync_core::events::Switch::Pred))
                .is_some_and(|l| app.preds.close_shown(&l, now));
            app.status = Some(
                if hid {
                    tr("input.status_pred_hidden")
                } else {
                    tr("input.status_no_pred")
                }
                .into(),
            );
            Flow::Continue
        }
        KeyCode::Char('t') => {
            app.stamps = !app.stamps;
            app.status = Some(trf(
                if app.stamps {
                    "input.status_stamps_on"
                } else {
                    "input.status_stamps_off"
                },
                &[],
            ));
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('H') => {
            app.twelve = !app.twelve;
            app.status = Some(
                tr(if app.twelve {
                    "input.status_clock_12"
                } else {
                    "input.status_clock_24"
                })
                .into(),
            );
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('B') => {
            app.big_lines = !app.big_lines;
            app.status = Some(
                tr(if app.big_lines {
                    "input.status_big_on"
                } else {
                    "input.status_big_off"
                })
                .into(),
            );
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('Q') => {
            crate::quiet::toggle_tab(app);
            Flow::Continue
        }
        KeyCode::Char('S') => {
            crate::quiet::toggle_streamer(app);
            Flow::Continue
        }
        KeyCode::Char('p') => {
            watch::run(app);
            Flow::Continue
        }
        KeyCode::Char('M') => {
            use heatsync_core::modpanel::{Cmd, Screen};
            crate::panel::run(app, Ok(Cmd::Screen(Screen::Tools)));
            Flow::Continue
        }
        KeyCode::Char('s') => {
            crate::settings::open(app);
            Flow::Continue
        }
        KeyCode::Char('L') => {
            app.tab_list = !app.tab_list;
            app.status = Some(
                tr(if app.tab_list {
                    "input.status_tablist_on"
                } else {
                    "input.status_tablist_off"
                })
                .into(),
            );
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('E') => {
            let on = !app.personal.on();
            app.personal.set_on(on);
            app.status = Some(
                tr(if on {
                    "input.status_personal_on"
                } else {
                    "input.status_personal_off"
                })
                .into(),
            );
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('A') => {
            app.alerts.bell = app.alerts.bell.next();
            app.status = Some(crate::alert::bell_status(app.alerts.bell).into());
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('W') => {
            app.alerts.set_title_on(!app.alerts.title);
            app.status = Some(
                tr(if app.alerts.title {
                    "input.status_title_on"
                } else {
                    "input.status_title_off"
                })
                .into(),
            );
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('D') => {
            app.alerts.notify = !app.alerts.notify;
            let key = match (
                app.alerts.notify,
                app.alerts.notify && app.alerts.tmux_hint_due(),
            ) {
                (_, true) => "input.status_notify_tmux",
                (true, _) => "input.status_notify_on",
                (false, _) => "input.status_notify_off",
            };
            app.status = Some(tr(key).into());
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('#') => {
            app.tab_counter = app.tab_counter.next();
            app.status = Some(tr(app.tab_counter.status_key()).into());
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char('T') => {
            app.tab_pos = app.tab_pos.next();
            save_state(app);
            Flow::Continue
        }
        KeyCode::Char(' ') => {
            app.paused = !app.paused;
            Flow::Continue
        }
        KeyCode::Char('?') => {
            app.mode = InputMode::Keys(0);
            app.status = None;
            Flow::Continue
        }
        KeyCode::Esc => {
            app.status = None;
            // a video on the console stops, and its rows go back to the chat
            watch::stop(app);
            if app.search.on.is_some() {
                crate::searchkeys::close(app);
            }
            app.thread = None;
            Flow::Continue
        }
        _ => Flow::Continue,
    }
}

/// the `?` list: j/k scroll, esc / q / ? close.
fn keys_key(app: &mut App, k: crossterm::event::KeyEvent, at: usize) {
    // the list fills the screen above the one-row footer
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let max = crate::keyhelp::max_scroll(cols, rows.saturating_sub(1));
    app.mode = match k.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => InputMode::Normal,
        KeyCode::Char('j') | KeyCode::Down => InputMode::Keys((at + 1).min(max)),
        KeyCode::Char('k') | KeyCode::Up => InputMode::Keys(at.saturating_sub(1)),
        KeyCode::Char('g') | KeyCode::Home => InputMode::Keys(0),
        KeyCode::Char('G') | KeyCode::End => InputMode::Keys(max),
        _ => InputMode::Keys(at),
    };
}

/// alt+1..alt+9 → tab index 0..8.
fn alt_tab_index(k: &crossterm::event::KeyEvent) -> Option<usize> {
    match k.code {
        KeyCode::Char(c @ '1'..='9') if k.modifiers.contains(KeyModifiers::ALT) => {
            Some(c as usize - '1' as usize)
        }
        _ => None,
    }
}

fn tab_and_continue(app: &mut App, delta: i32) -> Flow {
    if delta > 0 {
        next_tab(app)
    } else {
        prev_tab(app)
    }
    Flow::Continue
}

fn next_tab(app: &mut App) {
    if app.focus + 1 < app.channels.len() {
        app.focus += 1;
    }
}

fn prev_tab(app: &mut App) {
    if app.focus > 0 {
        app.focus -= 1;
    }
}
