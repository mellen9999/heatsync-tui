//! the lists over the box: emotes, the live-channel picker, the tab-complete list.

use super::tabs::open_channel;
use crate::app::{App, Feed, InputMode};
use crate::picker;
use crossterm::event::KeyCode;
use heatsync_core::complete::Completion;
use heatsync_core::edit;
use heatsync_core::i18n::tr;
use heatsync_core::Platform;
use std::time::Instant;

/// `/emotes`: the list opens at once (loading) and fills when the fetch lands.
/// signed out, it says so instead of opening an empty box.
pub(super) fn open_emotes(app: &mut App) {
    let Some(c) = crate::inventory::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    app.status = None;
    app.mode = InputMode::Emotes;
    app.emote_list.start(move || c.emotes());
}

pub(super) fn emotes_key(app: &mut App, k: crossterm::event::KeyEvent) {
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
pub(super) fn open_picker(app: &mut App) {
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

pub(super) fn pick_key(app: &mut App, k: crossterm::event::KeyEvent) {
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
        picker::Action::Join(spec, also) => {
            app.picker = None;
            app.mode = InputMode::Normal;
            crate::openchan::open_row(app, &spec, &also);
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

/// tab with the list setting on: the emotes matching the word under the cursor open above the box.
/// false = no such word or nothing matches, and the tab completes the classic way.
pub(super) fn open_tab_list(app: &mut App) -> bool {
    if app.line.mode() != edit::Mode::Insert {
        return false;
    }
    let now = crate::clock::now_secs();
    let season = app.season();
    let text = app.line.text();
    // what heatsync's emote search has for the word (asked now, when it was never asked)
    let ask = crate::found::begin(app);
    app.tab_pick = crate::tablist::Pick::open(&text, app.line.cursor(), app.focus, |typed, ask| {
        app.emotes[app.focus].offer_ask(
            typed,
            Some((&app.usage, now)),
            &app.inventory,
            season,
            ask,
            Some(&app.found.season.vars),
        )
    });
    // the season's own pictures of the names it offers (holiday emotes first)
    let listed = app
        .tab_pick
        .as_ref()
        .map_or(Vec::new(), |p| p.emote_names().to_vec());
    crate::seasonask::ask(app, &listed);
    let Some(ask) = ask else {
        return app.tab_pick.is_some();
    };
    let have = app
        .tab_pick
        .as_ref()
        .map_or(Vec::new(), |p| p.emote_names().to_vec());
    let more = crate::found::names(app, &ask, &have);
    match &mut app.tab_pick {
        Some(p) => p.append(more),
        None => {
            let span = (ask.start, ask.len);
            app.tab_pick = crate::tablist::Pick::open_over(&text, app.focus, span, more);
        }
    }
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
pub(super) fn list_key(app: &mut App, code: KeyCode) -> bool {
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
                let alt = p.alt().cloned();
                let (lo, hi, name) = p.take();
                put_pick(app, lo, hi, &name);
                crate::found::stepped(app, &name, alt);
            }
            crate::found::end_walk(app);
        }
        KeyCode::Esc => {
            app.tab_pick = None;
            crate::found::end_walk(app);
        }
        _ => {
            app.tab_pick = None;
            crate::found::end_walk(app);
            return false;
        }
    }
    true
}

/// the command list follows the box: a `/word` at the start of the line opens it and narrows it as
/// the word grows (so does the `:word` emote list, two letters in); a space, a cursor out of the word, or no match closes it. `before` is the text
/// ahead of the key: a key that left the text alone (esc closed the list, an arrow) never reopens one.
pub(super) fn follow_cmd_list(app: &mut App, before: String) {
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
            crate::tablist::Pick::open_colon(&text, app.line.cursor(), app.focus, |typed, ask| {
                app.emotes[app.focus].offer_ask(
                    typed,
                    Some((&app.usage, now)),
                    &app.inventory,
                    season,
                    ask,
                    Some(&app.found.season.vars),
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
    for (i, name) in p.colon_names().iter().enumerate() {
        let Some(e) = p.alt_at(i).or_else(|| app.emotes[app.focus].get(name)) else {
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
pub(super) fn complete_step(app: &mut App, dir: i32) {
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
        let mut walk = Completion::build(
            &text,
            app.line.cursor(),
            |typed, ask| {
                app.emotes[app.focus].offer_ask(
                    typed,
                    Some((&app.usage, now)),
                    &app.inventory,
                    season,
                    ask,
                    Some(&app.found.season.vars),
                )
            },
            users.into_iter(),
        );
        let listed = walk.as_ref().map_or(Vec::new(), |c| c.items().to_vec());
        crate::seasonask::ask(app, &listed);
        // every other emote heatsync knows by that name goes after what is here. nothing here and no
        // answer yet: the press is made again when it lands
        if let Some(ask) = crate::found::begin(app) {
            let have = walk.as_ref().map_or(Vec::new(), |c| c.items().to_vec());
            let more = crate::found::names(app, &ask, &have);
            match &mut walk {
                Some(c) => c.append(more),
                None => walk = Completion::over(ask.start, ask.len, more),
            }
            if walk.is_none() {
                crate::found::wait(app, &ask, app.tab_list);
            }
        }
        app.completion = walk;
    }
    if let Some(c) = &mut app.completion {
        let (lo, hi, s) = c.advance(dir);
        let s = s.to_string();
        let alt = c.picked_alt().cloned();
        put_pick(app, lo, hi, &s);
        crate::found::stepped(app, &s, alt);
    }
}

/// the answer a tab press waited for is here: the press is made again (`list`: it was the list's).
pub(crate) fn tab_again(app: &mut App, list: bool) {
    if list && open_tab_list(app) {
        return;
    }
    complete_step(app, 1);
}

/// a pick goes in the box in place of `lo..hi` with one space after it and the cursor past that space, so the
/// next word is typed at once (the site, the extension and the desktop app do the same; a tabbed emote used to
/// end against the cursor). a space already there is kept, not doubled: tab walking on swaps the name and
/// leaves the space alone. a command's name brings its own space, and a link puts nothing in the box.
fn put_pick(app: &mut App, lo: usize, hi: usize, name: &str) {
    if name.is_empty() || name.ends_with(' ') {
        return app.line.replace_range(lo, hi, name);
    }
    let spaced = app.line.text().chars().nth(hi) == Some(' ');
    app.line
        .replace_range(lo, hi + usize::from(spaced), &format!("{name} "));
}
