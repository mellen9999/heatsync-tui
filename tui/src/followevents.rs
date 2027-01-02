//! `f` on the `s` screen: which followed channels show their event lines (went live, switched game, went
//! offline), and for which games a "switched" line shows. the account holds both
//! (`followEventChannels`, `followEventGames`, the site's names and defaults: `heatsync_core::followevents`)
//! and heatsync's server applies them before a followed channel's line is sent. a joined room's own frame never
//! passes that filter, so the list is also read at start, on a reconnect and when another device saves it
//! (`eventhide::hides` is the one gate every yellow line asks). this screen edits them, one change at a time,
//! through the same write the settings screen uses (`acctwrite`).
//! with no login there is nothing to edit (a channel hidden with `h` on its row is kept on this machine).
//!
//! channels: j/k move, space or enter shows or hides one, `a` shows every one in view and `n` hides them (a
//! search `/` narrows what they act on, nothing typed is everything), tab goes to the games. games: `a` types a
//! name to add, `d` takes the one under the cursor out, `c` clears the list (empty is every game). esc or q leave.

use crate::app::{App, InputMode};
use crate::palette;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::followevents::{self as fe, Channels, Row};
use heatsync_core::i18n::{tr, trf};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

/// what one read of the account brings.
pub(crate) struct Loaded {
    pub(crate) follows: Vec<Row>,
    pub(crate) channels: Channels,
    pub(crate) games: Vec<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Pane {
    #[default]
    Channels,
    Games,
}

#[derive(Default)]
enum Load {
    #[default]
    Idle,
    Reading,
    Failed(String),
    Ready,
}

#[derive(Default)]
pub(crate) struct State {
    load: Load,
    follows: Vec<Row>,
    channels: Channels,
    games: Vec<String>,
    pane: Pane,
    cursor: usize,
    gcursor: usize,
    query: String,
    /// typing the search after `/`.
    typing: bool,
    /// typing a game's name after `a` in the games pane.
    adding: Option<String>,
    top: std::cell::Cell<usize>,
}

impl State {
    /// the rows the search leaves, every follow plus every listed stranger.
    fn view(&self) -> Vec<Row> {
        fe::filter(&fe::rows(&self.follows, &self.channels.list), &self.query)
    }
}

/// `f` on the settings screen: read the account's lists and its follows, then edit them here.
pub(crate) fn open(app: &mut App) {
    let Some(c) = crate::talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    app.fev = State {
        load: Load::Reading,
        ..State::default()
    };
    app.mode = InputMode::FollowEvents;
    app.status = None;
    crate::talk::spawn(app, c, |c| {
        crate::social::Msg::FollowEvents(c.follow_event_state())
    });
}

/// the account answered.
pub(crate) fn loaded(app: &mut App, got: Result<Loaded, String>) {
    match got {
        Ok(l) => {
            let st = &mut app.fev;
            st.follows = l.follows;
            st.channels = l.channels;
            app.special.account_hidden = st.channels.clone();
            st.games = l.games;
            st.load = Load::Ready;
        }
        Err(why) => app.fev.load = Load::Failed(why),
    }
}

pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if app.fev.typing {
        let st = &mut app.fev;
        match k.code {
            KeyCode::Esc => {
                st.typing = false;
                st.query.clear();
            }
            KeyCode::Enter => st.typing = false,
            KeyCode::Backspace => {
                st.query.pop();
            }
            KeyCode::Char('u') if ctrl => st.query.clear(),
            KeyCode::Char(c) if !ctrl => st.query.push(c),
            _ => {}
        }
        st.cursor = 0;
        return;
    }
    if let Some(text) = app.fev.adding.as_mut() {
        match k.code {
            KeyCode::Esc => app.fev.adding = None,
            KeyCode::Enter => add_game(app),
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char('u') if ctrl => text.clear(),
            KeyCode::Char(c) if !ctrl => text.push(c),
            _ => {}
        }
        return;
    }
    if ctrl {
        return;
    }
    match k.code {
        KeyCode::Esc if !app.fev.query.is_empty() => {
            app.fev.query.clear();
            app.fev.cursor = 0;
        }
        KeyCode::Esc | KeyCode::Char('q') => {
            app.mode = InputMode::Settings;
            app.status = None;
        }
        _ if !matches!(app.fev.load, Load::Ready) => {}
        KeyCode::Tab | KeyCode::BackTab => {
            app.fev.pane = match app.fev.pane {
                Pane::Channels => Pane::Games,
                Pane::Games => Pane::Channels,
            }
        }
        _ if app.fev.pane == Pane::Channels => channel_key(app, k.code),
        _ => game_key(app, k.code),
    }
}

