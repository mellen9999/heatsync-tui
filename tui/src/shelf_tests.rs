//! the emote list on `/emotes`: it opens with no login, lists what the room, you and the globals hold in the
//! law's order, puts an emote in the box, pins it, and remembers what was sent. the tab list says who sees a
//! name. no test here touches the real files (`shelf::path` is none under test).

use super::*;
use heatsync_core::emote::{msg_ref, Emote, EmoteSet};
use heatsync_core::law::key_of;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Instant;

fn em(n: &str, provider: &str) -> Emote {
    let mut e = msg_ref(
        n,
        &format!("https://cdn.example/{provider}/{n}.webp"),
        provider,
        false,
    )
    .unwrap();
    e.id = n.into();
    e
}

/// a live twitch tab whose room has PogU (7tv) and whose globals have PogChamp (bttv).
fn app() -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    let mut set = EmoteSet::from_list([em("PogU", "7tv")]);
    set.merge(EmoteSet::from_global_list([em("PogChamp", "bttv")]));
    a.emotes[0] = set.into();
    a.focus = 0;
    a.mode = InputMode::Insert;
    a
}

fn press(a: &mut App, code: KeyCode) {
    handle_key(a, crossterm::event::KeyEvent::new(code, KeyModifiers::NONE));
}

fn keys(a: &mut App, text: &str) {
    for c in text.chars() {
        press(a, KeyCode::Char(c));
    }
}

fn open(a: &mut App) {
    keys(a, "/emotes");
    press(a, KeyCode::Enter);
}

fn shown(a: &App) -> Vec<String> {
    a.emote_list
        .open
        .as_ref()
        .expect("the list is open")
        .lines(80, 20)
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

#[test]
fn the_list_opens_with_no_login_in_the_laws_order() {
    let mut a = app();
    assert!(a.hs.is_none(), "signed out");
    open(&mut a);
    assert_eq!(a.mode, InputMode::Emotes);
    let lines = shown(&a);
    assert!(lines[0].contains("emotes (2)"), "{lines:?}");
    assert!(lines[1].contains("this room (1)"), "{lines:?}");
    assert!(
        lines[2].contains("PogU") && lines[2].contains("  7  7tv"),
        "{lines:?}"
    );
    assert!(lines[3].contains("globals · bttv (1)"), "{lines:?}");
    assert!(lines[4].contains("PogChamp"), "{lines:?}");
}

#[test]
fn enter_puts_the_name_in_the_box_and_goes_back_to_typing() {
    let mut a = app();
    keys(&mut a, "hi ");
    let held = a.line.text();
    a.line.replace_range(0, held.chars().count(), "");
    open(&mut a);
    press(&mut a, KeyCode::Char('j'));
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.mode, InputMode::Insert);
    assert!(a.emote_list.open.is_none());
    assert_eq!(a.line.text(), "PogChamp ");
    assert!(a.picks.is_empty(), "a name this room holds needs no pick");
}

#[test]
fn an_emote_this_room_does_not_hold_goes_in_with_its_picture() {
    let mut a = app();
    a.shelf.account = vec![em("Away", "7tv")];
    open(&mut a);
    assert!(shown(&a)[1].contains("favorites (1)"));
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.line.text(), "Away ");
    assert_eq!(a.picks.get("Away").map(key_of), Some("7tv:Away".into()));
}

#[test]
fn f_pins_and_unpins_and_the_pin_leads_the_list() {
    let mut a = app();
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    assert_eq!(a.status.as_deref(), Some("pinned PogU"));
    assert!(a.shelf.device.has("7tv:PogU"));
    let lines = shown(&a);
    assert!(lines[1].contains("favorites (1)"), "{lines:?}");
    assert!(lines[2].contains("*PogU"), "{lines:?}");
    press(&mut a, KeyCode::Char('f'));
    assert_eq!(a.status.as_deref(), Some("unpinned PogU"));
    assert!(a.shelf.device.is_empty());
    assert!(!shown(&a)[1].contains("favorites"));
}

