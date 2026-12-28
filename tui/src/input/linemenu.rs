//! enter in the message cursor: the menu of the line under it, the terminal's twin of the other apps'
//! line menu. it lists what can be done to that line, each row with the key that does it in the cursor
//! and its words in the shared action colour (core `menuact`). j k move, enter picks, a row's key picks it
//! too, esc closes. a pick runs that key, so a row and its key can never do two different things.

use super::cursor::cursor_line;
use super::modrun::row_room;
use crate::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::chain::{self, Found};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::menuact::{line_rows, Line};
use heatsync_core::{Platform, TabKind, TagKind};

/// each row's key in the cursor and its words, by action id.
fn row(id: &str) -> Option<(char, &'static str)> {
    Some(match id {
        "card" => ('c', "draw.h_card"),
        "reply" => ('r', "draw.h_reply"),
        "thread" => ('t', "draw.h_thread"),
        "copy_name" => ('Y', "draw.h_copy_name"),
        "copy_message" => ('y', "menu.copy_message"),
        "copy_to_input" => ('i', "menu.copy_to_input"),
        "copy_link" => ('L', "draw.h_copy_link"),
        "copy_thread" => ('C', "menu.copy_thread"),
        "open" => ('o', "menu.links"),
        "emote_menu" => ('e', "draw.h_emote"),
        "mute" => ('m', "draw.h_mute"),
        "block" => ('B', "draw.h_block"),
        "whisper" => ('w', "draw.h_whisper"),
        "dm" => ('W', "draw.h_dm"),
        "mention" => ('@', "draw.h_mention"),
        "follow" => ('f', "menu.follow"),
        "paint_hide" => ('p', "menu.hide_paint"),
        "paint_show" => ('p', "menu.show_paint"),
        "block_emote" => ('b', "draw.h_block_emote"),
        "upvote" => ('+', "menu.upvote"),
        "bookmark" => ('s', "menu.save"),
        "remove_bookmark" => ('S', "menu.unsave"),
        "react" => ('R', "menu.react"),
        "quote" => ('Q', "menu.quote"),
        "report" => ('!', "draw.h_report"),
        "tags" => ('#', "menu.tags"),
        "delete_message" => ('d', "draw.h_delete"),
        "edit" => ('E', "menu.edit"),
        "delete" => ('d', "draw.h_delete"),
        "timeout" => ('T', "draw.h_timeout"),
        "ban" => ('X', "draw.h_ban"),
        "pin" => ('P', "draw.h_pin"),
        _ => return None,
    })
}