fn channel_key(app: &mut App, code: KeyCode) {
    let rows = app.fev.view();
    let last = rows.len().saturating_sub(1);
    let st = &mut app.fev;
    match code {
        KeyCode::Char('j') | KeyCode::Down => st.cursor = (st.cursor + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => st.cursor = st.cursor.saturating_sub(1),
        KeyCode::Char('g') | KeyCode::Home => st.cursor = 0,
        KeyCode::Char('G') | KeyCode::End => st.cursor = last,
        KeyCode::Char('/') => st.typing = true,
        KeyCode::Char(' ') | KeyCode::Enter => {
            if let Some(r) = rows.get(st.cursor) {
                let shown = !st.channels.shown(&r.key);
                set_channels(app, &[r.key.as_str()], shown, false);
            }
        }
        KeyCode::Char(c @ ('a' | 'n')) => {
            let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
            let everything = st.query.trim().is_empty();
            set_channels(app, &keys, c == 'a', everything);
        }
        _ => {}
    }
}

fn set_channels(app: &mut App, keys: &[&str], shown: bool, everything: bool) {
    let Some(next) = app.fev.channels.set(keys, shown, everything) else {
        app.status = Some(tr("followev.full").into());
        return;
    };
    if next == app.fev.channels {
        return;
    }
    app.fev.channels = next;
    // the lines of a channel just hidden stop at once; the account's copy comes back over the socket
    app.special.account_hidden = app.fev.channels.clone();
    save(app, fe::CHANNELS_KEY, app.fev.channels.value());
}

fn game_key(app: &mut App, code: KeyCode) {
    let st = &mut app.fev;
    let last = st.games.len().saturating_sub(1);
    match code {
        KeyCode::Char('j') | KeyCode::Down => st.gcursor = (st.gcursor + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => st.gcursor = st.gcursor.saturating_sub(1),
        KeyCode::Char('a') => st.adding = Some(String::new()),
        KeyCode::Char('d') | KeyCode::Char('x') => {
            if let Some(g) = st.games.get(st.gcursor).cloned() {
                st.games = fe::without_game(&st.games, &g);
                st.gcursor = st.gcursor.min(st.games.len().saturating_sub(1));
                save_games(app);
            }
        }
        KeyCode::Char('c') if !st.games.is_empty() => {
            st.games.clear();
            st.gcursor = 0;
            save_games(app);
        }
        _ => {}
    }
}

fn add_game(app: &mut App) {
    let typed = app.fev.adding.take().unwrap_or_default();
    if typed.trim().is_empty() {
        return;
    }
    match fe::with_game(&app.fev.games, &typed) {
        Some(g) if g != app.fev.games => {
            app.fev.gcursor = g
                .iter()
                .position(|x| fe::game_key(x) == fe::game_key(&typed))
                .unwrap_or(0);
            app.fev.games = g;
            save_games(app);
        }
        Some(_) => {}
        None => app.status = Some(tr("followev.full").into()),
    }
}

fn save_games(app: &mut App) {
    save(app, fe::GAMES_KEY, serde_json::json!(app.fev.games));
}

/// the one list the account holds, sent as it now reads. the write goes out in order with every other
/// (`acctwrite`), and one the account refuses is said in words that do not promise a copy on this machine.
fn save(app: &App, key: &str, value: serde_json::Value) {
    if let Some(c) = crate::talk::client(app) {
        crate::acctwrite::send_said(app, c, key, value, "followev.not_saved");
    }
}

fn pad(s: &str, w: usize) -> String {
    format!("{s}{}", " ".repeat(w.saturating_sub(s.width())))
}

/// the whole screen, `w` x `h`.
pub(crate) fn lines(app: &App, w: u16, h: u16) -> Vec<Line<'static>> {
    let (w, h) = (w as usize, h as usize);
    let st = &app.fev;
    let mut head = vec![Span::styled(
        format!(" {} ", tr("followev.title")),
        palette::TAG,
    )];
    if st.typing || !st.query.is_empty() {
        head.push(Span::styled(format!(" /{}", st.query), palette::TEXT));
        if st.typing {
            head.push(Span::styled("\u{2588}", palette::TEXT));
        }
    }
    let mut out = vec![Line::from(head)];
    match &st.load {
        Load::Idle | Load::Reading => {
            out.push(dim(tr("input.status_working")));
            return out;
        }
        Load::Failed(why) => {
            out.push(Line::from(Span::styled(
                format!(" {}", trf("followev.failed", &[("why", why)])),
                palette::WARN,
            )));
            return out;
        }
        Load::Ready => {}
    }
    let (body, cursor, sub): (Vec<(bool, String)>, usize, String) = match st.pane {
        Pane::Channels => {
            let rows = st.view();
            let shown = rows.iter().filter(|r| st.channels.shown(&r.key)).count();
            let sub = trf(
                "followev.channels_head",
                &[
                    ("shown", &shown.to_string()),
                    ("n", &rows.len().to_string()),
                ],
            );
            let name_w = rows.iter().map(|r| r.label.width()).max().unwrap_or(0);
            let body = rows
                .iter()
                .map(|r| {
                    let on = st.channels.shown(&r.key);
                    let mark = if on { "[x]" } else { "[ ]" };
                    let key = if r.key == r.label { "" } else { r.key.as_str() };
                    (on, format!(" {mark} {} {key}", pad(&r.label, name_w)))
                })
                .collect();
            (body, st.cursor, sub)
        }
        Pane::Games => {
            let sub = trf("followev.games_head", &[("n", &st.games.len().to_string())]);
            let mut body: Vec<(bool, String)> =
                st.games.iter().map(|g| (true, format!(" {g}"))).collect();
            if let Some(t) = &st.adding {
                body.push((true, format!(" {} {t}\u{2588}", tr("draw.h_add"))));
            }
            (body, st.gcursor, sub)
        }
    };
    out.push(dim(&sub));
    let fine = 1;
    let room = h.saturating_sub(out.len() + fine).max(1);
    let cursor = cursor.min(body.len().saturating_sub(1));
    let top = if st.pane == Pane::Channels {
        let mut top = st.top.get().min(body.len().saturating_sub(room));
        if cursor < top {
            top = cursor;
        } else if cursor >= top + room {
            top = cursor + 1 - room;
        }
        st.top.set(top);
        top
    } else {
        (cursor + 1).saturating_sub(room)
    };
    if body.is_empty() {
        out.push(dim(&format!(
            " {}",
            tr(if st.pane == Pane::Channels {
                "followev.no_follows"
            } else {
                "followev.any_game"
            })
        )));
    }
    for (i, (on, text)) in body.iter().enumerate().skip(top).take(room) {
        let text = crate::picker::clip(text, w);
        let style = if i == cursor {
            palette::SEL
        } else if *on {
            palette::TEXT
        } else {
            palette::DIM
        };
        let line = if i == cursor { pad(&text, w) } else { text };
        out.push(Line::from(Span::styled(line, style)));
    }
    while out.len() < h.saturating_sub(fine) {
        out.push(Line::raw(""));
    }
    if st.pane == Pane::Channels {
        let key = if st.channels.only {
            "followev.new_hide"
        } else {
            "followev.new_show"
        };
        out.push(dim(&format!(" {}", tr(key))));
    }
    out.truncate(h);
    out
}

fn dim(s: &str) -> Line<'static> {
    let s = if s.starts_with(' ') {
        s.to_string()
    } else {
        format!(" {s}")
    };
    Line::from(Span::styled(s, palette::DIM))
}

