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

/// the account's pins, as a pull of its settings brings them
fn account_pins(a: &mut App, names: &[&str]) {
    let rows: Vec<serde_json::Value> = names
        .iter()
        .map(|n| heatsync_core::favorites::account_record(&em(n, "7tv")).unwrap())
        .collect();
    let answer = serde_json::json!({"settings": {"emoteFavorites": rows}});
    a.shelf
        .favs
        .pulled(heatsync_core::favorites::from_account(&answer), 5);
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
    a.shelf.favs.toggle(&em("Away", "7tv"), 1, false);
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
    assert_eq!(a.status.as_deref(), Some("PogU added to favorites"));
    assert!(a.shelf.favs.has("7tv:PogU", false));
    let lines = shown(&a);
    assert!(lines[1].contains("favorites (1)"), "{lines:?}");
    assert!(lines[2].contains("*PogU"), "{lines:?}");
    press(&mut a, KeyCode::Char('f'));
    assert_eq!(a.status.as_deref(), Some("PogU removed from favorites"));
    assert!(a.shelf.favs.is_empty());
    assert!(!shown(&a)[1].contains("favorites"));
}

#[test]
fn with_no_login_the_accounts_pins_are_not_shown_and_pinning_one_takes_it_over_for_this_machine() {
    let mut a = app();
    account_pins(&mut a, &["PogU"]);
    open(&mut a);
    assert!(!shown(&a)[1].contains("favorites"), "{:?}", shown(&a));
    press(&mut a, KeyCode::Char('f'));
    assert_eq!(a.status.as_deref(), Some("PogU added to favorites"));
    assert!(shown(&a)[1].contains("favorites (1)"));
    assert!(a.shelf.favs.has("7tv:PogU", false));
}

#[test]
fn the_accounts_pins_arrive_with_its_settings_and_the_last_sent_lead_recent() {
    let (mut a, _f) = logged_in(vec![]);
    let answer = serde_json::json!({"settings": {"emoteFavorites": [
        {"name": "Away", "url": "https://cdn.example/7tv/Away.webp", "provider": "7tv", "id": "Away"}]}});
    a.sync
        .0
        .send(crate::mutesync::Msg::PulledFavorites(
            heatsync_core::favorites::from_account(&answer),
        ))
        .unwrap();
    crate::mutesync::drain(&mut a);
    assert_eq!(a.shelf.favs.emotes(true).len(), 1);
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
    let (flags, favs, _, _, _, _) = c.settings().expect("an answer");
    assert_eq!(flags, [("zebra", 1)]);
    assert_eq!(
        favs.expect("a list")
            .iter()
            .map(|e| e.emote.name.as_str())
            .collect::<Vec<_>>(),
        ["Away"]
    );
    let (flags, favs, _, _, _, _) = c.settings().expect("an old server is no error");
    assert!(
        flags.is_empty() && favs.is_none(),
        "an old server has no list, which is not an empty one"
    );
}

// ---- pins reach the account ------------------------------------------------

use crate::hsauth::testkit::{client as hs_client, Fake as HsFake};
use serde_json::json;

// what goes up of it: the account takes a record's own fields and no others
fn away_sent() -> serde_json::Value {
    json!({"name": "Away", "url": "https://cdn.example/7tv/Away.webp", "provider": "7tv", "hash": "h-away"})
}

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
    // it shows at once
    assert!(a.shelf.favs.has("7tv:PogU", true));
    settle(&mut a, |a| {
        a.shelf.favs.emotes(true).iter().any(|e| e.name == "Away")
    });
    let names = a.shelf.favs.emotes(true);
    let names: Vec<&str> = names.iter().map(|e| e.name.as_str()).collect();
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
        away_sent(),
        "the record another app wrote is sent back as the account takes it"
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
    account_pins(&mut a, &["PogU"]);
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    assert!(!a.shelf.favs.has("7tv:PogU", true), "gone at once");
    settle(&mut a, |a| {
        a.shelf.favs.emotes(true).iter().any(|e| e.name == "Away")
    });
    let seen = f.seen.lock().unwrap();
    assert_eq!(
        seen[1].3.as_ref().unwrap()["patches"]["emoteFavorites"],
        json!([away_sent()])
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
            .is_some_and(|s| s.contains("couldn't save your favorites"))
    });
    assert!(
        a.shelf.favs.has(&key_of(&em("PogU", "7tv")), true),
        "kept on this machine"
    );
    // the second failure of the run is not said again
    a.status = None;
    crate::shelf::toggle(&mut a, &em("PogChamp", "bttv"));
    settle(&mut a, |a| a.shelf.pending == 0);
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
    settle(&mut a, |a| a.status.is_some() && a.shelf.pending == 0);
    let s = a.status.clone().unwrap();
    assert!(
        s.contains("tick account") && s.contains("couldn't save your favorites"),
        "{s}"
    );
    assert!(a.shelf.favs.has(&key_of(&em("PogU", "7tv")), true));
}

