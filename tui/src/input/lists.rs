//! the lists over the box: emotes, the live-channel picker, the tab-complete list.

use super::tabs::open_channel;
use crate::app::{App, Feed, InputMode};
use crate::picker;
use crossterm::event::KeyCode;
use heatsync_core::complete::Completion;
use heatsync_core::edit;
use heatsync_core::Platform;
use std::time::Instant;

/// who spoke within this many seconds leads the emotes' people.
const LATELY_SECS: u64 = 10 * 60;
/// the most distinct names one tab press gathers (the extension keeps 2000).
const SEEN_MAX: usize = 2000;

/// `/emotes`: the emotes you can use here, from what the app already holds (no login needed).
pub(super) fn open_emotes(app: &mut App) {
    app.status = None;
    app.mode = InputMode::Emotes;
    let (sections, pinned) = emote_shelves(app);
    app.emote_list.open = Some(crate::emotelist::EmoteList::new(
        sections,
        pinned,
        app.show.here,
    ));
}

/// the list's sections for the focused tab, and the keys of what is pinned.
fn emote_shelves(
    app: &App,
) -> (
    Vec<heatsync_core::emote::Section>,
    std::collections::HashSet<String>,
) {
    let favorites = crate::shelf::favorites(app);
    let set = app.set_here();
    let sections = set.browse(
        &app.inventory,
        &favorites,
        app.shelf.recents.keys(),
        Some((&app.usage, crate::clock::now_secs())),
        app.season(),
        app.show.here,
    );
    let pinned = favorites.iter().map(heatsync_core::law::key_of).collect();
    (sections, pinned)
}

pub(super) fn emotes_key(app: &mut App, k: crossterm::event::KeyEvent) {
    use crate::emotelist::Action;
    let half = (app.view_h.get() as usize / 2).max(1);
    let Some(l) = &mut app.emote_list.open else {
        app.mode = InputMode::Normal;
        return;
    };
    match l.key(k, half) {
        Action::None => {}
        Action::Close => {
            app.emote_list.open = None;
            app.mode = InputMode::Normal;
        }
        Action::Put(e) => {
            app.emote_list.open = None;
            app.mode = InputMode::Insert;
            put_emote(app, e);
        }
        Action::Here => {
            app.show.here = !app.show.here;
            let word = if app.show.here { "on" } else { "off" };
            crate::acctwrite::push(app, "picker_here", word);
            app.status = Some(
                heatsync_core::i18n::tr(if app.show.here {
                    "emotes.here_on"
                } else {
                    "emotes.here_off"
                })
                .into(),
            );
            crate::save_state(app);
            let (sections, pinned) = emote_shelves(app);
            let here = app.show.here;
            if let Some(l) = &mut app.emote_list.open {
                l.replace(sections, pinned, here);
            }
        }
        Action::Pin(e) => {
            let words = match crate::shelf::toggle(app, &e) {
                crate::shelf::Pinned::Added => "emotes.pinned",
                crate::shelf::Pinned::Removed => "emotes.unpinned",
            };
            app.status = Some(heatsync_core::i18n::trf(words, &[("name", &e.name)]));
            let (sections, pinned) = emote_shelves(app);
            let here = app.show.here;
            if let Some(l) = &mut app.emote_list.open {
                l.replace(sections, pinned, here);
            }
        }
    }
}

/// enter on an emote of the list: its name goes in the box, and the picture with it when typing the name
/// here would not send it (a favorite from another room, a search answer): it is this draft's pick, like a
/// find a tab step took.
fn put_emote(app: &mut App, e: heatsync_core::emote::Emote) {
    use heatsync_core::law::key_of;
    let held = app
        .emotes
        .get(app.focus)
        .and_then(|s| s.get(&e.name))
        .is_some_and(|h| key_of(h) == key_of(&e))
        || app.inventory.iter().any(|h| key_of(h) == key_of(&e));
    let name = e.name.clone();
    if !held {
        app.picks.put(e);
    }
    let at = app.line.cursor();
    put_pick(app, at, at, &name);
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
    // what "your channels" held last time: a name the server cannot check keeps its place
    let before = app
        .pick_cache
        .any()
        .map(picker::Fetched::mine)
        .unwrap_or_default();
    let tx = app.pick_tx.clone();
    let hs = app.hs.clone();
    let heat = app.live_heat;
    std::thread::spawn(move || {
        let _ = tx.send(picker::fetch(&mine, &before, hs.as_ref(), heat));
    });
}