/// the footer's keys for the pane in front.
pub(crate) fn hints(app: &App) -> Vec<(&'static str, &'static str)> {
    if app.fev.typing {
        return vec![("enter", "draw.h_filter"), ("esc", "draw.h_back")];
    }
    if app.fev.adding.is_some() {
        return vec![("enter", "draw.h_add"), ("esc", "draw.h_back")];
    }
    match app.fev.pane {
        Pane::Channels => vec![
            ("jk", "draw.h_move"),
            ("space", "draw.h_change"),
            ("a", "draw.h_all"),
            ("n", "draw.h_none"),
            ("/", "draw.h_filter"),
            ("tab", "draw.h_games"),
            ("esc", "draw.h_back"),
        ],
        Pane::Games => vec![
            ("jk", "draw.h_move"),
            ("a", "draw.h_add"),
            ("d", "draw.h_remove"),
            ("c", "draw.h_clear"),
            ("tab", "draw.h_chan"),
            ("esc", "draw.h_back"),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Feed;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::{json, Value};
    use std::sync::mpsc::channel;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn follows() -> Value {
        json!({"following": [
            {"id": "1", "username": "x", "display_name": "X_7", "twitch_username": "x_7", "kick_username": null},
            {"id": "2", "username": "a", "display_name": "Amy", "twitch_username": "amy", "kick_username": null},
            {"id": "3", "username": "f", "display_name": "F_one1", "twitch_username": "f_one1", "kick_username": null}
        ]})
    }

    fn ok(v: Value) -> Result<(u16, Value), String> {
        Ok((200, v))
    }

    fn settings(channels: Value, games: Value) -> Result<(u16, Value), String> {
        ok(json!({"settings": {"followEventChannels": channels, "followEventGames": games}}))
    }

    /// a live app, the checklist open and read, with `writes` more answers for what the keys send.
    fn open_with(channels: Value, games: Value, writes: usize, refuse: bool) -> (App, Arc<Fake>) {
        let mut replies = vec![ok(follows()), settings(channels, games)];
        for _ in 0..writes {
            replies.push(if refuse {
                Ok((
                    429,
                    json!({"error": "slow down", "error_code": "rate_limited"}),
                ))
            } else {
                ok(json!({"ok": true}))
            });
        }
        let f = Fake::new(replies);
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(&f));
        open(&mut a);
        wait(&mut a, &f, 2);
        (a, f)
    }

    /// wait until `calls` requests have gone out and the answers are taken in.
    fn wait(a: &mut App, f: &Arc<Fake>, calls: usize) {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            crate::talk::drain(a);
            crate::mutesync::drain(a);
            if f.seen.lock().unwrap().len() >= calls {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(40));
        crate::talk::drain(a);
        crate::mutesync::drain(a);
    }

    fn press(a: &mut App, c: KeyCode) {
        crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
    }

    fn typed(a: &mut App, s: &str) {
        for c in s.chars() {
            press(a, KeyCode::Char(c));
        }
    }

    /// what the keys put on the account since the two reads: (key, value).
    fn writes(f: &Arc<Fake>) -> Vec<(String, Value)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .skip(2)
            .filter(|s| s.0 == "PUT" && s.1.ends_with("/api/cli/settings"))
            .filter_map(|s| {
                let p = s.3.as_ref()?.get("patches")?.as_object()?.clone();
                p.into_iter().next()
            })
            .collect()
    }

    fn all() -> Value {
        json!({"mode": "all", "list": []})
    }

    #[test]
    fn it_reads_the_follows_and_the_accounts_two_lists_through_the_cli_routes() {
        let (a, f) = open_with(
            json!({"mode": "all", "list": ["amy"]}),
            json!(["Just Chatting"]),
            0,
            false,
        );
        assert_eq!(a.mode, InputMode::FollowEvents);
        let urls: Vec<String> = f.seen.lock().unwrap().iter().map(|s| s.1.clone()).collect();
        assert_eq!(
            urls,
            [
                "https://h.test/api/cli/following",
                "https://h.test/api/cli/settings"
            ]
        );
        assert_eq!(a.fev.view().len(), 3);
        assert!(!a.fev.channels.shown("amy") && a.fev.channels.shown("x_7"));
        assert_eq!(a.fev.games, ["Just Chatting"]);
        let text: String = lines(&a, 100, 20)
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains("[ ] Amy") && text.contains("[x] X_7"),
            "{text}"
        );
    }

    // the switch is the account's own list: hiding a channel writes it into `followEventChannels` as the
    // site's editor would, and the server (which applies that list before it sends a line) reads it back
    #[test]
    fn space_hides_and_shows_a_channel_by_writing_the_accounts_list() {
        let (mut a, f) = open_with(all(), json!([]), 2, false);
        // rows by name: amy, f_one1, x_7
        press(&mut a, KeyCode::Char('j'));
        press(&mut a, KeyCode::Char(' '));
        wait(&mut a, &f, 3);
        assert_eq!(
            writes(&f),
            [(
                "followEventChannels".to_string(),
                json!({"mode": "all", "list": ["f_one1"]})
            )]
        );
        assert!(!a.fev.channels.shown("f_one1"));
        press(&mut a, KeyCode::Char(' '));
        wait(&mut a, &f, 4);
        assert_eq!(writes(&f)[1].1, all(), "shown again leaves the list");
    }

    #[test]
    fn a_and_n_act_on_every_channel_or_only_those_a_search_leaves() {
        let (mut a, f) = open_with(all(), json!([]), 3, false);
        press(&mut a, KeyCode::Char('n'));
        wait(&mut a, &f, 3);
        assert_eq!(
            writes(&f)[0].1,
            json!({"mode": "only", "list": []}),
            "hide all"
        );
        press(&mut a, KeyCode::Char('a'));
        wait(&mut a, &f, 4);
        assert_eq!(writes(&f)[1].1, all(), "show all");
        // a search narrows what n acts on
        typed(&mut a, "/f_o");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Char('n'));
        wait(&mut a, &f, 5);
        assert_eq!(
            writes(&f)[2].1,
            json!({"mode": "all", "list": ["f_one1"]}),
            "only what the search showed"
        );
    }

    #[test]
    fn in_only_mode_a_shown_channel_is_the_one_that_is_listed() {
        let (mut a, f) = open_with(
            json!({"mode": "only", "list": ["x_7"]}),
            json!([]),
            1,
            false,
        );
        assert!(a.fev.channels.shown("x_7") && !a.fev.channels.shown("amy"));
        press(&mut a, KeyCode::Char(' '));
        wait(&mut a, &f, 3);
        assert_eq!(
            writes(&f)[0].1,
            json!({"mode": "only", "list": ["x_7", "amy"]})
        );
    }

    #[test]
    fn the_games_list_adds_by_typing_removes_and_clears() {
        let (mut a, f) = open_with(all(), json!(["Chess"]), 3, false);
        press(&mut a, KeyCode::Tab);
        press(&mut a, KeyCode::Char('a'));
        typed(&mut a, "  Just   Chatting ");
        press(&mut a, KeyCode::Enter);
        wait(&mut a, &f, 3);
        assert_eq!(
            writes(&f)[0],
            (
                "followEventGames".to_string(),
                json!(["Chess", "Just Chatting"])
            )
        );
        // the same name in other letters is no new game
        press(&mut a, KeyCode::Char('a'));
        typed(&mut a, "chess");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Char('d'));
        wait(&mut a, &f, 4);
        assert_eq!(writes(&f).len(), 2);
        assert_eq!(
            writes(&f)[1].1,
            json!(["Chess"]),
            "the one under the cursor went"
        );
        press(&mut a, KeyCode::Char('c'));
        wait(&mut a, &f, 5);
        assert_eq!(writes(&f)[2].1, json!([]));
    }

    #[test]
    fn esc_closes_the_search_first_then_goes_back_to_settings() {
        let (mut a, _f) = open_with(all(), json!([]), 0, false);
        typed(&mut a, "/am");
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.fev.view().len(), 1);
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.fev.view().len(), 3);
        assert_eq!(a.mode, InputMode::FollowEvents);
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.mode, InputMode::Settings);
    }

    #[test]
    fn a_refused_change_says_the_account_did_not_take_it_and_never_says_device() {
        let (mut a, f) = open_with(all(), json!([]), 1, true);
        press(&mut a, KeyCode::Char(' '));
        wait(&mut a, &f, 3);
        let said = a.status.clone().unwrap_or_default();
        assert!(said.contains("your account did not take"), "{said}");
        assert!(!said.contains("device"), "{said}");
    }

    #[test]
    fn with_no_login_it_says_so_and_does_not_open_and_a_failed_read_says_why() {
        let mut a = crate::special::tests::app();
        a.mode = InputMode::Settings;
        open(&mut a);
        assert_eq!(a.mode, InputMode::Settings);
        assert!(a
            .status
            .clone()
            .unwrap_or_default()
            .contains("not logged in"));
        let f = Fake::new(vec![Ok((500, json!({"error": "boom"})))]);
        let mut b = crate::special::tests::app();
        b.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        b.hs = Some(client(&f));
        open(&mut b);
        wait(&mut b, &f, 1);
        let text: String = lines(&b, 80, 10).iter().map(|l| l.to_string()).collect();
        assert!(text.contains("could not read your follows"), "{text}");
        // and no key does anything to a list that was never read
        press(&mut b, KeyCode::Char('n'));
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn s_then_f_opens_it() {
        let f = Fake::new(vec![ok(follows()), settings(all(), json!([]))]);
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(&f));
        crate::settings::open(&mut a);
        press(&mut a, KeyCode::Char('f'));
        assert_eq!(a.mode, InputMode::FollowEvents);
    }
}