#[test]
fn a_pin_the_account_holds_is_the_accounts_to_change() {
    let mut a = app();
    a.shelf.account = vec![em("PogU", "7tv")];
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    assert!(
        a.status
            .as_deref()
            .is_some_and(|s| s.contains("on your account")),
        "{:?}",
        a.status
    );
    assert!(a.shelf.device.is_empty(), "nothing was kept here");
}

#[test]
fn the_accounts_pins_arrive_with_its_settings_and_the_last_sent_lead_recent() {
    let mut a = app();
    let answer = serde_json::json!({"settings": {"emoteFavorites": [
        {"name": "Away", "url": "https://cdn.example/7tv/Away.webp", "provider": "7tv", "id": "Away"}]}});
    a.sync
        .0
        .send(crate::mutesync::Msg::PulledFavorites(
            heatsync_core::favorites::from_account(&answer),
        ))
        .unwrap();
    crate::mutesync::drain(&mut a);
    assert_eq!(a.shelf.account.len(), 1);
    crate::input::send::record_use(
        &mut a,
        &["7tv:PogU".to_string(), "bttv:PogChamp".to_string()],
    );
    crate::input::send::record_use(&mut a, &["bttv:PogChamp".to_string()]);
    open(&mut a);
    let lines = shown(&a);
    assert!(lines[1].contains("favorites (1)"));
    let at = lines
        .iter()
        .position(|l| l.contains("recent (2)"))
        .expect("recent");
    assert!(
        lines[at + 1].contains("PogChamp"),
        "the last sent leads: {lines:?}"
    );
    assert!(lines[at + 2].contains("PogU"));
}

#[test]
fn the_tab_list_says_who_sees_a_name() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    let mut a = app();
    a.tab_list = true;
    keys(&mut a, "pog");
    press(&mut a, KeyCode::Tab);
    assert!(a.tab_pick.is_some());
    let mut t = Terminal::new(TestBackend::new(60, 12)).unwrap();
    t.draw(|f| crate::draw::ui(f, &a)).unwrap();
    let b = t.backend().buffer();
    let rows: Vec<String> = (0..12)
        .map(|y| (0..60).map(|x| b[(x, y)].symbol()).collect::<String>())
        .collect();
    let row = |w: &str| {
        rows.iter()
            .find(|r| r.contains(w))
            .cloned()
            .unwrap_or_default()
    };
    // the letter after the name, and where the emote comes from at the row's right end
    assert!(row("PogU").contains("PogU  7"), "{rows:?}");
    assert!(row("PogU").trim_end().ends_with("7tv"), "{rows:?}");
    assert!(row("PogChamp").contains("PogChamp  B"), "{rows:?}");
    assert!(
        row("PogChamp").trim_end().ends_with("bttv global"),
        "{rows:?}"
    );
}

#[test]
fn the_account_answer_carries_its_pinned_emotes_and_an_old_server_has_none() {
    use crate::hsauth::testkit::{client, Fake};
    let body = serde_json::json!({"settings": {"alternatingLines": true, "emoteFavorites": [
        {"name": "Away", "url": "https://cdn.example/7tv/Away.webp", "provider": "7tv", "id": "Away"},
        {"name": "Bad", "url": "javascript:1"}]}});
    let f = Fake::new(vec![Ok((200, body)), Ok((404, serde_json::json!({})))]);
    let c = client(&f);
    let (flags, favs, _, _, _) = c.settings().expect("an answer");
    assert_eq!(flags, [("zebra", 1)]);
    assert_eq!(
        favs.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["Away"]
    );
    let (flags, favs, _, _, _) = c.settings().expect("an old server is no error");
    assert!(flags.is_empty() && favs.is_empty());
}

// ---- pins reach the account ------------------------------------------------

use crate::hsauth::testkit::{client as hs_client, Fake as HsFake};
use serde_json::json;