pub(crate) fn drain_picker(app: &mut App) {
    while let Ok(f) = app.pick_rx.try_recv() {
        if f.ask == picker::Ask::Live {
            app.pick_inflight = false;
            // a failed fetch must not pin an empty list for 30s.
            if f.error.is_none() {
                app.pick_cache = picker::Cache(Some((Instant::now(), f.clone())));
            }
        }
        // a picker takes only the answer to its own question
        if let Some(p) = app.picker.as_mut().filter(|p| p.ask == f.ask) {
            p.set(f);
        }
    }
}

pub(super) fn pick_key(app: &mut App, k: crossterm::event::KeyEvent) {
    let half = (app.view_h.get() as usize / 2).max(1);
    let Some(p) = &mut app.picker else {
        app.mode = InputMode::Normal;
        return;
    };
    match p.key(k, half) {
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
        picker::Action::Category(slug) => crate::livecat::open(app, picker::Ask::In(slug)),
        picker::Action::Profile(user) => {
            app.picker = None;
            app.mode = InputMode::Normal;
            crate::input::open_link(app, &crate::copyto::profile_page(&user));
        }
        picker::Action::Gif(url) => {
            app.picker = None;
            crate::gifpick::put(app, &url);
        }
        picker::Action::OpenFollows(rows) => {
            app.picker = None;
            app.mode = InputMode::Normal;
            crate::openchan::open_follows(app, &rows);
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
    // the pins lead their tier, as on the site (and as the picker lists them)
    let pins = crate::shelf::favorites(app);
    app.tab_pick = crate::tablist::Pick::open(&text, app.line.cursor(), app.focus, |typed, ask| {
        app.line_set().offer_pinned(
            typed,
            Some((&app.usage, now)),
            app.offered(),
            season,
            ask,
            Some(&app.found.season.vars),
            &pins,
        )
    });
    if let Some(p) = app.tab_pick.take() {
        request_list_pics(app, &p);
        app.tab_pick = Some(p);
    }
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
    // tab on the one command left picks it: there is nowhere else for tab to go; on the `:` list
    // (it follows the box, no tab opened it) tab takes the highlighted row, as enter does
    let code = match code {
        KeyCode::Tab if p.single() && p.is_cmds() || p.is_colon() => KeyCode::Enter,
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
    let order = app.colon_order;
    let pins = crate::shelf::favorites(app);
    let found =
        crate::tablist::Pick::open_cmds(&text, app.line.cursor(), app.focus).or_else(|| {
            crate::tablist::Pick::open_colon(
                &text,
                app.line.cursor(),
                app.focus,
                order,
                |typed, ask| {
                    app.line_set().offer_pinned(
                        typed,
                        Some((&app.usage, now)),
                        app.offered(),
                        season,
                        ask,
                        Some(&app.found.season.vars),
                        &pins,
                    )
                },
            )
        });
    // the `:` list's finds that heatsync's emote search holds for its word already join its end now; the others
    // join when they land (found::pump). only a list that is made anew takes them: one that stands is as it was
    let found = if text != before || !open {
        colon_finds(app, &text, found)
    } else {
        found
    };
    match found {
        Some(p) if text != before || !open => {
            request_list_pics(app, &p);
            app.tab_pick = Some(p)
        }
        Some(_) => {}
        None if open => app.tab_pick = None,
        None => {}
    }
}

/// the `:word` list with what heatsync's emote search holds for the word joined at its end, each find wearing its
/// own picture. nothing is asked here (never on the key's path): a rest in typing asks (`found::warm_tick`) and the
/// answer joins when it lands. with no row here and none held, no list: the answer opens it.
fn colon_finds(
    app: &mut App,
    text: &str,
    pick: Option<crate::tablist::Pick>,
) -> Option<crate::tablist::Pick> {
    if pick.as_ref().is_some_and(|p| p.is_cmds()) {
        return pick;
    }
    let Some(ask) = crate::found::peek(app) else {
        return pick;
    };
    let have = pick
        .as_ref()
        .map_or(Vec::new(), |p| p.emote_names().to_vec());
    let more = crate::found::finds_for(app, &ask, &have);
    match pick {
        Some(mut p) => {
            p.append_finds(more);
            Some(p)
        }
        None => crate::tablist::Pick::open_colon_finds(text, app.focus, (ask.start, ask.len), more),
    }
}

/// ask the image loader for the pictures a fresh emote list wears (the `:` list and the tab list) (a picture in a row is one badge-sized image).
pub(crate) fn request_list_pics(app: &mut App, p: &crate::tablist::Pick) {
    for (i, name) in p.pic_names().iter().enumerate() {
        let Some(e) = p.alt_at(i).or_else(|| app.line_set().get(name)) else {
            continue;
        };
        let key = crate::emote::render::badge_key(&e.url);
        crate::backends::request(&mut app.store, &app.fb, &key);
    }
}

/// the walk a tab press on the word under the caret would open over what is here (the room's emotes, yours,
/// the globals, the people): the one place the order is made.
pub(crate) fn local_walk(app: &App) -> Option<Completion> {
    let ch = app.channels.get(app.focus)?;
    let now = crate::clock::now_secs();
    let (users, older) = chatters(ch, now);
    let text = app.line.text();
    let season = app.season();
    let pins = crate::shelf::favorites(app);
    Completion::build_with(
        &text,
        app.line.cursor(),
        app.colon_order,
        |typed, ask| {
            app.line_set().offer_pinned(
                typed,
                Some((&app.usage, now)),
                app.offered(),
                season,
                ask,
                Some(&app.found.season.vars),
                &pins,
            )
        },
        users.into_iter(),
        older.into_iter(),
    )
}

/// who spoke in the tab (every leg of a merged one: the one ring holds them all), newest first, each name once:
/// the ones who spoke in the last ten minutes, and everyone older the ring still holds, up to `SEEN_MAX`. read
/// at a tab press only, never as lines land. a line with no time known counts as lately said, as everywhere
/// else (`moderation`'s stale check).
fn chatters(ch: &heatsync_core::Channel, now: u64) -> (Vec<&str>, Vec<&str>) {
    let floor = now.saturating_sub(LATELY_SECS);
    let mut seen = std::collections::HashSet::new();
    let (mut lately, mut older) = (Vec::new(), Vec::new());
    for m in ch.messages.iter().rev() {
        // actorless event lines (live/offline/raid) have no user to offer.
        if m.user.is_empty() || !seen.insert(m.user.to_ascii_lowercase()) {
            continue;
        }
        let at = if m.extra.said_ms > 0 {
            m.extra.said_ms / 1000
        } else {
            m.extra.ts
        };
        if at == 0 || at >= floor {
            lately.push(m.user.as_str());
        } else {
            older.push(m.user.as_str());
        }
        if seen.len() >= SEEN_MAX {
            break;
        }
    }
    (lately, older)
}

/// one tab press: start or continue a completion walk over the focused
/// channel's emote names and recent chatters. `dir` is 1 (tab) or -1 (s-tab).
pub(super) fn complete_step(app: &mut App, dir: i32) {
    // completion is a typing gesture — vi-normal keeps tab inert.
    if app.line.mode() != edit::Mode::Insert {
        return;
    }
    if app.completion.is_none() {
        if app.channels.get(app.focus).is_none() {
            return;
        }
        let mut walk = local_walk(app);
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