/// what the line under the cursor allows.
fn line_of(app: &App) -> Option<Line> {
    let ch = app.channels.get(app.focus)?;
    let m = cursor_line(app)?;
    let said = m.note.is_none() && !m.user.is_empty();
    let person = said && super::lineact::of_cursor(app).is_some();
    let group = m.tags.iter().any(|t| t.kind == TagKind::Group);
    let id = m.id.clone().unwrap_or_default();
    let emotes = app.emotes.get(app.focus).is_some_and(|set| {
        heatsync_core::emote::emotes_in(&m.text, set, m.refs())
            .iter()
            .any(|e| e.provider != "cheer")
    });
    let own_post = said
        && ch.kind == TabKind::Feed
        && heatsync_core::feedact::post_id(&id)
        && crate::ownact::is_mine(app, m);
    let paint = m.uid.as_deref().and_then(|u| {
        if crate::paintoff::is_hidden(app, Some(u)) {
            return Some(true);
        }
        app.paints
            .look_for(Some(u), &m.user, m.color.is_some())
            .is_some_and(|l| l.paint.is_some())
            .then_some(false)
    });
    let own = m.extra.mine || own_post;
    let room = row_room(ch, m);
    let id_here = !id.is_empty();
    // the room's own streamer: twitch refuses a delete, timeout or ban of them, kick a timeout or ban
    let streamer = room
        .as_ref()
        .is_some_and(|(p, r)| is_streamer(*p, r, &m.user));
    // a login that can moderate on this platform: heatsync's, or the one made here (`login twitch|kick`); a room
    // twitch said we do not moderate is out (modwatch), one it has not been asked about is not
    let moderator = |p: Platform| {
        app.hs.is_some() || (p != Platform::Youtube && crate::devmod::source_for(app, p).is_some())
    };
    let refused = room
        .as_ref()
        .is_some_and(|(p, r)| *p == Platform::Twitch && crate::modwatch::known_not_mod(app, r));
    let in_room = ch.kind == TabKind::Channel && said;
    Some(Line {
        person,
        reply: said
            && if group {
                super::group_prefill(m).is_some()
            } else {
                !id.is_empty() || crate::talk::reply_prefill(m).is_some()
            },
        thread: !id.is_empty() && matches!(chain::open(&ch.messages, &id), Found::Root(_)),
        log_link: crate::copyto::line_link(app).is_some(),
        links: !heatsync_core::links::find(&m.text).is_empty(),
        emotes,
        // twitch whispers go through a heatsync login or the one made here, never with neither
        whisper: m.platform == Platform::Twitch
            && (crate::devwhispers::account(app) || crate::devwhispers::device(app)),
        dm: crate::talk::client(app).is_some() && m.platform != Platform::Youtube,
        paint: paint.filter(|_| said),
        post: said && ch.kind == TabKind::Feed && heatsync_core::feedact::post_id(&id),
        moderate: in_room && !own && !refused && moderator(m.platform),
        pin: in_room
            && crate::talk::client(app).is_some()
            && room.as_ref().is_some_and(|(p, _)| crate::pin::pinnable(*p))
            && !refused,
        own,
        login: app.hs.is_some(),
        id: id_here,
        no_delete: streamer && m.platform == Platform::Twitch,
        no_hit: streamer,
        edit: own_post,
        delete: own_post || (ch.kind == TabKind::Whispers && crate::ownact::is_my_dm(app, m)),
    })
}

/// is `user` the streamer of `room`: twitch names the room by the login, kick folds a name into its slug
/// (lowercase, `_` as `-`). youtube names no streamer by login.
fn is_streamer(platform: Platform, room: &str, user: &str) -> bool {
    let fold = |s: &str| {
        s.trim()
            .trim_start_matches('@')
            .to_lowercase()
            .replace('_', "-")
    };
    match platform {
        Platform::Twitch => user.eq_ignore_ascii_case(room),
        Platform::Kick => !user.is_empty() && fold(user) == fold(room),
        Platform::Youtube => false,
    }
}

/// enter on a line that is not a folded run: its menu opens over the box.
pub(super) fn open(app: &mut App) {
    let Some(line) = line_of(app) else {
        return;
    };
    let name = cursor_line(app).map(|m| m.user.clone()).unwrap_or_default();
    let rows = line_rows(&line)
        .into_iter()
        .filter_map(|id| {
            let (k, words) = row(id)?;
            let words = if words.contains("paint") {
                trf(words, &[("name", &name)])
            } else if id == "quote" && !line.post {
                tr("menu.quote_to_feed").to_string()
            } else {
                tr(words).to_string()
            };
            Some((k, words, id))
        })
        .collect();
    app.tab_pick = crate::tablist::Pick::open_menu(rows, app.focus);
    app.status = None;
}

/// is the menu up?
pub(super) fn is_up(app: &App) -> bool {
    app.tab_pick.as_ref().is_some_and(|p| p.is_menu())
}

/// a key while the menu is up: it takes every key. the answer is the cursor key the pick stands for.
pub(super) fn key(app: &mut App, k: KeyEvent) -> Option<KeyEvent> {
    let p = app.tab_pick.as_mut()?;
    if k.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    let pick = match k.code {
        KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => {
            p.step(1);
            return None;
        }
        KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
            p.step(-1);
            return None;
        }
        KeyCode::Enter => p.menu_key(None),
        KeyCode::Char(c) => match p.menu_key(Some(c)) {
            Some(c) => Some(c),
            None if c == 'q' => None,
            // not a row of this menu: it stays up
            None => return None,
        },
        KeyCode::Esc => None,
        _ => return None,
    };
    app.tab_pick = None;
    pick.map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}