fn away() -> serde_json::Value {
    json!({"name": "Away", "url": "https://cdn.example/7tv/Away.webp", "provider": "7tv", "hash": "h-away", "other": 1})
}

/// a live app with a heatsync login whose server answers `replies` in order.
fn logged_in(replies: Vec<Result<(u16, serde_json::Value), String>>) -> (App, Arc<HsFake>) {
    let f = HsFake::new(replies);
    let mut a = app();
    a.hs = Some(hs_client(&f));
    (a, f)
}

/// keep draining what the filing worker says until `done` or five seconds pass.
fn settle(a: &mut App, done: impl Fn(&App) -> bool) {
    for _ in 0..500 {
        crate::mutesync::drain(a);
        if done(a) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the account's answer never landed: {:?}", a.status);
}

fn settings(rows: Vec<serde_json::Value>) -> (u16, serde_json::Value) {
    (
        200,
        json!({"settings": {"emoteFavorites": rows}, "updated_at": null}),
    )
}

#[test]
fn with_a_login_a_pin_reaches_the_account_and_keeps_what_another_app_pinned_since() {
    let (mut a, f) = logged_in(vec![
        Ok(settings(vec![away()])),
        Ok((200, json!({"ok": true}))),
    ]);
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    // it shows at once, on the account's side, and nothing is kept on this machine
    assert!(a.shelf.account.iter().any(|e| e.name == "PogU"));
    assert!(a.shelf.device.is_empty());
    settle(&mut a, |a| a.shelf.account.iter().any(|e| e.name == "Away"));
    let names: Vec<&str> = a.shelf.account.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["Away", "PogU"],
        "the account's own pin first, then this one"
    );
    let seen = f.seen.lock().unwrap();
    assert_eq!(
        (seen[0].0.as_str(), seen[0].1.as_str()),
        ("GET", "https://h.test/api/cli/settings")
    );
    assert_eq!(
        (seen[1].0.as_str(), seen[1].1.as_str()),
        ("PUT", "https://h.test/api/cli/settings")
    );
    let rows = seen[1].3.as_ref().unwrap()["patches"]["emoteFavorites"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        rows[0],
        away(),
        "the record another app wrote is sent back as it was"
    );
    assert_eq!(rows[1]["name"], "PogU");
    assert_eq!(rows.len(), 2);
    assert_eq!(
        seen[1].3.as_ref().unwrap()["patches"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn an_unpin_of_an_account_pin_files_the_removal() {
    let pogu = heatsync_core::favorites::account_record(&em("PogU", "7tv")).unwrap();
    let (mut a, f) = logged_in(vec![
        Ok(settings(vec![pogu.clone(), away()])),
        Ok((200, json!({"ok": true}))),
    ]);
    a.shelf.account = vec![em("PogU", "7tv")];
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    assert!(a.shelf.account.is_empty(), "gone at once");
    settle(&mut a, |a| a.shelf.account.iter().any(|e| e.name == "Away"));
    let seen = f.seen.lock().unwrap();
    assert_eq!(
        seen[1].3.as_ref().unwrap()["patches"]["emoteFavorites"],
        json!([away()])
    );
}

#[test]
fn a_pin_the_account_would_not_take_stays_pinned_here_and_is_said_once() {
    let (mut a, _f) = logged_in(vec![Err("no answer".into()), Err("no answer".into())]);
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    settle(&mut a, |a| {
        a.status
            .as_deref()
            .is_some_and(|s| s.contains("stays pinned on this machine"))
    });
    assert!(a.shelf.account.is_empty());
    assert!(
        a.shelf.device.has(&key_of(&em("PogU", "7tv"))),
        "kept on this machine"
    );
    // the second failure of the run is not said again
    a.status = None;
    crate::shelf::toggle(&mut a, &em("PogChamp", "bttv"));
    settle(&mut a, |a| a.shelf.device.list().len() == 2);
    assert!(
        a.status.as_deref().is_none_or(|s| !s.contains("couldn't")),
        "{:?}",
        a.status
    );
}

#[test]
fn a_login_without_the_account_tick_is_told_to_tick_it_and_the_pin_is_kept_here() {
    let (mut a, _f) = logged_in(vec![Ok((
        403,
        json!({"error": "x", "error_code": "scope_missing"}),
    ))]);
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    settle(&mut a, |a| a.status.is_some() && a.shelf.account.is_empty());
    let s = a.status.clone().unwrap();
    assert!(
        s.contains("tick account") && s.contains("stays pinned on this machine"),
        "{s}"
    );
    assert!(a.shelf.device.has(&key_of(&em("PogU", "7tv"))));
}

#[test]
fn a_full_account_list_and_a_refused_unpin_are_put_right() {
    // the account's list is full: the pin goes to this machine
    let rows: Vec<serde_json::Value> = (0..32)
        .map(|i| heatsync_core::favorites::account_record(&em(&format!("E{i}"), "7tv")).unwrap())
        .collect();
    let (mut a, _f) = logged_in(vec![Ok(settings(rows))]);
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    settle(&mut a, |a| a.shelf.device.has(&key_of(&em("PogU", "7tv"))));
    assert!(
        a.status.as_deref().unwrap().contains("no room"),
        "{:?}",
        a.status
    );
    // an unpin the account does not take puts the pin back in the list
    let (mut a, _f) = logged_in(vec![Err("no answer".into())]);
    a.shelf.account = vec![em("PogU", "7tv")];
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    assert!(a.shelf.account.is_empty());
    settle(&mut a, |a| !a.shelf.account.is_empty());
    assert!(
        a.status.as_deref().unwrap().contains("couldn't unpin PogU"),
        "{:?}",
        a.status
    );
}

#[test]
fn the_here_chip_holds_the_list_to_what_works_in_this_room_and_goes_to_the_account() {
    use crate::hsauth::testkit::{client, Fake};
    let f = Fake::new(vec![
        Ok((200, serde_json::json!({"ok": true}))),
        Ok((200, serde_json::json!({"ok": true}))),
    ]);
    let mut a = app();
    a.hs = Some(client(&f));
    // a pin nothing here holds, and one the room does
    a.shelf.account = vec![em("Away", "7tv"), em("PogChamp", "bttv")];
    open(&mut a);
    let lines = shown(&a);
    assert!(
        lines[0].contains("[h here]"),
        "the chip is drawn: {lines:?}"
    );
    assert!(lines[1].contains("favorites (2)"), "{lines:?}");
    assert!(!a.show.here);
    press(&mut a, KeyCode::Char('h'));
    assert!(a.show.here);
    assert_eq!(
        a.status.as_deref(),
        Some("only what works in this room: its emotes, the globals and yours")
    );
    let lines = shown(&a);
    assert!(
        lines[1].contains("favorites (1)"),
        "the pin nothing here holds is left out: {lines:?}"
    );
    assert!(!lines.iter().any(|l| l.contains("Away")), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("this room (1)")),
        "the room stays: {lines:?}"
    );
    // opened again, it is still on (the choice is kept)
    press(&mut a, KeyCode::Esc);
    a.mode = InputMode::Insert;
    open(&mut a);
    assert!(shown(&a)[1].contains("favorites (1)"));
    press(&mut a, KeyCode::Char('h'));
    assert!(!a.show.here);
    assert!(shown(&a)[1].contains("favorites (2)"));
    let end = Instant::now() + std::time::Duration::from_secs(3);
    while Instant::now() < end && f.seen.lock().unwrap().len() < 2 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let bodies: Vec<_> = f.seen.lock().unwrap().iter().map(|s| s.3.clone()).collect();
    assert_eq!(
        bodies,
        [
            Some(serde_json::json!({"patches": {"pickerRoomOnly": true}})),
            Some(serde_json::json!({"patches": {"pickerRoomOnly": false}})),
        ]
    );
}