#[test]
fn a_full_account_list_never_says_full_and_a_refused_unpin_comes_back_with_the_accounts_list() {
    // the account holds 32: the pin goes in as the newest, the account is sent its 32 newest, nothing says full
    let names: Vec<String> = (0..32).map(|i| format!("E{i}")).collect();
    let rows: Vec<serde_json::Value> = names
        .iter()
        .map(|n| heatsync_core::favorites::account_record(&em(n, "7tv")).unwrap())
        .collect();
    let (mut a, f) = logged_in(vec![
        Ok(settings(rows.clone())),
        Ok((200, json!({"ok": true}))),
    ]);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    account_pins(&mut a, &refs);
    crate::shelf::toggle(&mut a, &em("PogU", "7tv"));
    assert!(a.shelf.favs.has(&key_of(&em("PogU", "7tv")), true));
    settle(&mut a, |a| a.shelf.pending == 0);
    assert_eq!(
        a.shelf.favs.emotes(true).len(),
        33,
        "this machine keeps it all"
    );
    let seen = f.seen.lock().unwrap();
    let sent = seen[1].3.as_ref().unwrap()["patches"]["emoteFavorites"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(sent.len(), 32);
    assert_eq!(sent[31]["name"], "PogU", "the new pin is last");
    assert!(
        !sent.iter().any(|r| r["name"] == "E0"),
        "the one used longest ago made room"
    );
    drop(seen);
    // an unpin the account does not take: the pin is gone here, and the account's own list brings it back
    let (mut a, _f) = logged_in(vec![Err("no answer".into())]);
    account_pins(&mut a, &["PogU"]);
    open(&mut a);
    press(&mut a, KeyCode::Char('f'));
    assert!(!a.shelf.favs.has("7tv:PogU", true));
    settle(&mut a, |a| a.status.is_some() && a.shelf.pending == 0);
    assert!(
        a.status
            .as_deref()
            .unwrap()
            .contains("couldn't save your favorites"),
        "{:?}",
        a.status
    );
    account_pins(&mut a, &["PogU"]);
    assert!(
        a.shelf.favs.has("7tv:PogU", true),
        "the account still holds it"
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
    let rows: Vec<serde_json::Value> = [em("Away", "7tv"), em("PogChamp", "bttv")]
        .iter()
        .map(|e| heatsync_core::favorites::account_record(e).unwrap())
        .collect();
    a.shelf.favs.pulled(
        heatsync_core::favorites::from_account(
            &serde_json::json!({"settings": {"emoteFavorites": rows}}),
        ),
        5,
    );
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

// the account's rule for `emoteFavorites` (the site's registry validate): at most 32 records of 9000 bytes, each a name
// and an https picture, its other fields of the kinds named
fn account_takes(v: &serde_json::Value) -> bool {
    let Some(rows) = v.as_array() else {
        return false;
    };
    let text = |r: &serde_json::Value, k: &str, max: usize| match r.get(k) {
        None => true,
        Some(x) => x.as_str().is_some_and(|s| s.len() <= max),
    };
    rows.len() <= 32
        && v.to_string().len() <= 9000
        && rows.iter().all(|r| {
            r.is_object()
                && r.get("name")
                    .and_then(|n| n.as_str())
                    .is_some_and(|n| !n.is_empty() && n.chars().count() <= 100)
                && r.get("url")
                    .and_then(|u| u.as_str())
                    .is_some_and(|u| u.len() <= 400 && u.starts_with("https://"))
                && text(r, "provider", 20)
                && text(r, "id", 80)
                && text(r, "hash", 128)
                && r.get("zeroWidth").is_none_or(|z| *z == json!(true))
                && r.get("animated").is_none_or(|z| z.is_boolean())
        })
}

fn put_rows(f: &HsFake, at: usize) -> Vec<serde_json::Value> {
    let seen = f.seen.lock().unwrap();
    assert_eq!(seen[at].0, "PUT");
    assert_eq!(seen[at].1, "https://h.test/api/cli/settings");
    let body = seen[at].3.as_ref().unwrap();
    assert_eq!(body.as_object().unwrap().len(), 1, "{body}");
    assert_eq!(body["patches"].as_object().unwrap().len(), 1, "{body}");
    let rows = body["patches"]["emoteFavorites"].clone();
    assert!(account_takes(&rows), "the account would refuse: {rows}");
    assert!(!body.to_string().contains("\"u\":"), "no time goes up");
    rows.as_array().unwrap().clone()
}

// a machine that held pins before it met the account's list: the account's come first, then its own, and the union is
// sent; nothing either side had is lost
#[test]
fn a_list_held_before_the_first_meeting_is_unioned_into_the_account_and_sent() {
    let (mut a, f) = logged_in(vec![
        Ok(settings(vec![away()])),
        Ok((200, json!({"ok": true}))),
    ]);
    a.shelf.favs.toggle(&em("PogU", "7tv"), 1, false);
    assert!(a.shelf.favs.never_met());
    a.sync
        .0
        .send(crate::mutesync::Msg::PulledFavorites(
            heatsync_core::favorites::from_account(
                &json!({"settings": {"emoteFavorites": [away()]}}),
            ),
        ))
        .unwrap();
    settle(&mut a, |a| {
        !a.shelf.favs.never_met() && a.shelf.pending == 0
    });
    let names = |a: &App| {
        a.shelf
            .favs
            .emotes(true)
            .iter()
            .map(|e| e.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&a), ["Away", "PogU"]);
    let rows = put_rows(&f, 1);
    assert_eq!(rows[0], away_sent());
    assert_eq!(rows[1]["name"], "PogU");
    assert_eq!(rows.len(), 2);
}

// the account holds no list at all: the list this machine holds goes up, once a run
#[test]
fn an_account_with_no_list_is_given_this_machines() {
    let (mut a, f) = logged_in(vec![
        Ok((200, json!({"settings": {}}))),
        Ok((200, json!({"ok": true}))),
    ]);
    a.shelf.favs.toggle(&em("PogU", "7tv"), 1, false);
    a.sync.0.send(crate::mutesync::Msg::FavoritesUnset).unwrap();
    settle(&mut a, |a| {
        !a.shelf.favs.never_met() && a.shelf.pending == 0
    });
    let rows = put_rows(&f, 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "PogU");
    // a second read of the same account asks nothing more
    a.sync
        .0
        .send(crate::mutesync::Msg::PulledFavorites(
            heatsync_core::favorites::from_account(&json!({"settings": {"emoteFavorites": rows}})),
        ))
        .unwrap();
    crate::mutesync::drain(&mut a);
    std::thread::sleep(std::time::Duration::from_millis(60));
    assert_eq!(f.seen.lock().unwrap().len(), 2);
}

// a pin made on the site or in another app arrives live (`site-settings:patch`), and an unpin there leaves this machine
#[test]
fn a_live_patch_of_the_pinned_list_is_read_and_taken_in() {
    let all =
        ["PogU", "Away"].map(|n| heatsync_core::favorites::account_record(&em(n, "7tv")).unwrap());
    let (mut a, f) = logged_in(vec![Ok(settings(vec![all[1].clone()]))]);
    account_pins(&mut a, &["PogU", "Away"]);
    assert!(a.shelf.favs.has("7tv:PogU", true));
    crate::special::settings_patched(&mut a, &["emoteFavorites".to_string()]);
    settle(&mut a, |a| !a.shelf.favs.has("7tv:PogU", true));
    assert!(a.shelf.favs.has("7tv:Away", true));
    assert_eq!(f.seen.lock().unwrap().len(), 1, "read, nothing written");
}
