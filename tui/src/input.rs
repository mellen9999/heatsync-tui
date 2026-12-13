use crate::app::{App, Feed, InputMode};
use crate::feed::{spawn_emote_fetch, spawn_history, spawn_pin};
use crate::net::Sub;
use crate::pager::Step;
use crate::{hsauth, key, modcmd, net, picker, special, talk};
use crate::{parse_sub, save_state};
use crossterm::event::{KeyCode, KeyModifiers};
use heatsync_core::complete::Completion;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{clip, edit, scroll, slash, TabKind};
use heatsync_core::{Channel, Message, Platform};
use std::time::Instant;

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
    let flow = handle_key_inner(app, k);
    crate::pager::left(app, from);
    // the demo keeps no history: its sent lines are not the person's
    if app.line.history_rev() != rev && matches!(app.feed, Feed::Live { .. }) {
        crate::config::save_history(app.line.history());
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
            app.status = None;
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
                p.filter.push_str(flat.trim());
                p.cursor = 0;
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
    if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
        return Flow::Quit;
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
                _ => app.completion = None,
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
            match app.line.key(ck) {
                edit::Act::Continue => follow_cmd_list(app, before),
                edit::Act::Send => return send_focused(app),
                edit::Act::Leave => {
                    app.mode = InputMode::Normal;
                    app.reply = None;
                }
            }
        }
        InputMode::Pick => pick_key(app, k),
        InputMode::Emotes => emotes_key(app, k),
        InputMode::Keys(at) => keys_key(app, k, at),
        InputMode::Card => crate::card::key(app, k),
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
    match k.code {
        KeyCode::Char('u') if ctrl && !alt => scrollback(app, Step::Half(-1)),
        KeyCode::Char('d') if ctrl && !alt => scrollback(app, Step::Half(1)),
        KeyCode::Char(_) if chord => Flow::Continue,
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
        KeyCode::Char('m') => {
            app.mode = InputMode::Manage;
            app.manage_cursor = app.focus;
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

/// `/emotes`: the list opens at once (loading) and fills when the fetch lands.
/// signed out, it says so instead of opening an empty box.
fn open_emotes(app: &mut App) {
    let Some(c) = crate::inventory::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    app.status = None;
    app.mode = InputMode::Emotes;
    app.emote_list.start(move || c.emotes());
}

fn emotes_key(app: &mut App, k: crossterm::event::KeyEvent) {
    let half = (app.view_h.get() as usize / 2).max(1);
    let Some(l) = &mut app.emote_list.open else {
        app.mode = InputMode::Normal;
        return;
    };
    if let crate::emotelist::Action::Close = l.key(k, half) {
        app.emote_list.open = None;
        app.mode = InputMode::Normal;
    }
}

/// `o`: open the picker. a copy fetched under 30s ago is used as is; an older
/// one shows while a fresh fetch runs off-thread.
fn open_picker(app: &mut App) {
    app.status = None;
    app.mode = InputMode::Pick;
    if let Some(f) = app.pick_cache.fresh() {
        app.picker = Some(picker::Picker::new(Some(f.clone()), false));
        return;
    }
    app.picker = Some(picker::Picker::new(app.pick_cache.any().cloned(), true));
    if app.pick_inflight {
        return;
    }
    app.pick_inflight = true;
    // the demo never touches the network: a fixed list answers at once
    if matches!(app.feed, Feed::Mock(_)) {
        let _ = app.pick_tx.send(picker::demo());
        return;
    }
    let mine: Vec<(Platform, String)> = app
        .channels
        .iter()
        .flat_map(|c| c.subs().map(|(p, n)| (p, n.to_string())))
        .collect();
    let tx = app.pick_tx.clone();
    let hs = app.hs.clone();
    std::thread::spawn(move || {
        let _ = tx.send(picker::fetch(&mine, hs.as_ref()));
    });
}

pub(crate) fn drain_picker(app: &mut App) {
    while let Ok(f) = app.pick_rx.try_recv() {
        app.pick_inflight = false;
        // a failed fetch must not pin an empty list for 30s.
        if f.error.is_none() {
            app.pick_cache = picker::Cache(Some((Instant::now(), f.clone())));
        }
        if let Some(p) = &mut app.picker {
            p.set(f);
        }
    }
}

fn pick_key(app: &mut App, k: crossterm::event::KeyEvent) {
    let Some(p) = &mut app.picker else {
        app.mode = InputMode::Normal;
        return;
    };
    match p.key(k) {
        picker::Action::None => {}
        picker::Action::Close => {
            app.picker = None;
            app.mode = InputMode::Normal;
        }
        picker::Action::Join(spec) => {
            app.picker = None;
            app.mode = InputMode::Normal;
            crate::openchan::open(app, &spec);
        }
        picker::Action::Merge(spec) => {
            app.picker = None;
            app.mode = InputMode::Normal;
            // the current tab's own sources + the new one: open_channel folds
            // the extras into the existing tab.
            let cur: Vec<String> = app
                .channels
                .get(app.focus)
                .map(|c| c.subs().map(|(p, n)| picker::spec_of(p, n)).collect())
                .unwrap_or_default();
            let tok = if cur.is_empty() {
                spec
            } else {
                format!("{}+{spec}", cur.join("+"))
            };
            open_channel(app, &tok);
        }
    }
}

/// open (or focus, if already open) a tab by `name` / `kick:name` /
/// `yt:id`, or a `+`-joined merge of several. an explicit add: it persists.
pub(crate) fn open_channel(app: &mut App, tok: &str) {
    let (subs, mut full) = crate::parse_tab_capped(tok);
    let Some((platform, name)) = subs.first().cloned() else {
        return;
    };
    // a tab already carrying the primary sub upgrades in place: any sources it
    // doesn't have yet merge into it — `kick:a` open, then `kick:a+yt:x`
    // typed, and the existing tab becomes the merge instead of a dead focus.
    if let Some(i) = app.channels.iter().position(|c| c.matches(platform, &name)) {
        let mut held: Vec<Platform> = app.channels[i].subs().map(|(p, _)| p).collect();
        let mut fresh: Vec<Sub> = Vec::new();
        for (p, n) in subs
            .into_iter()
            .filter(|(p, n)| !app.channels[i].matches(*p, n))
        {
            if heatsync_core::tablegs::room_for(&held, p) {
                held.push(p);
                fresh.push((p, n));
            } else if full.is_none() {
                full = Some(crate::tab_full(&held, p));
            }
        }
        for (p, n) in &fresh {
            start_sub(app, *p, n);
        }
        app.channels[i].extra.extend(fresh);
        app.focus = i;
        if full.is_some() {
            app.status = full;
        }
        save_state(app);
        return;
    }
    add_tab(app, &subs);
    if full.is_some() {
        app.status = full;
    }
    save_state(app);
}

/// join `subs` as a new tab at the end and focus it. the one place a tab is born.
pub(crate) fn add_tab(app: &mut App, subs: &[Sub]) {
    let Some((platform, name)) = subs.first() else {
        return;
    };
    let mut ch = Channel::new(name, *platform, 200);
    ch.extra = subs[1..].to_vec();
    for (p, n) in ch.subs() {
        start_sub(app, p, n);
    }
    app.channels.push(ch);
    // seeded with globals now; channel sets merge in async (spawn_emote_fetch).
    app.emotes.push(app.globals.clone().into());
    app.focus = app.channels.len() - 1;
}

/// subscribe one source over the live WS and start its emote + history fetches
/// (shared by open, merge-upgrade, and slot edits).
pub(crate) fn start_sub(app: &App, p: Platform, n: &str) {
    if let Some(out) = &app.out {
        let _ = out.send(net::Outbound::Join {
            platform: p,
            channel: n.to_string(),
        });
    }
    if matches!(app.feed, Feed::Mock(_)) {
        return;
    }
    if p != Platform::Youtube {
        spawn_emote_fetch(&app.emote_tx, p, n.to_string());
        spawn_pin(&app.pin_tx, p, n.to_string());
    }
    if crate::feed::has_history(p, n) {
        spawn_history(&app.hist_tx, p, n.to_string());
    }
}

/// leave the channel under the Manage cursor.
fn manage_delete(app: &mut App) {
    if app.channels.is_empty() {
        return;
    }
    let i = app.manage_cursor.min(app.channels.len() - 1);
    part_subs(&app.out, &app.channels[i]);
    special::on_close(app, i);
    app.channels.remove(i);
    app.emotes.remove(i);
    let last = app.channels.len().saturating_sub(1);
    app.manage_cursor = i.min(last);
    app.focus = app.focus.min(last);
    save_state(app);
}

/// reorder the channel under the cursor by `delta` (-1 up, +1 down), keeping the
/// active channel and cursor pointed at the same items.
fn manage_move(app: &mut App, delta: isize) {
    let n = app.channels.len();
    if n < 2 {
        return;
    }
    let i = app.manage_cursor.min(n - 1);
    let j = i as isize + delta;
    if j < 0 || j >= n as isize {
        return;
    }
    let j = j as usize;
    // virtual tabs stay pinned left, in order — nothing crosses or moves them.
    if app.channels[i].kind.is_special() || app.channels[j].kind.is_special() {
        return;
    }
    app.channels.swap(i, j);
    app.emotes.swap(i, j);
    if app.focus == i {
        app.focus = j;
    } else if app.focus == j {
        app.focus = i;
    }
    app.manage_cursor = j;
    save_state(app);
}

/// leave a channel by name, or the focused one when `which` is None.
fn part_channel(app: &mut App, which: Option<&str>) {
    if let Some(tok) = which {
        let (platform, name) = parse_sub(tok);
        match app
            .channels
            .iter()
            .position(|c| c.platform == platform && c.name.eq_ignore_ascii_case(&name))
        {
            Some(i) => app.focus = i,
            None => {
                app.status = Some(trf("input.status_not_open", &[("name", &name)]));
                return;
            }
        }
    }
    close_channel(app);
}

/// unsubscribe every source a tab merges.
pub(crate) fn part_subs(out: &Option<net::Tx>, ch: &Channel) {
    if let Some(out) = out {
        for (p, n) in ch.subs() {
            let _ = out.send(net::Outbound::Part {
                platform: p,
                channel: n.to_string(),
            });
        }
    }
}

fn close_channel(app: &mut App) {
    if app.channels.is_empty() {
        return;
    }
    part_subs(&app.out, &app.channels[app.focus]);
    special::on_close(app, app.focus);
    app.channels.remove(app.focus);
    app.emotes.remove(app.focus);
    app.focus = app.focus.min(app.channels.len().saturating_sub(1));
    save_state(app);
}

/// enter in the composer. a leading `/` is a command — ours are handled here,
/// everything else (mod actions, /me) goes to the platform verbatim.
fn send_focused(app: &mut App) -> Flow {
    let reply = app.reply.as_ref().map(|(id, _)| id.clone());
    // only a line that goes out as chat takes the reply target with it; a command that sends
    // nothing (`/help`, `/join`) leaves it where it was
    let chat = matches!(slash::parse(&app.line.text()), slash::Cmd::Send(_));
    let flow = send_line(app, reply);
    // the line went (the composer emptied) — the reply went with it.
    if chat && app.line.is_empty() {
        app.reply = None;
    }
    flow
}

fn send_line(app: &mut App, reply: Option<String>) -> Flow {
    let text = match slash::parse(&app.line.text()) {
        slash::Cmd::Join(ch) => {
            app.line.accept();
            open_channel(app, &ch);
            return Flow::Continue;
        }
        slash::Cmd::Open(ch) => {
            app.line.accept();
            crate::openchan::open(app, &ch);
            return Flow::Continue;
        }
        slash::Cmd::Part(which) => {
            app.line.accept();
            part_channel(app, which.as_deref());
            return Flow::Continue;
        }
        slash::Cmd::Tab(kind) => {
            app.line.accept();
            special::open(app, kind);
            return Flow::Continue;
        }
        slash::Cmd::Whisper(to, t) => {
            if talk::direct(app, false, &to, &t) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Reply(t) => {
            if talk::reply(app, &t) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::User(who) => {
            app.line.accept();
            crate::card::open_named(app, &who);
            return Flow::Continue;
        }
        slash::Cmd::Dm(to, t) => {
            if talk::direct(app, true, &to, &t) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Follow(who) => {
            app.line.accept();
            crate::follow::by_name(app, &who, true);
            return Flow::Continue;
        }
        slash::Cmd::Unfollow(who) => {
            app.line.accept();
            crate::follow::by_name(app, &who, false);
            return Flow::Continue;
        }
        slash::Cmd::Op(t) => {
            if talk::post(app, &t, None) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Re(t) => {
            if talk::re(app, &t) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::BlockEmote(n) => {
            app.line.accept();
            crate::blocks::block_cmd(app, &n);
            return Flow::Continue;
        }
        slash::Cmd::UnblockEmote(n) => {
            app.line.accept();
            crate::blocks::unblock_cmd(app, &n);
            return Flow::Continue;
        }
        slash::Cmd::Holiday => {
            app.line.accept();
            app.holiday_first = !app.holiday_first;
            app.status = Some(
                tr(if app.holiday_first {
                    "input.status_holiday_on"
                } else {
                    "input.status_holiday_off"
                })
                .into(),
            );
            save_state(app);
            return Flow::Continue;
        }
        slash::Cmd::Quiet => {
            app.line.accept();
            crate::quiet::toggle_tab(app);
            return Flow::Continue;
        }
        slash::Cmd::Streamer => {
            app.line.accept();
            crate::quiet::toggle_streamer(app);
            return Flow::Continue;
        }
        slash::Cmd::Filter(sw) => {
            app.line.accept();
            crate::filters::toggle(app, sw);
            save_state(app);
            return Flow::Continue;
        }
        slash::Cmd::People(c) => {
            app.line.accept();
            crate::people::run(app, c);
            return Flow::Continue;
        }
        slash::Cmd::BlockedEmotes => {
            app.line.accept();
            crate::blocks::list_cmd(app);
            return Flow::Continue;
        }
        slash::Cmd::Emote(op) => {
            app.line.accept();
            crate::inventory::emote_cmd(app, op);
            return Flow::Continue;
        }
        slash::Cmd::Emotes => {
            app.line.accept();
            open_emotes(app);
            return Flow::Continue;
        }
        slash::Cmd::EmotesRefresh => {
            app.line.accept();
            crate::emotesync::manual(app);
            return Flow::Continue;
        }
        slash::Cmd::Share => {
            app.line.accept();
            crate::tablink::share(app);
            return Flow::Continue;
        }
        slash::Cmd::Layout(l) => {
            app.line.accept();
            crate::tablink::open(app, &l);
            return Flow::Continue;
        }
        slash::Cmd::Help(word) => {
            if crate::helpcmd::run(app, word.as_deref()) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Unknown(word) => {
            // a `/word` that is no command would post as chat text: say so, keep the draft, send nothing
            app.status = Some(crate::helpcmd::unknown(&word));
            return Flow::Continue;
        }
        slash::Cmd::Quit => return Flow::Quit,
        slash::Cmd::Usage(u) => {
            // keep the draft so the channel can just be appended
            app.status = Some(u.into());
            return Flow::Continue;
        }
        slash::Cmd::Rule(c) => {
            app.line.accept();
            crate::rulecmd::run(app, c);
            return Flow::Continue;
        }
        slash::Cmd::UsageFor(u) => {
            app.status = Some(u);
            return Flow::Continue;
        }
        slash::Cmd::Send(t) => t,
    };
    if text.is_empty() || app.channels.is_empty() {
        return Flow::Continue;
    }
    // a virtual tab has no channel to send to.
    let kind = app.channels[app.focus].kind;
    if kind.is_special() {
        if special::send(app, kind, &text, reply) {
            app.line.accept();
        }
        return Flow::Continue;
    }
    // /ban /unban /timeout /delete: twitch no longer runs these as chat text,
    // so they go through heatsync as real mod actions.
    let room = mod_room(app, None).ok();
    if let Some(p) = modcmd::parse(&text, |u| last_id_of(app, u, room.as_ref())) {
        run_mod(app, p);
        return Flow::Continue;
    }
    // offline feed: echo the line locally — the composer (completion, preview,
    // history) works end-to-end with no network and nothing leaves the machine.
    if matches!(app.feed, Feed::Mock(_)) {
        let ch = &mut app.channels[app.focus];
        let now = ch.last_ms;
        ch.record(
            Message {
                platform: ch.platform,
                user: heatsync_core::mock::VIEWER.into(),
                text,
                color: Some("#ff8700".into()),
                badges: Vec::new(),
                id: None,
                gone: None,
                reply_to: None,
                note: None,
                extra: Default::default(),
                emotes: None,
                tags: Vec::new(),
                heat: 0.0,
                uid: None,
            },
            now,
        );
        app.line.accept();
        return Flow::Continue;
    }
    // a reply goes to the channel of the line it answers (and, with one channel per platform, to the legs
    // chosen too): where that line came from picks the legs, and only that leg carries the reply
    let answered = reply
        .as_deref()
        .and_then(|id| answered_from(&app.channels[app.focus], id));
    let legs: Vec<(Platform, String)> = legs_here(
        app,
        &app.channels[app.focus],
        answered.as_ref().map(|(p, c)| (*p, c.as_str())),
    )
    .into_iter()
    .map(|(p, n)| (p, n.to_string()))
    .collect();
    let reply_on = answered;
    let used = used_keys(app, &text);
    let mut went = 0;
    // one send, one id: every feed it goes to carries it
    let sid = crate::sendmark::mint();
    // the leg that threads the reply: the answered line's own channel (its platform when the line names no room)
    let threads = |i: usize, platform: Platform, name: &str| match &reply_on {
        Some((p, c)) => *p == platform && (c.is_empty() || c.eq_ignore_ascii_case(name)),
        None => i == 0,
    };
    // the answered leg could not be sent on and another carries the line: the reply cannot thread there
    // (its id belongs to its own platform), so the line says whom it answers instead
    let named = match (&reply, &reply_on) {
        (Some(_), Some(_)) if !legs.iter().enumerate().any(|(i, (p, n))| threads(i, *p, n)) => {
            app.reply.as_ref().map(|(_, user)| format!("@{user} "))
        }
        _ => None,
    };
    let text = match &named {
        Some(at) => format!("{at}{text}"),
        None => text,
    };
    let typed = text.clone();
    for (i, (platform, name)) in legs.iter().enumerate() {
        let leg_reply = reply.clone().filter(|_| threads(i, *platform, name));
        // the pictures count once, however many feeds the line went to
        let used = if went == 0 { used.clone() } else { Vec::new() };
        if send_leg(app, *platform, name, &text, leg_reply, (&typed, &sid), used) {
            went += 1;
        }
    }
    if went > 1 {
        let me = app.me.clone();
        if let Some(ch) = app.channels.get_mut(app.focus) {
            crate::sendfan::fold(ch, went, &me);
        }
    }
    if went > 0 {
        app.line.accept();
        app.solo = (legs.len() == 1).then(|| (legs[0].0, legs[0].1.clone(), typed));
    }
    Flow::Continue
}

/// alt-enter: send again, to the feeds that refused it, the newest line a feed turned down. a feed with no
/// linked account is not tried; the others of a merged send are never posted twice.
fn resend_refused(app: &mut App) {
    let Some(ch) = app.channels.get_mut(app.focus) else {
        return;
    };
    let legs = crate::sendmark::redo(ch, &app.unlinked, crate::clock::now_secs());
    if legs.is_empty() {
        app.status = Some(tr("input.status_resend_none").into());
        return;
    }
    let words = legs[0].text.trim().to_string();
    // the refused words may have been handed back to the box: they are going out again, so the box lets go
    if app.line.text().trim() == words {
        let n = app.line.text().chars().count();
        app.line.replace_range(0, n, "");
        app.solo = None;
    }
    let focus = app.focus;
    for row in legs {
        // a leg that could not be handed over keeps its ✗ row, so the line is never silently lost
        let went = send_leg(
            app,
            row.platform,
            &row.extra.channel,
            &row.text,
            None,
            (&row.text, &crate::sendmark::mint()),
            Vec::new(),
        );
        let fan = !row.extra.send_legs.is_empty();
        if let Some(ch) = app.channels.get_mut(focus) {
            match (went, fan) {
                // the leg is still in its row: the stand-in this send added is not a second one
                (true, true) => crate::sendmark::absorb(ch, &row),
                (false, true) => crate::sendmark::restore(ch, &row),
                (false, false) => ch.system(row),
                (true, false) => {}
            }
        }
    }
}

/// where the line with message id `id` came from: its platform and room (empty when the line names none).
pub(crate) fn answered_from(ch: &heatsync_core::Channel, id: &str) -> Option<(Platform, String)> {
    ch.messages
        .iter()
        .rev()
        .find(|m| m.id.as_deref() == Some(id))
        .map(|m| (m.platform, m.extra.channel.clone()))
}

/// the sources a line typed in `ch` goes to (`heatsync_core::sendto`): the tab's choice or its one default
/// channel, a source a send found unlinked sitting out while another carries the line (all unlinked: it still
/// goes, and says the one log-in line). `reply` = where the line being answered came from.
pub(crate) fn legs_here<'a>(
    app: &App,
    ch: &'a heatsync_core::Channel,
    reply: Option<(Platform, &str)>,
) -> Vec<(Platform, &'a str)> {
    let skip: Vec<Platform> = app.unlinked.iter().copied().collect();
    ch.send_legs(&skip, &|p, n| app.streams.is_live(p, n), reply)
}

/// ctrl-n steps a merged tab's send to the next source; alt-t / alt-k / alt-y flip one platform's first
/// source in or out, never the last one out. true = the key was ours (a tab with one source passes it on).
fn send_to_key(app: &mut App, k: &crossterm::event::KeyEvent) -> bool {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let skip: Vec<Platform> = app.unlinked.iter().copied().collect();
    let streams = &app.streams;
    let live = |p: Platform, n: &str| streams.is_live(p, n);
    let Some(ch) = app.channels.get_mut(app.focus).filter(|c| c.merged()) else {
        return false;
    };
    match k.code {
        KeyCode::Char('n') if ctrl => {
            ch.step_send(&skip, &live);
        }
        KeyCode::Char(c @ ('t' | 'k' | 'y')) if alt && !ctrl => {
            let p = match c {
                't' => Platform::Twitch,
                'k' => Platform::Kick,
                _ => Platform::Youtube,
            };
            let Some(leg) = ch
                .legs()
                .into_iter()
                .find(|l| l.platform == p)
                .map(|l| l.id)
            else {
                return false;
            };
            let now = ch.send_legs(&skip, &live, None).iter().any(|s| s.0 == p);
            if !ch.toggle_send(&leg, !now, &skip, &live) {
                app.status = Some(trf("input.status_send_last", &[("platform", p.tag())]));
            }
        }
        _ => return false,
    }
    true
}

/// the feed refused a line that never went out: when the words are the last solo send, the box is
/// empty and you are still on that tab, they come back. newer text, or another tab, is left alone.
pub(crate) fn give_back(app: &mut App, platform: Platform, chan: &str, words: &str) {
    let Some((p, c, typed)) = app.solo.take_if(|(p, c, t)| {
        *p == platform && c.eq_ignore_ascii_case(chan) && t.trim() == words.trim()
    }) else {
        return;
    };
    let here = app
        .channels
        .get(app.focus)
        .is_some_and(|ch| ch.matches(p, &c));
    if here && app.line.is_empty() {
        app.line.replace_range(0, 0, &typed);
    }
}

/// one feed's copy of a line goes out. true = it left (the box can clear); a missing login or a dead
/// sender keeps the words in the box and says so.
fn send_leg(
    app: &mut App,
    platform: Platform,
    name: &str,
    text: &str,
    reply: Option<String>,
    row: (&str, &str),
    used: Vec<String>,
) -> bool {
    // the words as typed (the stand-in shows them) and the send's id
    let (typed, sid) = row;
    let name = name.to_string();
    // kick draws its emotes only from its own token format, on every send path
    let text = if platform == Platform::Kick {
        kick_text(app, &name, text)
    } else {
        text.to_string()
    };
    match platform {
        Platform::Twitch => {
            if let Some(client) = app.hs.clone() {
                send_via_heatsync(
                    app,
                    client,
                    platform,
                    name.clone(),
                    text,
                    (reply, sid.to_string()),
                    used,
                );
                stand_in(app, platform, &name, typed, sid);
                app.status = Some(trf("input.status_sent", &[("name", &name)]));
                true
            } else {
                match &app.twitch_tx {
                    Some(tx) => {
                        // a dead sender (auth failed for good) must not look like a send.
                        let tag = crate::ticket::picks(&app.emotes[app.focus], typed);
                        if tx.send((name.clone(), text, reply, Some(tag))).is_ok() {
                            stand_in(app, platform, &name, typed, sid);
                            record_use(app, &used);
                            app.status = Some(trf("input.status_sent", &[("name", &name)]));
                            true
                        } else {
                            app.status = Some(tr("input.status_twitch_stopped").into());
                            false
                        }
                    }
                    None => {
                        app.status = Some(tr("input.status_no_login_twitch").into());
                        false
                    }
                }
            }
        }
        // heatsync login first; then a kick token the user supplied; then the ext relay.
        Platform::Kick => {
            if let Some(client) = app.hs.clone() {
                send_via_heatsync(
                    app,
                    client,
                    platform,
                    name.clone(),
                    text,
                    (reply, sid.to_string()),
                    used,
                );
                stand_in(app, platform, &name, typed, sid);
                app.status = Some(trf("input.status_sent", &[("name", &name)]));
                true
            } else if let Some(ktx) = &app.kick_tx {
                let tag = crate::ticket::picks(&app.emotes[app.focus], typed);
                let _ = ktx.send((name.clone(), text, reply, Some(tag)));
                stand_in(app, platform, &name, typed, sid);
                record_use(app, &used);
                app.status = Some(trf("input.status_sent", &[("name", &name)]));
                true
            } else if let Some(out) = &app.out {
                let _ = out.send(net::Outbound::Chat {
                    platform: Platform::Kick,
                    channel: name.clone(),
                    text,
                    send_id: sid.into(),
                });
                stand_in(app, platform, &name, typed, sid);
                record_use(app, &used);
                app.status = Some(trf("input.status_sent_ext", &[("name", &name)]));
                true
            } else {
                app.status = Some(tr("input.status_no_login_kick").into());
                false
            }
        }
        // youtube sends only via the authenticated relay (extension path).
        Platform::Youtube if app.special.ws_cli => {
            app.status = Some(tr("input.status_yt_needs_ext").into());
            false
        }
        Platform::Youtube => match &app.out {
            Some(out) => {
                let _ = out.send(net::Outbound::Chat {
                    platform: Platform::Youtube,
                    channel: name.clone(),
                    text,
                    send_id: sid.into(),
                });
                stand_in(app, platform, &name, typed, sid);
                record_use(app, &used);
                app.status = Some(trf("input.status_sent_ext", &[("name", &name)]));
                true
            }
            None => {
                app.status = Some(tr("input.status_no_send_path").into());
                false
            }
        },
    }
}

/// a line just went out: put its stand-in row in the focused tab, marked pending.
fn stand_in(app: &mut App, platform: Platform, name: &str, typed: &str, sid: &str) {
    let who = if platform == Platform::Kick {
        app.me_kick.first()
    } else {
        app.me.first()
    }
    .cloned()
    .unwrap_or_else(|| "you".into());
    let mut row = crate::sendmark::stand_in(platform, name, &who, typed, crate::clock::now_secs());
    if let Some(sent) = row.extra.sent.as_mut() {
        sent.id = sid.into();
    }
    if let Some(ch) = app.channels.get_mut(app.focus) {
        ch.system(row);
    }
}

/// the emote pictures a line is about to send, each once however many times
/// the word is typed.
fn used_keys(app: &App, text: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for e in text
        .split_whitespace()
        .filter_map(|w| app.emotes[app.focus].get(w))
    {
        let k = heatsync_core::law::key_of(e);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys
}

/// a send went out: its pictures count as used, once each, and are handed to
/// the saver thread. never called for a refusal or a line still in the composer.
pub(crate) fn record_use(app: &mut App, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let now = crate::clock::now_secs();
    for k in keys {
        app.usage.note(k, now);
    }
    let _ = app
        .usage_tx
        .send(keys.iter().map(|k| (k.clone(), now)).collect());
}

/// what kick receives for a line typed in the room `name`: a word is written
/// as kick's own token only when this account has itself used that emote in
/// that room (its own echo carried it). a kick emote merely seen from others
/// draws but goes out as the plain word, so a line is never lost to an emote
/// the account may not be allowed.
pub(crate) fn kick_text(app: &App, name: &str, text: &str) -> String {
    app.refresh
        .room_set(&crate::refresh::key(Platform::Kick, name))
        .kick_wire(text)
}

/// post `text` through heatsync on its own thread; only a failure speaks.
fn send_via_heatsync(
    app: &App,
    client: hsauth::Client,
    platform: Platform,
    name: String,
    text: String,
    (reply, sid): (Option<String>, String),
    used: Vec<String>,
) {
    let chan = name.clone();
    hsauth::spawn_send(
        &client.clone(),
        app.hs_tx.clone(),
        platform,
        name,
        used,
        move || match client.send_told(platform, &chan, &text, reply.as_deref(), &sid) {
            (Ok(()), _) => (
                hsauth::Outcome {
                    ok: true,
                    text: String::new(),
                },
                false,
            ),
            (Err(e), link) => (hsauth::Outcome { ok: false, text: e }, link),
        },
    );
}

/// tab with the list setting on: the emotes matching the word under the cursor open above the box.
/// false = no such word or nothing matches, and the tab completes the classic way.
fn open_tab_list(app: &mut App) -> bool {
    if app.line.mode() != edit::Mode::Insert {
        return false;
    }
    let now = crate::clock::now_secs();
    let season = app.season();
    let text = app.line.text();
    app.tab_pick = crate::tablist::Pick::open(&text, app.line.cursor(), app.focus, |typed| {
        app.emotes[app.focus].offer_with(typed, Some((&app.usage, now)), &app.inventory, season)
    });
    app.tab_pick.is_some()
}

/// the emote list belongs to the line and tab it was opened on: when either changes some other way
/// (refused words handed back, a tab switch) it closes. true = it was closed here.
pub(crate) fn drop_stale_list(app: &mut App) -> bool {
    let stale = app
        .tab_pick
        .as_ref()
        .is_some_and(|p| !p.fresh(&app.line.text(), app.focus));
    if stale {
        app.tab_pick = None;
    }
    stale
}

/// a key while the emote list is open: tab / arrows move, enter picks, esc closes.
/// false = not a list key — the list closes and the key goes on to type.
fn list_key(app: &mut App, code: KeyCode) -> bool {
    let text = app.line.text();
    let Some(p) = app.tab_pick.as_mut() else {
        return false;
    };
    // the box already is the command, whole: enter closes the list and sends as it does with none
    if code == KeyCode::Enter && p.runs_as_typed(&text) {
        app.tab_pick = None;
        return false;
    }
    // tab on the one command left picks it: there is nowhere else for tab to go
    let code = match code {
        KeyCode::Tab if p.single() && p.is_cmds() => KeyCode::Enter,
        c => c,
    };
    match code {
        KeyCode::Tab | KeyCode::Down => p.step(1),
        KeyCode::BackTab | KeyCode::Up => p.step(-1),
        KeyCode::Enter => {
            if let Some(p) = app.tab_pick.take() {
                let (lo, hi, name) = p.take();
                app.line.replace_range(lo, hi, &name);
            }
        }
        KeyCode::Esc => app.tab_pick = None,
        _ => {
            app.tab_pick = None;
            return false;
        }
    }
    true
}

/// the command list follows the box: a `/word` at the start of the line opens it and narrows it as
/// the word grows (so does the `:word` emote list, two letters in); a space, a cursor out of the word, or no match closes it. `before` is the text
/// ahead of the key: a key that left the text alone (esc closed the list, an arrow) never reopens one.
fn follow_cmd_list(app: &mut App, before: String) {
    let text = app.line.text();
    let open = app
        .tab_pick
        .as_ref()
        .is_some_and(|p| p.is_cmds() || p.is_colon());
    if text == before && !open {
        return;
    }
    if app.line.mode() != edit::Mode::Insert {
        if open {
            app.tab_pick = None;
        }
        return;
    }
    let now = crate::clock::now_secs();
    let season = app.season();
    let found =
        crate::tablist::Pick::open_cmds(&text, app.line.cursor(), app.focus).or_else(|| {
            crate::tablist::Pick::open_colon(&text, app.line.cursor(), app.focus, |typed| {
                app.emotes[app.focus].offer_with(
                    typed,
                    Some((&app.usage, now)),
                    &app.inventory,
                    season,
                )
            })
        });
    match found {
        Some(p) if text != before || !open => {
            request_colon_pics(app, &p);
            app.tab_pick = Some(p)
        }
        Some(_) => {}
        None if open => app.tab_pick = None,
        None => {}
    }
}

/// ask the image loader for the pictures a fresh `:` list wears (a picture in a row is one badge-sized image).
fn request_colon_pics(app: &mut App, p: &crate::tablist::Pick) {
    for name in p.colon_names() {
        let Some(e) = app.emotes[app.focus].get(name) else {
            continue;
        };
        let key = crate::emote::render::badge_key(&e.url);
        if let Some(s) = &mut app.store {
            s.request(&key);
        } else if let Some(f) = &app.fb {
            f.request(&key);
        }
    }
}

/// one tab press: start or continue a completion walk over the focused
/// channel's emote names and recent chatters. `dir` is 1 (tab) or -1 (s-tab).
fn complete_step(app: &mut App, dir: i32) {
    // completion is a typing gesture — vi-normal keeps tab inert.
    if app.line.mode() != edit::Mode::Insert {
        return;
    }
    if app.completion.is_none() {
        let Some(ch) = app.channels.get(app.focus) else {
            return;
        };
        // recent chatters, newest first, deduped — the people you'd reply to.
        let mut users: Vec<&str> = Vec::new();
        for m in ch.messages.iter().rev() {
            // actorless event lines (live/offline/raid) have no user to offer.
            if !m.user.is_empty() && !users.iter().any(|u| u.eq_ignore_ascii_case(&m.user)) {
                users.push(&m.user);
            }
            if users.len() >= 50 {
                break;
            }
        }
        let text = app.line.text();
        let now = crate::clock::now_secs();
        let season = app.season();
        app.completion = Completion::build(
            &text,
            app.line.cursor(),
            |typed| {
                app.emotes[app.focus].offer_with(
                    typed,
                    Some((&app.usage, now)),
                    &app.inventory,
                    season,
                )
            },
            users.into_iter(),
        );
    }
    if let Some(c) = &mut app.completion {
        let (lo, hi, s) = c.advance(dir);
        let s = s.to_string();
        app.line.replace_range(lo, hi, &s);
    }
}

/// a mod command typed in the composer → a real mod action through heatsync.
fn run_mod(app: &mut App, parsed: modcmd::Parsed) {
    run_mod_from(app, parsed, true)
}

/// `from_composer`: the action was typed in the composer, so a start clears it. it acts in the channel the line
/// would be sent to; one run from a row (`run_mod_in`) acts in the channel the row was said in.
fn run_mod_from(app: &mut App, parsed: modcmd::Parsed, from_composer: bool) {
    run_mod_in(app, parsed, from_composer, None)
}

/// where a mod action acts. `row` = the room a row was said in (a mod action on that line acts there, never in
/// the tab's lead channel). none = typed in the box: the one channel the line would go to, and with several on
/// there is no one to pick, so it asks for one.
fn mod_room(app: &App, row: Option<&(Platform, String)>) -> Result<(Platform, String), String> {
    if let Some(r) = row {
        return Ok(r.clone());
    }
    let Some(ch) = app.channels.get(app.focus) else {
        return Err(String::new());
    };
    if !ch.merged() {
        return Ok((ch.platform, ch.name.clone()));
    }
    match legs_here(app, ch, None)[..] {
        [(p, n)] => Ok((p, n.to_string())),
        _ => Err(tr("input.status_mod_many").to_string()),
    }
}

/// the room a row was said in: its own, or (a line that names none, history) its platform's first channel here.
fn row_room(ch: &heatsync_core::Channel, m: &Message) -> Option<(Platform, String)> {
    let room = match m.extra.channel.as_str() {
        "" => crate::slots::slot_of(ch, m.platform)?,
        r => r.to_string(),
    };
    Some((m.platform, room))
}

fn run_mod_in(
    app: &mut App,
    parsed: modcmd::Parsed,
    from_composer: bool,
    row: Option<(Platform, String)>,
) {
    let (action, target) = match parsed {
        modcmd::Parsed::Usage(u) => {
            app.status = Some(u.into()); // keep the draft so it can be fixed
            return;
        }
        modcmd::Parsed::Run(a, t) => (a, t),
    };
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("input.status_demo_mod").into());
        return;
    }
    let (platform, name) = match mod_room(app, row.as_ref()) {
        Ok(r) => r,
        Err(why) => {
            app.status = Some(why);
            return;
        }
    };
    match platform {
        Platform::Twitch => {}
        Platform::Kick => {
            app.status = Some(tr("input.status_mod_kick").into());
            return;
        }
        Platform::Youtube => {
            app.status = Some(tr("input.status_mod_twitch_only").into());
            return;
        }
    }
    let Some(client) = app.hs.clone() else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    if from_composer {
        app.line.accept();
    }
    app.status = Some(tr("input.status_working").into());
    let chan = name.clone();
    hsauth::spawn_note(
        &client.clone(),
        app.hs_tx.clone(),
        platform,
        name,
        move || client.mod_action(platform, &chan, &target, &action),
    );
}

/// the newest message id this user has in the focused tab (for `/delete <user>`), in the room the action acts
/// in when the tab names one.
fn last_id_of(app: &App, user: &str, room: Option<&(Platform, String)>) -> Option<String> {
    app.channels
        .get(app.focus)?
        .messages
        .iter()
        .rev()
        .filter(|m| {
            room.is_none_or(|(p, r)| {
                m.platform == *p
                    && (m.extra.channel.is_empty() || m.extra.channel.eq_ignore_ascii_case(r))
            })
        })
        .find(|m| m.user.eq_ignore_ascii_case(user) && m.id.is_some())
        .and_then(|m| m.id.clone())
}

/// the message cursor: j/k step a line, ctrl-d/u half a page, g top, G (or esc)
/// back to live. r replies, y yanks, d deletes (mod) — on the line under it.
fn cursor_key(app: &mut App, k: crossterm::event::KeyEvent) -> Flow {
    if app.channels.get(app.focus).is_none() {
        app.mode = InputMode::Normal;
        return Flow::Continue;
    }
    let half = i64::from((app.view_h.get() / 2).max(1));
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let mv = |app: &mut App, d: i64| crate::filters::step_cursor(app, d);
    // the links of the line, while that list is up: it takes the keys
    if app.tab_pick.as_ref().is_some_and(|p| p.is_links()) {
        link_list_key(app, k.code);
        return Flow::Continue;
    }
    // inside a thread the lines are the chain's: the cursor walks those, `t` / esc go back to the tab
    if app.thread.is_some() {
        match k.code {
            KeyCode::Esc | KeyCode::Char('t') => {
                app.thread = None;
                return Flow::Continue;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                crate::thread::step(app, 1);
                return Flow::Continue;
            }
            KeyCode::Char('k') | KeyCode::Up => {
                crate::thread::step(app, -1);
                return Flow::Continue;
            }
            KeyCode::Char('d') if ctrl => {
                crate::thread::step(app, half);
                return Flow::Continue;
            }
            KeyCode::Char('u') if ctrl => {
                crate::thread::step(app, -half);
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
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('G') => {
            app.thread = None;
            app.mode = InputMode::Normal;
        }
        KeyCode::Char('t') => crate::thread::open(app),
        KeyCode::Char('c') => crate::card::open(app),
        KeyCode::Char('Y') => crate::copyto::name(app),
        KeyCode::Char('L') => crate::copyto::link_key(app),
        KeyCode::Char('d') if ctrl => mv(app, half),
        KeyCode::Char('u') if ctrl => mv(app, -half),
        KeyCode::Char('j') | KeyCode::Down => mv(app, 1),
        KeyCode::Char('k') | KeyCode::Up => mv(app, -1),
        KeyCode::Char('g') | KeyCode::Home => mv(app, i64::MIN),
        // the mod log: Enter goes to the room of the row under the cursor; anywhere else it folds a run
        KeyCode::Enter
            if app
                .channels
                .get(app.focus)
                .is_some_and(|c| c.kind == TabKind::ModLog) =>
        {
            if let Some(m) = cursor_line(app).cloned() {
                crate::modtab::jump(app, &m);
            }
        }
        KeyCode::Enter => {
            crate::runrow::toggle(app);
        }
        KeyCode::Char('r') => cursor_reply(app),
        KeyCode::Char('y') => cursor_yank(app),
        KeyCode::Char('d') => cursor_delete(app),
        KeyCode::Char('b') => cursor_block_emote(app),
        KeyCode::Char('o') => cursor_links(app),
        KeyCode::Char('h') => crate::eventhide::run(app),
        // a held key repeats: only the press follows
        KeyCode::Char('f') if k.kind != crossterm::event::KeyEventKind::Repeat => {
            cursor_follow(app)
        }
        KeyCode::Char('f') => {}
        _ => {}
    }
    Flow::Continue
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
    let host = crate::openurl::target(url)
        .map(|t| t.host)
        .unwrap_or_default();
    app.status = Some(trf("input.status_link_opening", &[("host", &host)]));
    if let Err(e) = crate::openurl::open(url, &app.open_tx) {
        app.status = Some(e);
    }
}

/// an opener that exited without success (its thread said so): the opening line gives way to the truth.
pub(crate) fn drain_open_fails(app: &mut App) {
    while let Ok(opener) = app.open_rx.try_recv() {
        app.status = Some(trf("input.status_link_failed", &[("opener", &opener)]));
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
        .and_then(|m| Some((m.id.clone()?, m.user.clone())));
    // a whispers / dm row has no message id: `r` fills in `/w <them> ` instead.
    if let Some(cmd) = cursor_line(app).and_then(talk::reply_prefill) {
        app.reply = None;
        app.mode = InputMode::Insert;
        app.line.reset();
        app.line.replace_range(0, 0, &cmd);
        app.line.focus();
        app.status = None;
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

/// `y`: copy the line's text.
fn cursor_yank(app: &mut App) {
    let Some(m) = cursor_line(app) else { return };
    let text = if m.text.is_empty() {
        m.note.as_ref().map(|n| n.what.clone()).unwrap_or_default()
    } else {
        m.text.clone()
    };
    app.status = Some(match clip::copy(&text) {
        Ok(via) => trf("input.status_yanked", &[("via", via)]),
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

#[cfg(test)]
mod alt_tests {
    use super::*;
    use crossterm::event::KeyEvent;

    #[test]
    fn a_w_d_typed_where_text_goes_type_the_letter_and_flip_nothing() {
        use crate::app::InputMode as M;
        use heatsync_core::Platform;
        for (n, mode) in [
            M::Insert,
            M::Manage,
            M::SlotPick,
            M::SlotEdit(crate::app::Slot::Of(Platform::Twitch)),
            M::Pick,
            M::Cursor,
            M::Emotes,
            M::Keys(0),
        ]
        .into_iter()
        .enumerate()
        {
            // a fresh app per key: a mode with nothing behind it (no picker open) falls back to
            // normal on its first key, and the next letter would then be a real setting key
            for c in ['A', 'W', 'D'] {
                let mut a = crate::special::tests::app();
                let before = (a.alerts.bell, a.alerts.title, a.alerts.notify);
                a.mode = mode;
                handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT));
                assert_eq!(
                    (a.alerts.bell, a.alerts.title, a.alerts.notify),
                    before,
                    "mode #{n} key {c}"
                );
            }
        }
        for mode in [
            M::Insert,
            M::SlotEdit(crate::app::Slot::Of(Platform::Twitch)),
        ] {
            let mut a = crate::special::tests::app();
            a.mode = mode;
            for c in ['A', 'W', 'D'] {
                handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT));
            }
            let typed = if mode == M::Insert {
                a.line.text()
            } else {
                a.input.clone()
            };
            assert_eq!(typed, "AWD", "typed into the box");
        }
        // an open emote list closes and types, it does not toggle
        let mut a = crate::special::tests::app();
        a.mode = M::Insert;
        a.tab_list = true;
        for c in "ab".chars() {
            handle_key(&mut a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        handle_key(&mut a, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let before = (a.alerts.bell, a.alerts.title, a.alerts.notify);
        handle_key(
            &mut a,
            KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT),
        );
        assert_eq!((a.alerts.bell, a.alerts.title, a.alerts.notify), before);
    }

    /// an app in cursor mode on a line that says `text`.
    fn cursor_on(text: &str) -> App {
        let mut a = crate::special::tests::app();
        a.channels[0].record(
            Message {
                platform: Platform::Twitch,
                user: "amy".into(),
                text: text.into(),
                color: None,
                badges: Vec::new(),
                id: None,
                gone: None,
                reply_to: None,
                note: None,
                extra: Default::default(),
                emotes: None,
                tags: Vec::new(),
                heat: 0.0,
                uid: None,
            },
            0,
        );
        a.mode = InputMode::Cursor;
        a.cursor = scroll::abs_of(a.channels[0].seq, 1, 0);
        a
    }

    fn key(a: &mut App, c: KeyCode) {
        handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
    }

    fn rows(a: &App) -> Vec<String> {
        a.tab_pick
            .as_ref()
            .map(|p| {
                p.lines(200)
                    .iter()
                    .map(|l| l.spans[0].content.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn o_on_a_line_with_no_link_says_so_and_opens_nothing() {
        let mut a = cursor_on("hello chat, no links here");
        key(&mut a, KeyCode::Char('o'));
        assert_eq!(a.status.as_deref(), Some("no link on this line"));
        assert!(a.tab_pick.is_none());
        assert!(crate::openurl::opened().is_empty());
    }

    #[test]
    fn o_lists_the_host_first_and_enter_opens_only_what_was_picked() {
        let mut a = cursor_on("look https://heatsync.org/emotes and also kick.com/xqc ok");
        key(&mut a, KeyCode::Char('o'));
        let r = rows(&a);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(
            r[0].starts_with(" heatsync.org  https://heatsync.org/emotes"),
            "{r:?}"
        );
        assert!(r[1].starts_with(" kick.com  https://kick.com/xqc"), "{r:?}");
        assert!(crate::openurl::opened().is_empty(), "listing opens nothing");
        key(&mut a, KeyCode::Char('j'));
        key(&mut a, KeyCode::Enter);
        assert_eq!(crate::openurl::opened(), ["https://kick.com/xqc"]);
        assert_eq!(a.status.as_deref(), Some("opening kick.com"));
        assert!(a.tab_pick.is_none());
        assert!(a.mode == InputMode::Cursor, "the cursor stays where it was");
    }

    #[test]
    fn esc_closes_the_list_without_opening_and_the_keys_belong_to_it_meanwhile() {
        let mut a = cursor_on("https://a.com/x");
        key(&mut a, KeyCode::Char('o'));
        assert!(a.tab_pick.is_some());
        key(&mut a, KeyCode::Char('d')); // the cursor's delete is not reachable while the list is up
        key(&mut a, KeyCode::Esc);
        assert!(a.tab_pick.is_none());
        assert!(crate::openurl::opened().is_empty());
        assert!(a.mode == InputMode::Cursor);
    }

    #[test]
    fn f_in_the_cursor_follows_the_sender_and_typing_or_holding_an_f_never_does() {
        use crate::hsauth::testkit::{client, Fake};
        use crossterm::event::{KeyEventKind, KeyEventState};
        let f = Fake::new(vec![Ok((200, serde_json::json!({})))]);
        let live = |a: &mut App| {
            a.feed = crate::app::Feed::Live {
                rx: std::sync::mpsc::channel().1,
                start: std::time::Instant::now(),
                connected: true,
            };
            a.hs = Some(client(&f));
        };
        let mut a = cursor_on("hi");
        live(&mut a);
        // a line with no id: said, no call
        key(&mut a, KeyCode::Char('f'));
        assert_eq!(a.status.as_deref(), Some(tr("input.follow_noid")));
        assert!(f.seen.lock().unwrap().is_empty());
        // typing: the f is a letter
        a.mode = InputMode::Insert;
        key(&mut a, KeyCode::Char('f'));
        assert_eq!(a.line.text(), "f");
        assert!(f.seen.lock().unwrap().is_empty());
        // a line that carries an id; a held key (repeat) sends nothing, the press does
        let mut b = cursor_on("hi");
        b.channels[0].messages[0].uid = Some("77".into());
        live(&mut b);
        let rep = KeyEvent {
            code: KeyCode::Char('f'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Repeat,
            state: KeyEventState::NONE,
        };
        handle_key(&mut b, rep);
        assert!(f.seen.lock().unwrap().is_empty(), "a repeat never follows");
        key(&mut b, KeyCode::Char('f'));
        let m = b
            .special
            .social_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("answered");
        assert!(
            matches!(m, crate::social::Msg::Followed { say, .. } if say == "following amy · undo: /unfollow amy")
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(
            (seen[0].0.as_str(), seen[0].1.as_str()),
            ("POST", "https://h.test/api/cli/follow/77")
        );
    }

    #[test]
    fn an_opener_that_failed_replaces_the_opening_line() {
        let mut a = cursor_on("https://a.com/x");
        (a.open_tx, a.open_rx) = std::sync::mpsc::channel();
        key(&mut a, KeyCode::Char('o'));
        key(&mut a, KeyCode::Enter);
        assert_eq!(a.status.as_deref(), Some("opening a.com"));
        drain_open_fails(&mut a);
        assert_eq!(
            a.status.as_deref(),
            Some("opening a.com"),
            "success changes nothing"
        );
        a.open_tx.send("xdg-open".into()).unwrap();
        drain_open_fails(&mut a);
        assert_eq!(a.status.as_deref(), Some("xdg-open did not open the link"));
    }

    #[test]
    fn a_link_wrapped_over_several_rows_still_opens_whole() {
        let long = format!("https://example.com/{}", "a".repeat(300));
        let mut a = cursor_on(&format!("see {long} now"));
        key(&mut a, KeyCode::Char('o'));
        key(&mut a, KeyCode::Enter);
        assert_eq!(crate::openurl::opened(), [long]);
    }

    #[test]
    fn a_lookalike_host_is_never_listed_as_the_real_one() {
        let mut a = cursor_on("https://\u{0430}pple.com/login");
        key(&mut a, KeyCode::Char('o'));
        for r in rows(&a) {
            assert!(!r.contains("apple.com") || r.contains("xn--"), "{r:?}");
        }
        if a.tab_pick.is_some() {
            assert!(rows(&a)[0].starts_with(" xn--"), "{:?}", rows(&a));
        } else {
            // refused: said in words, nothing to open
            assert_eq!(
                a.status.as_deref(),
                Some("that link's host has letters from another alphabet, so it isn't opened")
            );
        }
        assert!(crate::openurl::opened().is_empty());
    }

    #[test]
    fn a_hostile_link_is_refused_in_plain_words_and_never_opened() {
        for text in [
            "https://a.com/\u{9c}x",
            "https://a.com/\x1b]0;x\x07",
            "https://",
        ] {
            let mut a = cursor_on(text);
            key(&mut a, KeyCode::Char('o'));
            assert!(a.tab_pick.is_none(), "{text:?}");
            assert!(crate::openurl::opened().is_empty(), "{text:?}");
        }
        let mut a = cursor_on("https://a.com/\u{9c}x");
        key(&mut a, KeyCode::Char('o'));
        assert_eq!(
            a.status.as_deref(),
            Some("not a web link, only http and https open")
        );
        // the opener refuses on its own too, whatever reaches it
        assert!(
            crate::openurl::open("javascript:alert(1)", &std::sync::mpsc::channel().0).is_err()
        );
        assert!(crate::openurl::open("file:///etc/passwd", &std::sync::mpsc::channel().0).is_err());
        assert!(crate::openurl::opened().is_empty());
    }

    #[test]
    fn h_flips_the_clock_between_24h_and_12h_and_says_which() {
        let mut a = crate::special::tests::app();
        let h = || KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT);
        assert!(!a.twelve, "24h by default, like the site");
        handle_key(&mut a, h());
        assert!(a.twelve);
        assert_eq!(a.status.as_deref(), Some("clock: 12h"));
        handle_key(&mut a, h());
        assert!(!a.twelve);
        assert_eq!(a.status.as_deref(), Some("clock: 24h"));
    }

    #[test]
    fn a_w_d_set_the_ping_bell_title_and_notification_and_say_which() {
        use crate::alert::Bell;
        let mut a = crate::special::tests::app();
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT);
        a.alerts.tmux = false;
        assert_eq!(a.alerts.bell, Bell::Off, "silent by default");
        assert!(a.alerts.title && !a.alerts.notify, "notify is opt-in");
        handle_key(&mut a, key('A'));
        assert_eq!(a.alerts.bell, Bell::Away);
        handle_key(&mut a, key('A'));
        assert_eq!(a.alerts.bell, Bell::Always);
        assert_eq!(a.status.as_deref(), Some("ping bell always on"));
        handle_key(&mut a, key('A'));
        assert_eq!(a.alerts.bell, Bell::Off);
        handle_key(&mut a, key('W'));
        assert!(!a.alerts.title);
        handle_key(&mut a, key('D'));
        assert!(a.alerts.notify);
        assert_eq!(a.status.as_deref(), Some("ping notifications on"));
    }

    #[test]
    fn d_inside_tmux_says_once_that_tmux_needs_passthrough() {
        let mut a = crate::special::tests::app();
        a.alerts.tmux = true;
        let d = || KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT);
        handle_key(&mut a, d());
        assert!(a.alerts.notify);
        assert!(a
            .status
            .as_deref()
            .unwrap()
            .contains("allow-passthrough on"));
        handle_key(&mut a, d());
        handle_key(&mut a, d());
        assert_eq!(
            a.status.as_deref(),
            Some("ping notifications on"),
            "only the first time"
        );
    }

    #[test]
    fn e_turns_personal_emotes_off_and_on_and_says_which() {
        let mut a = crate::special::tests::app();
        assert!(a.personal.on(), "on by default, like the desktop");
        let e = KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT);
        handle_key(&mut a, e);
        assert!(!a.personal.on());
        assert_eq!(a.status.as_deref(), Some(tr("input.status_personal_off")));
        handle_key(&mut a, e);
        assert!(a.personal.on());
        assert_eq!(a.status.as_deref(), Some(tr("input.status_personal_on")));
    }

    #[test]
    fn b_turns_big_emote_lines_off_and_on_and_says_which() {
        let mut a = crate::special::tests::app();
        assert!(!a.big_lines, "off by default");
        let b = KeyEvent::new(KeyCode::Char('B'), KeyModifiers::SHIFT);
        handle_key(&mut a, b);
        assert!(a.big_lines);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_big_on")));
        handle_key(&mut a, b);
        assert!(!a.big_lines);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_big_off")));
    }

    #[test]
    fn alt_digits_map_to_tab_indexes_and_plain_digits_do_not() {
        let alt = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        assert_eq!(alt_tab_index(&alt('1')), Some(0));
        assert_eq!(alt_tab_index(&alt('9')), Some(8));
        assert_eq!(alt_tab_index(&alt('0')), None);
        assert_eq!(alt_tab_index(&alt('a')), None);
        let plain = KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE);
        assert_eq!(alt_tab_index(&plain), None);
    }
}

#[cfg(test)]
mod send_tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::{Duration, Instant};
    const ROWS_MAX: usize = crate::tablist::ROWS;

    /// a live-mode app: tab 0 twitch xqc, 1 kick kripp, 2 youtube vid1, with the
    /// relay's outbound queue in hand to count what leaves.
    fn app() -> (App, Receiver<net::Outbound>) {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.channels
            .push(heatsync_core::Channel::new("vid1", Platform::Youtube, 50));
        a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
        let (tx, rx) = channel();
        a.out = Some(tx);
        (a, rx)
    }

    fn type_line(a: &mut App, text: &str) {
        a.mode = InputMode::Insert;
        for c in text.chars() {
            handle_key(
                a,
                crossterm::event::KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            );
        }
        handle_key(
            a,
            crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
    }

    #[test]
    fn a_multi_line_paste_lands_in_the_box_and_sends_nothing() {
        let (mut a, rx) = app();
        a.mode = InputMode::Insert;
        a.line.replace_range(0, 0, "hi ");
        paste(&mut a, "line one\r\nline two\n\tthree\u{7}\n");
        assert_eq!(a.line.text(), "hi line one line two three ");
        assert_eq!(a.mode, InputMode::Insert);
        assert!(rx.try_recv().is_err(), "a paste never sends");
        assert!(a.completion.is_none(), "a tab in a paste is no completion");
        // the cursor is after what was pasted, so typing goes on from there
        paste(&mut a, "x");
        assert!(a.line.text().ends_with("three x"));
    }

    #[test]
    fn a_channel_address_pasted_into_the_o_box_lands_in_its_filter() {
        let mut a = crate::special::tests::app();
        a.mode = InputMode::Pick;
        a.picker = Some(crate::picker::Picker::new(None, false));
        paste(&mut a, " https://www.twitch.tv/xqc\n");
        assert_eq!(
            a.picker.as_ref().unwrap().filter,
            "https://www.twitch.tv/xqc"
        );
    }

    #[test]
    fn a_channel_address_pasted_over_a_name_being_renamed_replaces_it() {
        let mut a = crate::special::tests::app();
        a.mode = InputMode::SlotEdit(crate::app::Slot::Of(heatsync_core::Platform::Twitch));
        a.input = "xqc".into();
        paste(&mut a, "https://www.twitch.tv/forsen\n");
        assert_eq!(a.input, "https://www.twitch.tv/forsen");
        paste(&mut a, "x");
        assert_eq!(a.input, "https://www.twitch.tv/forsenx", "a word adds on");
    }

    #[test]
    fn a_paste_where_there_is_no_text_box_does_nothing() {
        let (mut a, rx) = app();
        let n = a.channels.len();
        a.mode = InputMode::Normal;
        paste(&mut a, "x\nq\ndd\nQ");
        assert_eq!(a.channels.len(), n, "no key in it was read as a command");
        assert_eq!(a.mode, InputMode::Normal);
        assert!(a.line.is_empty());
        assert!(rx.try_recv().is_err());
        a.mode = InputMode::Search;
        paste(&mut a, "foo\nbar");
        assert_eq!(a.search.query, "foo bar");
    }

    #[test]
    fn a_huge_paste_is_cut_at_the_cap() {
        let (mut a, _rx) = app();
        a.mode = InputMode::Insert;
        paste(&mut a, &"a".repeat(PASTE_MAX * 3));
        assert_eq!(a.line.text().chars().count(), PASTE_MAX);
    }

    fn chord(a: &mut App, c: char, m: KeyModifiers) -> Flow {
        handle_key(a, crossterm::event::KeyEvent::new(KeyCode::Char(c), m))
    }

    /// the key list is the truth: ctrl-u and ctrl-d are listed, ctrl or alt on any other letter is not a
    /// binding, so it does nothing (ctrl-x used to close the tab, ctrl-q to quit, ctrl-l to flip the list).
    #[test]
    fn a_letter_with_ctrl_or_alt_is_not_the_plain_key() {
        let (mut a, _rx) = app();
        a.mode = InputMode::Normal;
        let n = a.channels.len();
        let (stamps, list, counter) = (a.stamps, a.tab_list, a.tab_counter);
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            for c in "xlqtoamvQSLETHBAWD#/?npPgG ".chars() {
                assert!(chord(&mut a, c, m) == Flow::Continue, "{c} with {m:?}");
                assert_eq!(a.mode, InputMode::Normal, "{c} with {m:?} changed the mode");
            }
        }
        assert_eq!(a.channels.len(), n, "ctrl-x did not close a tab");
        assert_eq!((a.stamps, a.tab_list), (stamps, list));
        assert!(a.tab_counter == counter);
        assert!(!a.paused);
        // the plain keys still work, and so do the two listed with ctrl
        chord(&mut a, 'L', KeyModifiers::SHIFT);
        assert_ne!(a.tab_list, list, "shift is just a capital");
        assert!(chord(&mut a, 'q', KeyModifiers::NONE) == Flow::Quit);
        let at = a.focus;
        chord(&mut a, 'd', KeyModifiers::CONTROL);
        chord(&mut a, 'u', KeyModifiers::CONTROL);
        assert_eq!(a.focus, at, "half pages scroll, they do not change tabs");
        assert_eq!(a.mode, InputMode::Normal);
    }

    /// windows reports AltGr as ctrl+alt: a character typed that way is still typed.
    #[test]
    fn altgr_still_types_the_character() {
        let (mut a, _rx) = app();
        a.mode = InputMode::Normal;
        let before = a.tab_counter;
        chord(&mut a, '#', KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert!(a.tab_counter != before);
    }

    /// a test never touches the person's real settings folder: a sent line is kept in the test folder
    /// (a live app) or not at all (the demo), and the real history file is byte for byte what it was.
    #[test]
    fn sending_a_line_never_reaches_the_real_config_folder() {
        let real = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(".config/heatsync/history"));
        let before = real.as_ref().map(|p| std::fs::read(p).ok());
        let test_dir = crate::config::dir().expect("a folder");
        assert!(
            test_dir.starts_with(std::env::temp_dir()),
            "tests keep their files in a throwaway folder, not {test_dir:?}"
        );
        let hist = test_dir.join("history");

        // other tests save their own history into the same test folder while this one runs, so the
        // file is read for this test's own line, never for whether it exists
        let holds = |w: &str| std::fs::read_to_string(&hist).is_ok_and(|t| t.contains(w));
        let mut mock = crate::special::tests::app();
        assert!(matches!(mock.feed, Feed::Mock(_)));
        // the line a live app keeps, below; no other test types it
        type_line(&mut mock, "/help me");
        assert!(!holds("/help me"), "the demo keeps no history");

        // a parallel save can replace the file between this save and the read: a few tries. a line
        // the same as the last one is not recorded again and saves nothing, so another comes first
        let (mut live, _rx) = app();
        let kept = (0..20).any(|_| {
            type_line(&mut live, "/help help");
            type_line(&mut live, "/help me");
            holds("/help me")
        });
        assert!(kept, "a live app keeps its history in the test folder");

        if let Some(p) = &real {
            assert_eq!(&std::fs::read(p).ok(), before.as_ref().unwrap());
        }
    }

    /// the user types `text` and hits enter `n` times (a held or double-tapped key).
    fn enter(a: &mut App, text: &str, n: usize) {
        a.line.replace_range(0, 0, text);
        for _ in 0..n {
            send_focused(a);
        }
    }

    fn chats(rx: &Receiver<net::Outbound>) -> Vec<(Platform, String, String)> {
        rx.try_iter()
            .filter_map(|o| match o {
                net::Outbound::Chat {
                    platform,
                    channel,
                    text,
                    ..
                } => Some((platform, channel, text)),
                _ => None,
            })
            .collect()
    }

    fn em7(n: &str) -> heatsync_core::emote::Emote {
        heatsync_core::emote::Emote {
            name: n.into(),
            url: format!("https://cdn/{n}.webp"),
            provider: "7tv".into(),
            id: n.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
        }
    }

    /// tab `i` knows PogU (room) and PogChamp / MegaPog (globals); the saver is a
    /// channel in hand.
    fn pog_app(
        i: usize,
    ) -> (
        App,
        Receiver<crate::usagestore::Uses>,
        Receiver<net::Outbound>,
    ) {
        use heatsync_core::emote::EmoteSet;
        let (mut a, rx) = app();
        a.focus = i;
        let mut set = EmoteSet::from_list([em7("PogU")]);
        set.merge(EmoteSet::from_global_list([
            em7("PogChamp"),
            em7("MegaPog"),
        ]));
        a.emotes[i] = set.into();
        let (tx, saved) = channel();
        a.usage_tx = tx;
        a.mode = InputMode::Insert;
        (a, saved, rx)
    }

    fn walk(a: &mut App) -> String {
        a.line
            .replace_range(0, a.line.text().chars().count(), "pog");
        a.completion = None;
        complete_step(a, 1);
        let out = a.line.text();
        a.line.replace_range(0, out.chars().count(), "");
        out
    }

    fn xmas_app() -> App {
        let (mut a, _saved, _rx) = pog_app(0);
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([
            em7("PogU"),
            em7("PogXmas"),
            em7("PogMega"),
        ])
        .into();
        a.mode = InputMode::Normal;
        a
    }

    fn typed_tab(a: &mut App) -> String {
        a.mode = InputMode::Insert;
        a.line
            .replace_range(0, a.line.text().chars().count(), "pog");
        a.completion = None;
        press(a, KeyCode::Tab, KeyModifiers::NONE);
        a.line.text()
    }

    #[test]
    fn the_holiday_command_turns_it_on_and_off_and_says_which() {
        let mut a = xmas_app();
        a.mode = InputMode::Insert;
        assert!(!a.holiday_first, "off by default");
        typed(&mut a, "/holiday");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.holiday_first);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_holiday_on")));
        typed(&mut a, "/holiday");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(!a.holiday_first);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_holiday_off")));
        press(&mut a, KeyCode::Char('O'), KeyModifiers::SHIFT);
        assert!(!a.holiday_first, "no key of its own");
    }

    #[test]
    fn tab_leads_a_christmas_emote_only_with_the_setting_on_in_december() {
        let mut a = xmas_app();
        a.month = || 12;
        assert_eq!(typed_tab(&mut a), "PogU", "setting off: the usual first");
        let mut a = xmas_app();
        a.holiday_first = true;
        a.month = || 12;
        assert_eq!(
            typed_tab(&mut a),
            "PogXmas",
            "on in december: christmas leads"
        );
        let mut a = xmas_app();
        a.holiday_first = true;
        a.month = || 6;
        assert_eq!(typed_tab(&mut a), "PogU", "on in june: nothing changes");
    }

    #[test]
    fn what_you_send_leads_tab_next_time_and_is_saved_off_the_ui_thread() {
        // kick tab, ext relay: a send that goes out
        let (mut a, saved, _rx) = pog_app(1);
        assert_eq!(walk(&mut a), "PogU");
        enter(&mut a, "gg PogChamp", 1);
        let got = saved.try_recv().expect("a send goes to the saver");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "7tv:PogChamp");
        // now it starts with what they typed, so it leads the room
        assert_eq!(walk(&mut a), "PogChamp");
        // a line with no emote in it saves nothing
        enter(&mut a, "hello there", 1);
        assert!(saved.try_recv().is_err());
    }

    #[test]
    fn a_refused_send_counts_nothing_and_a_retry_counts_once() {
        // twitch tab, no login and no sender: every Enter is refused, the line stays
        let (mut a, saved, _rx) = pog_app(0);
        enter(&mut a, "PogChamp PogChamp PogChamp", 3);
        assert!(saved.try_recv().is_err(), "a refusal is not a use");
        assert!(a.usage.is_empty());
        assert_eq!(walk_score(&a), 0.0);
        // the login arrives; the same line goes out on the next Enter
        let (ttx, _trx) = channel();
        a.twitch_tx = Some(ttx);
        enter(&mut a, "", 1);
        let got = saved.try_recv().expect("the send that went");
        // three of one word are one picture, once
        assert_eq!(got.len(), 1);
        assert!(near(walk_score(&a), 1.0), "{}", walk_score(&a));
        assert!(saved.try_recv().is_err());
    }

    fn walk_score(a: &App) -> f64 {
        a.usage.score("7tv:PogChamp", crate::clock::now_secs())
    }

    /// one use reads as one. a use fades by the second, so a test that crosses a second between the
    /// send and the read sees a hair under 1.0 (macos ci, 12-12): near enough is one, never zero or two.
    fn near(score: f64, want: f64) -> bool {
        (score - want).abs() < 1e-3
    }

    #[test]
    fn a_heatsync_send_counts_when_the_server_took_it_and_not_when_it_refused() {
        use crate::hsauth::testkit::{client as fake_client, Fake};
        use serde_json::json;
        for (ok, want) in [(true, 1.0), (false, 0.0)] {
            let reply = if ok {
                Ok((200, json!({"success": true})))
            } else {
                Ok((403, json!({"error": "no"})))
            };
            let f = Fake::new(vec![reply]);
            let (mut a, saved, _rx) = pog_app(0);
            a.hs = Some(fake_client(&f));
            let (tx, rx) = channel();
            a.hs_tx = tx;
            a.hs_notes = rx;
            enter(&mut a, "PogChamp PogChamp", 1);
            // handed to the server, not yet counted: the answer decides
            assert!(a.usage.is_empty());
            let t0 = Instant::now();
            // the answer comes from another thread: a loaded runner gets time, a quick one leaves at once
            while t0.elapsed() < Duration::from_secs(10) && a.usage.is_empty() == ok {
                crate::feed::drain_hs(&mut a);
                if !ok && t0.elapsed() > Duration::from_millis(300) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            crate::feed::drain_hs(&mut a);
            assert!(
                near(walk_score(&a), want),
                "ok={ok} score={}",
                walk_score(&a)
            );
            assert_eq!(saved.try_recv().is_ok(), ok);
        }
    }

    /// a kick room where this account has itself used one of kick's own emotes.
    fn kick_room(a: &mut App, id: &str) {
        let e = heatsync_core::emote::Emote {
            name: "KEKW".into(),
            url: format!("https://files.kick.com/emotes/{id}/fullsize"),
            provider: "kick".into(),
            id: id.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
        };
        let k = crate::refresh::key(Platform::Kick, "kripp");
        a.refresh.prove(&k, &e);
    }

    #[test]
    fn a_kick_send_carries_its_own_emotes_in_kicks_token_format() {
        let (mut a, rx) = app();
        a.focus = 1; // kick
        kick_room(&mut a, "37226");
        enter(&mut a, "KEKW hi KEKW", 1);
        assert_eq!(
            chats(&rx),
            vec![(
                Platform::Kick,
                "kripp".to_string(),
                "[emote:37226:KEKW] hi [emote:37226:KEKW]".to_string()
            )]
        );
    }

    #[test]
    fn each_typed_line_goes_out_under_its_own_send_id_the_stand_in_wears_too() {
        let (mut a, rx) = app();
        a.focus = 1; // kick
        enter(&mut a, "one", 1);
        enter(&mut a, "two", 1);
        let ids: Vec<String> = rx
            .try_iter()
            .filter_map(|o| match o {
                net::Outbound::Chat { send_id, .. } => Some(send_id),
                _ => None,
            })
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.iter().all(|i| !i.is_empty()));
        assert_ne!(ids[0], ids[1], "two lines are two sends");
        let rows: Vec<_> = a.channels[1]
            .messages
            .iter()
            .filter_map(|m| m.extra.sent.as_ref().map(|s| s.id.clone()))
            .collect();
        assert_eq!(rows, ids, "the stand-in rows carry the ids that went out");
    }

    #[test]
    fn a_kick_emote_without_a_numeric_id_goes_out_as_the_plain_word() {
        let (mut a, rx) = app();
        a.focus = 1;
        kick_room(&mut a, "");
        enter(&mut a, "KEKW", 1);
        assert_eq!(chats(&rx)[0].2, "KEKW");
    }

    #[test]
    fn only_kick_gets_tokens() {
        let (mut a, rx) = app();
        // the same set in a youtube room is sent as typed (a twitch tab with no
        // login sends nothing, so the relay is the only path to read)
        kick_room(&mut a, "37226");
        a.emotes[2] = (*a.emotes[1]).clone().into();
        a.focus = 2;
        enter(&mut a, "KEKW", 1);
        let sent = chats(&rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].2, "KEKW");
    }

    /// 26 tokens + their spaces are 493 units; `tail` makes the rest.
    fn kick_line(tail: &str) -> String {
        let mut words = vec!["KEKW"; 26];
        words.push(tail);
        words.join(" ")
    }

    #[test]
    fn the_kick_cap_is_500_utf16_units_exactly() {
        let token = "[emote:37226:KEKW]";
        for (tail, tokens) in [
            ("abcdef", true),                        // 493 + 1 + 6 = 500: fits
            ("abcdefg", false),                      // 501: plain words
            ("\u{1f600}\u{1f600}\u{1f600}", true),   // astral: 3 chars are 6 units = 500
            ("\u{1f600}\u{1f600}\u{1f600}a", false), // 501
        ] {
            let (mut a, rx) = app();
            a.focus = 1;
            kick_room(&mut a, "37226");
            let line = kick_line(tail);
            enter(&mut a, &line, 1);
            let want = if tokens {
                vec![token; 26].join(" ") + " " + tail
            } else {
                line
            };
            assert_eq!(chats(&rx)[0].2, want, "tail {tail:?}");
        }
    }

    #[test]
    fn a_kick_line_too_long_for_the_tokens_goes_out_as_plain_words() {
        let (mut a, rx) = app();
        a.focus = 1;
        kick_room(&mut a, "37226");
        // 60 words: 4 chars each plain (299 with the spaces) but 18 each as a token
        let line = vec!["KEKW"; 60].join(" ");
        enter(&mut a, &line, 1);
        assert_eq!(chats(&rx)[0].2, line);
    }

    #[test]
    fn a_relay_send_goes_out_once_however_many_times_enter_lands() {
        let (mut a, rx) = app();
        a.focus = 1; // kick
        enter(&mut a, "hello", 3);
        assert_eq!(
            chats(&rx),
            [(Platform::Kick, "kripp".to_string(), "hello".to_string())]
        );
        assert!(a.line.is_empty(), "the line went; nothing left to resend");
        a.focus = 2; // youtube
        enter(&mut a, "yo", 2);
        assert_eq!(
            chats(&rx),
            [(Platform::Youtube, "vid1".to_string(), "yo".to_string())]
        );
    }

    #[test]
    fn a_twitch_and_a_direct_kick_send_go_out_once() {
        let (mut a, _rx) = app();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        a.focus = 0;
        enter(&mut a, "hi twitch", 2);
        assert_eq!(trx.try_iter().count(), 1);
        let (ktx, krx) = channel();
        a.kick_tx = Some(ktx);
        a.focus = 1;
        enter(&mut a, "hi kick", 2);
        assert_eq!(krx.try_iter().count(), 1);
    }

    #[test]
    fn a_send_with_no_login_of_any_kind_says_which_login_to_make_and_that_no_account_is_needed() {
        let (mut a, _rx) = app();
        a.out = None;
        a.hs = None;
        a.focus = 0; // twitch
        enter(&mut a, "hi", 2);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("input.status_no_login_twitch"))
        );
        assert!(tr("input.status_no_login_twitch").contains("login twitch"));
        a.focus = 1; // kick
        enter(&mut a, "hi", 2);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_no_login_kick")));
        assert!(tr("input.status_no_login_kick").contains("login kick"));
    }

    #[test]
    fn a_direct_send_carries_its_picks_for_a_ticket_and_only_the_picks() {
        let (mut a, _rx) = app();
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([em7("PogU")]).into();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        a.focus = 0;
        enter(&mut a, "PogU hello PogU", 2);
        let sent = trx.try_recv().unwrap();
        assert_eq!(sent.1, "PogU hello PogU", "the words go as typed");
        let tag = sent.3.expect("a direct send carries a tag");
        assert_eq!(tag.refs.len(), 1);
        assert_eq!(tag.refs["PogU"]["p"], "7tv");
        enter(&mut a, "no emotes here", 2);
        assert!(trx.try_recv().unwrap().3.unwrap().refs.is_empty());
    }

    /// a merged twitch+kick tab (xqc), twitch via its own sender, kick via the relay.
    fn merged() -> (
        App,
        Receiver<net::Outbound>,
        Receiver<crate::twitch::Ask>,
        Sender<crate::twitch::Note>,
    ) {
        let (mut a, rx) = app();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        let (ntx, nrx) = channel();
        a.twitch_notes = Some(nrx);
        a.channels[0].extra = vec![(Platform::Kick, "xqc".into())];
        // the send is to both feeds (an untouched tab sends to one: see `an_untouched_tab_sends_to_its_one_channel`)
        assert!(a.channels[0].toggle_send("kick", true, &[], &|_, _| false));
        a.focus = 0;
        a.mode = InputMode::Insert;
        (a, rx, trx, ntx)
    }

    /// where the tab's first channel's line goes now, as platforms.
    fn goes_to(a: &App) -> Vec<Platform> {
        a.channels[0]
            .send_legs(&[], &|_, _| false, None)
            .iter()
            .map(|l| l.0)
            .collect()
    }

    fn press(a: &mut App, code: KeyCode, m: KeyModifiers) {
        handle_key(a, crossterm::event::KeyEvent::new(code, m));
    }

    fn typed(a: &mut App, text: &str) {
        a.line.replace_range(0, a.line.text().chars().count(), text);
    }

    #[test]
    fn tab_opens_the_emote_list_only_with_the_setting_on() {
        let (mut a, _saved, _rx) = pog_app(0);
        // off: the classic tab completes in place and no list opens
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_ne!(a.line.text(), "pog", "completed in place");
        // on: the first tab opens the list and leaves the text alone
        a.tab_list = true;
        a.completion = None;
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "pog");
        assert_eq!(a.tab_pick.as_ref().map(|p| p.height()), Some(3));
        // tab and arrows move, wrapping; shift-tab / up go back
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(2));
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(0));
        press(&mut a, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(2));
        // enter inserts the pick (and sends nothing)
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert!(
            ["PogU", "PogChamp", "MegaPog"].contains(&a.line.text().as_str()),
            "{}",
            a.line.text()
        );
        // esc closes and leaves the text; another key closes and types
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "pog");
        assert!(a.mode == InputMode::Insert);
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut a, KeyCode::Char('z'), KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "pogz");
    }

    /// the person types `text` a key at a time (the real path: the list follows each one).
    fn keys(a: &mut App, text: &str) {
        for c in text.chars() {
            press(a, KeyCode::Char(c), KeyModifiers::NONE);
        }
    }

    /// what the open list shows, one string per row.
    fn rows(a: &App) -> Vec<String> {
        a.tab_pick
            .as_ref()
            .map(|p| {
                p.lines(120)
                    .iter()
                    .map(|l| l.spans[0].content.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// the words of the local note rows in the focused tab.
    fn notes(a: &App) -> Vec<String> {
        a.channels[a.focus]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    #[test]
    fn a_slash_opens_the_command_list_and_it_narrows_as_you_type() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/");
        assert!(a.tab_pick.is_some(), "a slash at the start opens the list");
        assert_eq!(rows(&a).len(), ROWS_MAX, "all of them, the window shows 8");
        keys(&mut a, "ti");
        let r = rows(&a);
        assert!(r[0].contains("/timeout <user> [10m|1h] [reason]"), "{r:?}");
        assert!(r[0].contains(tr("slash.d_timeout")), "{r:?}");
        assert_eq!(r.len(), 3, "narrowed to what holds `ti`: {r:?}");
        keys(&mut a, "x");
        assert!(a.tab_pick.is_none(), "nothing matches: no list");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        // a slash that is not the first character opens nothing
        typed(&mut a, "");
        keys(&mut a, "hi /ti");
        assert!(a.tab_pick.is_none());
    }

    #[test]
    fn aliases_match_and_prefixes_come_before_contains() {
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/lea");
        assert!(rows(&a)[0].starts_with(" /part"), "leave is part's alias");
        typed(&mut a, "");
        keys(&mut a, "/bl");
        let r = rows(&a);
        assert!(r[0].starts_with(" /block "), "{r:?}");
        assert!(
            r[4].starts_with(" /unblock ") && r[5].starts_with(" /unblockemote"),
            "contains comes last: {r:?}"
        );
    }

    #[test]
    fn enter_on_the_list_fills_the_command_and_never_sends() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/ti");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/timeout ");
        assert!(a.tab_pick.is_none(), "the list closes on the pick");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        assert!(notes(&a).is_empty());
        // arrows move, and enter takes the row under the pick
        typed(&mut a, "");
        keys(&mut a, "/un");
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/unblock ");
    }

    #[test]
    fn enter_on_a_whole_command_that_needs_nothing_runs_it_in_one_press() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/mentions");
        assert!(a.tab_pick.is_some());
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "it ran, not just filled");
        assert!(a.tab_pick.is_none());
        assert_eq!(a.channels[a.focus].kind, heatsync_core::TabKind::Mentions);
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        // an alias typed whole counts the same
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/exit");
        let k = crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(handle_key(&mut a, k) == Flow::Quit);
    }

    #[test]
    fn enter_on_a_whole_command_that_needs_an_argument_fills_a_space_and_keeps_the_box() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/join");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/join ");
        assert!(a.tab_pick.is_none());
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        assert!(a.status.is_none(), "nothing ran");
    }

    #[test]
    fn the_exact_name_is_the_pick_and_me_goes_out_as_it_always_did() {
        // /op and /w pick themselves, not /open or /whispers
        for (typed_text, want) in [("/op", "/op "), ("/w", "/w "), ("/j", "/join ")] {
            let (mut a, rx, trx, _ntx) = merged();
            keys(&mut a, typed_text);
            press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
            assert_eq!(a.line.text(), want);
            assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        }
        // a bare /me is the platform's line, as with the list closed
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/me");
        assert!(rows(&a)[0].starts_with(" /me "), "{:?}", rows(&a));
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty());
        assert_eq!((trx.try_iter().count(), rx.try_iter().count()), (1, 1));
        // and /me hi goes as before
        keys(&mut a, "/me hi");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(trx.try_iter().count(), 1);
    }

    #[test]
    fn a_slash_that_is_not_followed_by_a_letter_is_text_and_opens_no_list() {
        for line in ["/3", "/:)", "/ツ", "/ hello", "/3 apples"] {
            let (mut a, _rx, trx, _ntx) = merged();
            keys(&mut a, line);
            assert!(a.tab_pick.is_none(), "{line} opened a list");
            press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
            assert!(a.line.is_empty(), "{line} was not sent");
            assert_eq!(trx.try_iter().count(), 1, "{line}");
            assert!(a
                .status
                .as_deref()
                .is_none_or(|s| !s.contains("not a command")));
        }
        // a letter word that is nothing refuses, even through /r/foo
        let (mut a, _rx, trx, _ntx) = merged();
        keys(&mut a, "/r/foo");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/r/foo");
        assert_eq!(trx.try_iter().count(), 0);
    }

    #[test]
    fn a_command_that_sends_nothing_leaves_the_reply_target_alone() {
        let (mut a, _rx, trx, _ntx) = merged();
        a.reply = Some(("m1".into(), "bob".into()));
        typed(&mut a, "/help");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty());
        assert!(a.reply.is_some(), "/help took the reply target");
        assert_eq!(trx.try_iter().count(), 0);
        // a chat line still takes it
        keys(&mut a, "hi");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.reply.is_none());
    }

    #[test]
    fn case_and_trailing_spaces_do_not_stop_a_command() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/MENTIONS  ");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "ran");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        keys(&mut a, "/MENTIONS");
        assert!(a.tab_pick.is_some());
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "ran with the list open too");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn the_list_and_the_reply_target_and_the_tab_and_backspace() {
        let (mut a, rx, trx, _ntx) = merged();
        // a reply target set while the list opens survives the pick
        a.reply = Some(("m1".into(), "bob".into()));
        keys(&mut a, "/ti");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/timeout ");
        assert!(a.reply.is_some());
        // backspace to an empty box closes it
        typed(&mut a, "");
        keys(&mut a, "/");
        assert!(a.tab_pick.is_some());
        press(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
        assert!(a.line.is_empty() && a.tab_pick.is_none());
        // a tab switched under an open list closes it; nothing is sent, the draft stays
        keys(&mut a, "/ti");
        assert!(a.tab_pick.is_some());
        a.focus = 1;
        assert!(drop_stale_list(&mut a));
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "/ti");
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn the_list_draws_in_a_narrow_and_a_short_terminal() {
        use ratatui::{backend::TestBackend, Terminal};
        for (w, h) in [(20u16, 24u16), (80, 5), (20, 5), (1, 1)] {
            let (mut a, _rx, _trx, _ntx) = merged();
            keys(&mut a, "/");
            assert!(a.tab_pick.is_some());
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| crate::draw::ui(f, &a)).unwrap();
        }
    }

    #[test]
    fn tab_picks_the_one_command_left_and_walks_when_there_are_more() {
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/ment");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/mentions ");
        typed(&mut a, "");
        keys(&mut a, "/un");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(a.tab_pick.as_ref().map(|p| p.sel()), Some(1), "tab moves");
        assert_eq!(a.line.text(), "/un");
    }

    #[test]
    fn esc_closes_the_command_list_and_keeps_the_text() {
        let (mut a, _rx, _trx, _ntx) = merged();
        keys(&mut a, "/ti");
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), "/ti");
        assert!(
            a.mode == InputMode::Insert,
            "esc closed the list, not the box"
        );
        // moving the cursor does not bring it back; typing does
        press(&mut a, KeyCode::Left, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        press(&mut a, KeyCode::End, KeyModifiers::NONE);
        keys(&mut a, "m");
        assert!(a.tab_pick.is_some());
    }

    #[test]
    fn a_colon_word_lists_the_rooms_emotes_and_enter_fills_the_name_over_the_colon() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, "hi :p");
        assert!(a.tab_pick.is_none(), "one letter is too few");
        keys(&mut a, "o");
        let p = a.tab_pick.as_ref().expect("two letters open the list");
        assert!(p.is_colon());
        assert_eq!(rows(&a).len(), 3, "{:?}", rows(&a));
        assert_eq!(rows(&a)[0].trim(), "PogU", "the room's own first");
        press(&mut a, KeyCode::Down, KeyModifiers::NONE);
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert!(
            a.line.text().starts_with("hi Pog") && !a.line.text().contains(':'),
            "{:?}",
            a.line.text()
        );
    }

    #[test]
    fn the_colon_list_narrows_as_it_is_typed_and_esc_closes_it_until_the_text_changes() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, ":po");
        assert_eq!(rows(&a).len(), 3);
        keys(&mut a, "gc");
        assert_eq!(rows(&a).len(), 1, "{:?}", rows(&a));
        press(&mut a, KeyCode::Esc, KeyModifiers::NONE);
        assert!(a.tab_pick.is_none());
        assert_eq!(a.line.text(), ":pogc");
        assert!(
            a.mode == InputMode::Insert,
            "esc closed the list, not the box"
        );
        keys(&mut a, "h");
        assert!(a.tab_pick.is_some(), "typing again brings it back");
        keys(&mut a, "x");
        assert!(a.tab_pick.is_none(), "nothing matches: no list");
        keys(&mut a, " ");
        assert!(a.tab_pick.is_none());
    }

    #[test]
    fn a_slash_command_still_wins_over_a_colon_and_a_space_closes_the_colon_list() {
        let (mut a, _saved, _rx) = pog_app(0);
        keys(&mut a, ":pog ");
        assert!(a.tab_pick.is_none(), "a space ends the word");
        typed(&mut a, "");
        keys(&mut a, "/me");
        assert!(a
            .tab_pick
            .as_ref()
            .is_some_and(|p| p.is_cmds() && !p.is_colon()));
    }

    #[test]
    fn a_space_after_the_command_closes_the_list_and_enter_sends_as_before() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/me");
        assert!(a.tab_pick.is_some());
        keys(&mut a, " ");
        assert!(a.tab_pick.is_none(), "a space after the name closes it");
        keys(&mut a, "waves");
        assert!(a.tab_pick.is_none());
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty(), "the line went");
        assert_eq!(trx.try_iter().count(), 1, "twitch got /me waves");
        assert_eq!(rx.try_iter().count(), 1, "and so did kick");
    }

    #[test]
    fn the_hide_switches_are_slash_commands_with_no_key_of_their_own() {
        let (mut a, rx, trx, _ntx) = merged();
        typed(&mut a, "/hidebots");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.filters.bots && !a.filters.cmds);
        typed(&mut a, "/hidebots");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(!a.filters.bots, "the same word turns it back off");
        for c in ['O', 'C', 'R'] {
            press(&mut a, KeyCode::Char(c), KeyModifiers::SHIFT);
        }
        assert!(!a.filters.bots && !a.filters.cmds && !a.filters.dupes);
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn help_prints_into_the_tab_as_local_rows_and_sends_nothing() {
        let (mut a, rx, trx, _ntx) = merged();
        // the fixture's tab keeps 50 rows and /help is longer than that: a real tab keeps 200
        let ch = &a.channels[0];
        let mut roomy = heatsync_core::Channel::new(&ch.name, ch.platform, 200);
        roomy.extra.clone_from(&ch.extra);
        a.channels[0] = roomy;
        typed(&mut a, "/help");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert!(a.line.is_empty());
        let n = notes(&a);
        assert!(n.contains(&tr("slash.g_mod").to_string()));
        assert!(n.iter().any(|r| r.contains("/join <channel>")));
        assert_eq!(n.len(), heatsync_core::cmds::TABLE.len() + 8);
        assert!(a.channels[0].messages.iter().all(|m| m.extra.local));
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        typed(&mut a, "/help timeout");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            notes(&a).last().map(String::as_str),
            Some(format!("  {}", tr("slash.d_timeout")).as_str())
        );
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
    }

    #[test]
    fn a_word_that_is_no_command_is_refused_and_the_text_stays() {
        let (mut a, rx, trx, _ntx) = merged();
        keys(&mut a, "/vip bob");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(a.line.text(), "/vip bob", "the draft stays in the box");
        assert_eq!(
            a.status.as_deref(),
            Some("/vip is not a command — /help lists them")
        );
        assert_eq!((rx.try_iter().count(), trx.try_iter().count()), (0, 0));
        assert!(notes(&a).is_empty());
        // `//` still sends a literal slash line
        typed(&mut a, "//vip bob");
        press(&mut a, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(trx.try_iter().count(), 1);
    }

    #[test]
    fn the_table_and_the_composer_agree_on_the_mod_commands() {
        use heatsync_core::cmds::{Route, TABLE};
        for s in TABLE.iter().filter(|s| s.route == Route::Mod) {
            for n in std::iter::once(&s.name).chain(s.aliases) {
                assert!(
                    modcmd::parse(&format!("/{n} bob"), |_| None).is_some(),
                    "/{n} is a mod row the composer does not run"
                );
            }
        }
        // and the composer runs nothing the table does not list
        for s in TABLE.iter().filter(|s| s.route != Route::Mod) {
            assert!(modcmd::parse(&format!("/{} bob", s.name), |_| None).is_none());
        }
        assert!(modcmd::parse("/vip bob", |_| None).is_none());
    }

    #[test]
    fn a_list_left_open_closes_when_the_line_or_the_tab_changes_under_it() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.tab_list = true;
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(
            a.tab_pick.is_some() && !drop_stale_list(&mut a),
            "its own state is fresh"
        );
        // the text is replaced from outside (refused words handed back): the list goes, enter inserts nothing
        typed(&mut a, "something else");
        assert!(drop_stale_list(&mut a));
        assert!(a.tab_pick.is_none());
        // a tab switch
        typed(&mut a, "pog");
        press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
        assert!(a.tab_pick.is_some());
        a.focus = 1;
        assert!(drop_stale_list(&mut a));
    }

    #[test]
    fn the_list_needs_two_letters_and_a_match() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.tab_list = true;
        for word in ["p", "qqxx"] {
            typed(&mut a, word);
            press(&mut a, KeyCode::Tab, KeyModifiers::NONE);
            assert!(a.tab_pick.is_none(), "{word}");
        }
    }

    #[test]
    fn capital_l_turns_the_list_off_and_on_and_says_which() {
        let (mut a, _saved, _rx) = pog_app(0);
        a.mode = InputMode::Normal;
        assert!(!a.tab_list, "off by default");
        press(&mut a, KeyCode::Char('L'), KeyModifiers::SHIFT);
        assert!(a.tab_list);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_tablist_on")));
        press(&mut a, KeyCode::Char('L'), KeyModifiers::SHIFT);
        assert!(!a.tab_list);
    }

    #[test]
    fn a_merged_tab_sends_to_every_leg_until_you_pick() {
        let (mut a, rx, trx, _n) = merged();
        enter(&mut a, "one line", 1);
        assert_eq!(trx.try_iter().count(), 1);
        let got = chats(&rx);
        assert_eq!(got.len(), 1, "the kick leg gets its own copy");
        assert_eq!((got[0].0, got[0].2.as_str()), (Platform::Kick, "one line"));
        assert!(a.line.is_empty(), "went out: the box is clear");
    }

    #[test]
    fn alt_k_turns_the_kick_leg_off_and_the_line_goes_to_twitch_only() {
        let (mut a, rx, trx, _n) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
        enter(&mut a, "just twitch", 1);
        assert_eq!(trx.try_iter().count(), 1);
        assert!(chats(&rx).is_empty());
        // alt-k again: kick is back
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "both", 1);
        assert_eq!(trx.try_iter().count(), 1);
        assert_eq!(chats(&rx).len(), 1);
    }

    #[test]
    fn the_last_feed_cannot_be_turned_off() {
        let (mut a, _rx, _t, _n) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        press(&mut a, KeyCode::Char('t'), KeyModifiers::ALT);
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
        assert!(a.status.is_some(), "it says why");
    }

    #[test]
    fn an_untouched_tab_sends_to_its_one_channel() {
        let (mut a, rx, trx, _n) = merged();
        a.channels[0].send = Default::default();
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
        enter(&mut a, "one place", 1);
        assert_eq!(trx.try_iter().count(), 1);
        assert!(chats(&rx).is_empty(), "kick was never asked");
    }

    #[test]
    fn an_untouched_tab_whose_kick_stream_is_the_live_one_sends_to_kick() {
        let (mut a, _rx, _t, _n) = merged();
        a.channels[0].send = Default::default();
        a.streams.seed_live([(Platform::Kick, "xqc".to_string())]);
        let live = |p: Platform, n: &str| a.streams.is_live(p, n);
        let ch = &a.channels[0];
        let to: Vec<_> = ch.send_legs(&[], &live, None).iter().map(|l| l.0).collect();
        assert_eq!(to, vec![Platform::Kick]);
    }

    #[test]
    fn ctrl_n_steps_the_send_to_the_next_channel_and_wraps() {
        let (mut a, _rx, _t, _n) = merged();
        a.channels[0].send = Default::default();
        press(&mut a, KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(goes_to(&a), vec![Platform::Kick]);
        press(&mut a, KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(goes_to(&a), vec![Platform::Twitch]);
    }

    #[test]
    fn the_send_keys_do_nothing_on_a_tab_with_one_source() {
        let (mut a, _rx, _t, _n) = merged();
        a.channels[0].extra.clear();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        assert_eq!(goes_to(&a).len(), 1);
        assert!(a.status.is_none());
    }

    #[test]
    fn a_reply_goes_only_to_the_leg_of_the_line_it_answers() {
        let (mut a, rx, trx, _n) = merged();
        let mut m = a.channels[0].messages.back().cloned().unwrap_or_else(|| {
            let mut m = crate::sendmark::stand_in(Platform::Kick, "xqc", "bob", "yo", 1);
            m.extra.send = None;
            m
        });
        m.id = Some("k-1".into());
        m.platform = Platform::Kick;
        m.user = "bob".into();
        a.channels[0].messages.push_back(m);
        a.reply = Some(("k-1".into(), "bob".into()));
        enter(&mut a, "yo", 1);
        let tw: Vec<_> = trx.try_iter().collect();
        assert_eq!(tw.len(), 1);
        assert!(tw[0].2.is_none(), "twitch cannot thread a kick line");
        assert_eq!(chats(&rx).len(), 1);
    }

    fn refuse_twitch(a: &mut App, ntx: &Sender<crate::twitch::Note>, why: &str) {
        ntx.send(crate::twitch::Note {
            channel: Some("xqc".into()),
            text: why.into(),
            held: false,
        })
        .unwrap();
        crate::feed::drain_twitch(a);
    }

    #[test]
    fn alt_enter_sends_only_the_refused_leg_again_and_a_leg_with_no_link_is_not_tried() {
        let (mut a, rx, trx, ntx) = merged();
        enter(&mut a, "to both", 1);
        assert_eq!((trx.try_iter().count(), chats(&rx).len()), (1, 1));
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert_eq!(refused_rows(&a), 1);
        // alt-enter: twitch only, its ✗ row is replaced by a fresh stand-in, kick is not posted twice
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        let again: Vec<_> = trx.try_iter().collect();
        assert_eq!(
            (again.len(), again[0].0.as_str(), again[0].1.as_str()),
            (1, "xqc", "to both")
        );
        assert!(
            chats(&rx).is_empty(),
            "the leg that posted is never sent twice"
        );
        assert_eq!(refused_rows(&a), 0);
        // nothing refused left: it says so and sends nothing
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_resend_none")));
        assert_eq!(trx.try_iter().count(), 0);
        // a refused leg whose account is not linked is left alone
        refuse_twitch(&mut a, &ntx, "again");
        a.unlinked.insert(Platform::Twitch);
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!((trx.try_iter().count(), refused_rows(&a)), (0, 1));
    }

    #[test]
    fn a_leg_that_cannot_be_handed_over_keeps_its_refused_row() {
        let (mut a, _rx, trx, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "hi", 1);
        refuse_twitch(&mut a, &ntx, "slow mode");
        assert_eq!(refused_rows(&a), 1);
        drop(trx); // the twitch sender is gone: the send cannot leave
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(refused_rows(&a), 1, "the line is not silently lost");
    }

    #[test]
    fn alt_enter_empties_a_box_that_holds_the_very_words_it_sends_again() {
        let (mut a, _rx, trx, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "first", 1);
        refuse_twitch(&mut a, &ntx, "slow mode");
        assert_eq!(a.line.text(), "first", "handed back to the box");
        let _ = trx.try_iter().count();
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(trx.try_iter().count(), 1);
        assert!(a.line.is_empty(), "enter now cannot post it a second time");
        // other words in the box are left alone
        refuse_twitch(&mut a, &ntx, "again");
        a.line.replace_range(0, 0, "something new");
        press(&mut a, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(a.line.text(), "something new");
    }

    #[test]
    fn a_refused_solo_send_hands_its_words_back_to_an_empty_box() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "slow down text", 1);
        assert!(a.line.is_empty());
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert_eq!(a.line.text(), "slow down text");
        assert!(a.status.as_deref().unwrap().contains("slow mode"));
    }

    #[test]
    fn a_refusal_never_clobbers_what_you_typed_since() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "first", 1);
        a.line.replace_range(0, 0, "typing the next one");
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert_eq!(a.line.text(), "typing the next one");
    }

    #[test]
    fn a_refusal_on_another_tab_hands_nothing_back() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "first", 1);
        a.focus = 1;
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert!(a.line.is_empty());
    }

    #[test]
    fn a_line_that_went_to_two_feeds_is_not_handed_back_when_one_refuses() {
        let (mut a, _rx, _t, ntx) = merged();
        enter(&mut a, "to both", 1);
        refuse_twitch(&mut a, &ntx, "slow mode: wait 30s");
        assert!(a.line.is_empty(), "the kick leg went out: no second copy");
    }

    #[test]
    fn a_refusal_that_matches_no_stand_in_hands_nothing_back() {
        let (mut a, _rx, _t, ntx) = merged();
        press(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
        enter(&mut a, "mine", 1);
        refuse_twitch(&mut a, &ntx, "a");
        a.line.accept();
        refuse_twitch(&mut a, &ntx, "b");
        assert!(
            a.line.is_empty(),
            "already handed back once; nothing pending"
        );
    }

    #[test]
    fn a_heatsync_send_is_one_request_and_a_pending_stand_in_waits_for_the_platforms_echo() {
        let (mut a, _rx) = app();
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        a.hs = Some(client(&f));
        a.focus = 1;
        let rows = a.channels[1].messages.len();
        enter(&mut a, "via heatsync", 2);
        let note = a.hs_notes.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(note.sent);
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        // the line itself is the platform's echo; until it lands only a pending stand-in stands
        assert_eq!(a.channels[1].messages.len(), rows + 1);
        let row = a.channels[1].messages.back().unwrap();
        assert_eq!(row.text, "via heatsync");
        assert_eq!(row.extra.send, Some(heatsync_core::SendMark::Pending));
    }

    /// the heatsync answer for the kick leg of a send: the account is not linked there
    fn kick_unlinked(a: &mut App) {
        a.hs_tx
            .send(crate::hsauth::Note {
                platform: Platform::Kick,
                channel: "xqc".into(),
                text: "link your account on kick first".into(),
                sent: false,
                is_send: true,
                used: Vec::new(),
                logged_out: false,
                undo: None,
                link: true,
            })
            .unwrap();
        crate::feed::drain_hs(a);
    }

    fn refused_rows(a: &App) -> usize {
        a.channels[0]
            .messages
            .iter()
            .filter(|m| matches!(m.extra.send, Some(heatsync_core::SendMark::Refused(_))))
            .count()
    }

    #[test]
    fn a_leg_with_no_link_is_said_once_then_skipped_and_the_account_answering_brings_it_back() {
        let (mut a, rx, trx, _n) = merged();
        enter(&mut a, "one", 1);
        assert_eq!(chats(&rx).len(), 1, "kick is asked the first time");
        kick_unlinked(&mut a);
        assert_eq!(refused_rows(&a), 1, "the one line, with the link");
        for w in ["two", "three"] {
            enter(&mut a, w, 1);
            kick_unlinked(&mut a);
        }
        assert!(chats(&rx).is_empty(), "kick sits the next sends out");
        assert_eq!(trx.try_iter().count(), 3, "twitch posts every line");
        assert_eq!(refused_rows(&a), 1, "still the one line, no row per send");
        let tags: Vec<_> = legs_here(&a, &a.channels[0], None)
            .iter()
            .map(|l| l.0)
            .collect();
        assert_eq!(tags, vec![Platform::Twitch], "the tag stops naming kick");
        // the account answers: a login or a relink brings the leg back, no restart
        let (ntx, nrx) = channel();
        a.names_rx = nrx;
        ntx.send(vec![(Platform::Kick, "mellen".into())]).unwrap();
        crate::feed::drain_hs(&mut a);
        enter(&mut a, "back", 1);
        assert_eq!(chats(&rx).len(), 1, "kick is sent again");
    }

    #[test]
    fn a_real_refusal_keeps_its_row_every_time_and_no_link_means_no_skip() {
        let (mut a, _rx, _t, _n) = merged();
        for w in ["one", "two"] {
            enter(&mut a, w, 1);
            a.hs_tx
                .send(crate::hsauth::Note {
                    platform: Platform::Kick,
                    channel: "xqc".into(),
                    text: "slow mode: wait 30s".into(),
                    sent: false,
                    is_send: true,
                    used: Vec::new(),
                    logged_out: false,
                    undo: None,
                    link: false,
                })
                .unwrap();
            crate::feed::drain_hs(&mut a);
        }
        assert_eq!(refused_rows(&a), 2);
        assert!(a.unlinked.is_empty());
    }

    #[test]
    fn a_tab_with_no_other_feed_still_says_why_every_time() {
        let (mut a, _rx, _t, _n) = merged();
        press(&mut a, KeyCode::Char('t'), KeyModifiers::ALT); // kick alone
        for w in ["one", "two"] {
            enter(&mut a, w, 1);
            kick_unlinked(&mut a);
        }
        assert_eq!(
            refused_rows(&a),
            2,
            "nothing else carries the line: it is blocked, loudly"
        );
    }
}

#[cfg(test)]
#[path = "heldtests.rs"]
mod heldtests;
#[cfg(test)]
#[path = "mockofflinetests.rs"]
mod mockofflinetests;
#[cfg(test)]
#[path = "modcmdtests.rs"]
mod modcmdtests;
#[cfg(test)]
#[path = "sendfan_tests.rs"]
mod sendfan_tests;
