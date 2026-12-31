//! tab reaches every emote heatsync knows: a word that is not an emote here is asked of heatsync's emote
//! search on tab, or once typing rests on it (a quarter second, `search_while_typing`); the finds go after what the room has; the find stepped
//! onto leaves with the line. no test here calls out: under test the search's wire is a pair of queues.

use super::*;
use crate::hsauth::testkit::{client, Fake};
use heatsync_core::emote::{Emote, EmoteSet, RefKind};
use heatsync_core::proto;
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

fn id(i: usize) -> String {
    format!("01F6X47D7G0000374S98XE8M{i:02}")
}

/// what the server answers for `q`: 7tv rows `(name, carried by)`, read by the real parser.
fn finds(q: &str, rows: &[(&str, u64)]) -> Vec<Emote> {
    let list: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(i, (n, pop))| json!({"name": n, "id": id(i), "pop": pop, "cw_cats": [], "nsfw": false}))
        .collect();
    let got = heatsync_core::catalog::parse(&json!({"results": {"7tv": list}}), q);
    assert_eq!(got.len(), rows.len(), "every test row is a legal find");
    got
}

fn em(n: &str) -> Emote {
    let mut e =
        heatsync_core::emote::msg_ref(n, &format!("https://cdn/{n}.webp"), "7tv", false).unwrap();
    e.id = n.into();
    e
}

/// a live app in the box of twitch tab `x_7`, whose room has PogU; a twitch login made here, its
/// sender's queue in hand.
fn app() -> (App, Receiver<crate::twitch::Ask>) {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.emotes[0] = EmoteSet::from_list([em("PogU")]).into();
    let (ttx, trx) = channel();
    a.twitch_tx = Some(ttx);
    a.me = vec!["me_tw".into()];
    a.focus = 0;
    a.mode = InputMode::Insert;
    (a, trx)
}

fn press(a: &mut App, code: KeyCode) {
    let m = if code == KeyCode::BackTab {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(a, crossterm::event::KeyEvent::new(code, m));
}

fn keys(a: &mut App, text: &str) {
    for c in text.chars() {
        press(a, KeyCode::Char(c));
    }
}

/// the answer for `q` lands.
fn answer(a: &mut App, q: &str, hits: Option<Vec<Emote>>) {
    a.found.answer(q, hits);
    crate::found::pump(a);
}

const SHRUGS: [(&str, u64); 3] = [("4Shruging", 3), ("4Shrug", 574), ("s4Shrug", 0)];

#[test]
fn tab_on_a_word_that_is_no_emote_here_asks_once_and_the_first_find_lands_with_the_answer() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shrug");
    assert!(
        a.found.asked_words().is_empty(),
        "nothing is asked while a line is typed"
    );
    press(&mut a, KeyCode::Tab);
    assert_eq!(
        a.line.text(),
        "hi 4shrug",
        "nothing here by that name: the box waits"
    );
    assert_eq!(
        a.found.asked_words(),
        ["4shrug"],
        "the one word, lowercased"
    );
    press(&mut a, KeyCode::Tab);
    assert!(
        a.found.asked_words().is_empty(),
        "an ask that is out is not made twice"
    );

    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(
        a.line.text(),
        "hi 4Shrug ",
        "the exact name leads, a space after it"
    );
    assert_eq!(a.picks.get("4Shrug").map(|e| e.kind), Some(RefKind::Pick));
    // tab walks the finds in the law's order; a find only passed is not a pick
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "hi 4Shruging ");
    assert!(a.picks.get("4Shrug").is_none() && a.picks.get("4Shruging").is_some());
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "hi s4Shrug ");
    press(&mut a, KeyCode::BackTab);
    press(&mut a, KeyCode::BackTab);
    assert_eq!(a.line.text(), "hi 4Shrug ");
    keys(&mut a, "ok");
    assert_eq!(a.line.text(), "hi 4Shrug ok");
    assert!(
        a.picks.get("4Shrug").is_some(),
        "typing on keeps the pick in the box"
    );
}

#[test]
fn the_finds_go_after_what_is_here_and_nothing_already_walked_moves() {
    let (mut a, _trx) = app();
    let mut set = EmoteSet::from_list([em("PogU")]);
    set.merge(EmoteSet::from_global_list([em("PogChamp")]));
    a.emotes[0] = set.into();
    keys(&mut a, "pog");
    press(&mut a, KeyCode::Tab);
    assert_eq!(
        a.line.text(),
        "PogU ",
        "what is here is offered at once, as always"
    );
    assert_eq!(a.found.asked_words(), ["pog"]);
    // the search knows PogO, and another picture named PogU: a name that means an emote here keeps it
    answer(
        &mut a,
        "pog",
        Some(finds("pog", &[("PogU", 9000), ("PogO", 12)])),
    );
    assert_eq!(
        a.line.text(),
        "PogU ",
        "the answer moves nothing in the box"
    );
    assert!(a.picks.is_empty(), "the room's own emote is no pick");
    let walk: Vec<String> = a.completion.as_ref().unwrap().items().to_vec();
    assert_eq!(
        walk,
        ["PogU", "PogChamp", "PogO"],
        "the find is last, the room's PogU once"
    );
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "PogO ");
    assert!(a.picks.get("PogO").is_some());
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "PogU ", "the walk wraps");
    assert!(
        a.picks.is_empty(),
        "the find that was passed gives its name back"
    );
}

#[test]
fn a_word_is_asked_once_and_answered_from_memory_after() {
    let (mut a, _trx) = app();
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    press(&mut a, KeyCode::Esc);
    a.line.reset();
    a.picks = Default::default();
    a.mode = InputMode::Insert;
    keys(&mut a, "4SHRUG");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.line.text(), "4Shrug ", "at once: the answer was kept");
    assert!(a.found.asked_words().is_empty());
    // a word the search knows nothing for is kept too: it is not asked on every tab
    a.line.reset();
    keys(&mut a, "zzqq");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.found.asked_words(), ["zzqq"]);
    answer(&mut a, "zzqq", Some(Vec::new()));
    assert_eq!(a.line.text(), "zzqq");
    press(&mut a, KeyCode::Tab);
    assert!(a.found.asked_words().is_empty());
}

#[test]
fn no_answer_is_not_kept_and_the_next_tab_asks_again() {
    let (mut a, _trx) = app();
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
    answer(&mut a, "4shrug", None);
    assert_eq!(a.line.text(), "4shrug", "the box is as it was");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.found.asked_words(), ["4shrug"], "asked again");
}

#[test]
fn an_answer_for_a_line_that_moved_on_changes_nothing() {
    let (mut a, _trx) = app();
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    keys(&mut a, "s");
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(a.line.text(), "4shrugs");
    assert!(a.completion.is_none() && a.tab_pick.is_none() && a.picks.is_empty());
    // the same word again, the cursor somewhere else
    a.line.reset();
    keys(&mut a, "zz4s");
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Left);
    answer(&mut a, "zz4s", Some(finds("zz4s", &[("zz4sure", 1)])));
    assert_eq!(a.line.text(), "zz4s");
    // another tab took the focus
    a.line.reset();
    keys(&mut a, "yy4s");
    press(&mut a, KeyCode::Tab);
    a.focus = 1;
    answer(&mut a, "yy4s", Some(finds("yy4s", &[("yy4sure", 1)])));
    assert_eq!(a.line.text(), "yy4s");
}

#[test]
fn nothing_is_asked_with_the_setting_off_in_the_demo_outside_a_chat_room_or_for_a_name() {
    let (mut a, _trx) = app();
    a.found.on = false;
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    assert!(a.found.asked_words().is_empty(), "emote_search=off");
    assert_eq!(a.line.text(), "4shrug");

    let (mut a, _trx) = app();
    a.feed = Feed::Mock(heatsync_core::mock::Driver::new());
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    assert!(a.found.asked_words().is_empty(), "the demo never calls out");

    let (mut a, _trx) = app();
    a.channels[0] = heatsync_core::Channel::special(heatsync_core::TabKind::Whispers, 50);
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    assert!(
        a.found.asked_words().is_empty(),
        "a whisper has no room to carry a pick"
    );

    let (mut a, _trx) = app();
    for no in ["@4shrug", "k", "w!", "héllo", "a/b"] {
        a.line.reset();
        keys(&mut a, no);
        press(&mut a, KeyCode::Tab);
        assert!(
            a.found.asked_words().is_empty(),
            "{no:?} is never asked about"
        );
    }
}

#[test]
fn a_colon_word_is_asked_without_its_colon_and_the_pick_replaces_it() {
    let (mut a, _trx) = app();
    keys(&mut a, ":4shrug");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(a.line.text(), "4Shrug ");
}

fn rows(a: &App) -> Vec<String> {
    a.tab_pick.as_ref().map_or(Vec::new(), |p| {
        p.lines(60)
            .iter()
            .map(|l| l.spans[0].content.trim().to_string())
            .collect()
    })
}

#[test]
fn with_tab_opens_the_list_on_the_finds_are_rows_of_the_list() {
    let (mut a, _trx) = app();
    a.tab_list = true;
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    assert!(a.tab_pick.is_none(), "no row yet");
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(
        rows(&a),
        ["4Shrug", "4Shruging", "s4Shrug"],
        "the list opens when the answer lands"
    );
    assert_eq!(
        a.line.text(),
        "4shrug",
        "a list puts nothing in the box until a row is picked"
    );
    assert!(a.picks.is_empty());
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.line.text(), "4Shruging ");
    assert!(a.picks.get("4Shruging").is_some());

    // a list already open gains its rows at the end
    let (mut a, _trx) = app();
    a.tab_list = true;
    keys(&mut a, "pog");
    press(&mut a, KeyCode::Tab);
    assert_eq!(rows(&a), ["PogU"]);
    answer(&mut a, "pog", Some(finds("pog", &[("PogO", 12)])));
    assert_eq!(rows(&a), ["PogU", "PogO"]);
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.line.text(), "PogU ");
    assert!(a.picks.is_empty());
}

/// `4shrug` + tab + the answer: the find is in the box.
fn picked() -> (App, Receiver<crate::twitch::Ask>) {
    let (mut a, trx) = app();
    keys(&mut a, "4shrug");
    press(&mut a, KeyCode::Tab);
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(a.line.text(), "4Shrug ");
    (a, trx)
}

#[test]
fn a_line_sent_with_a_login_made_here_files_the_pick_and_its_row_draws_it() {
    let (mut a, trx) = picked();
    keys(&mut a, "hello PogU");
    press(&mut a, KeyCode::Enter);
    let sent = trx.try_recv().expect("the line went to the twitch sender");
    assert_eq!(sent.1, "4Shrug hello PogU", "the words go as typed");
    let tag = sent
        .3
        .expect("a line sent with a login made here carries a tag");
    assert_eq!(
        tag.refs["4Shrug"],
        json!({"p": "7tv", "id": id(1)}),
        "the picture that was picked"
    );
    assert_eq!(tag.refs["PogU"]["id"], "PogU", "beside the room's own");
    assert!(a.picks.is_empty(), "the picks left with the line");
    let row = a.channels[0].messages.back().unwrap();
    let drawn = row
        .refs()
        .get("4Shrug")
        .expect("the stand-in draws the pick");
    assert_eq!(
        (drawn.kind, drawn.id.as_str()),
        (RefKind::Pick, id(1).as_str())
    );

    // the echo takes the stand-in's place and keeps the pick
    let raw = r#"{"type":"irc:message","channel":"x_7","message":{"username":"me_tw","content":"4Shrug hello PogU","id":"t1"}}"#;
    let proto::Event::Chat(l) = proto::parse(raw) else {
        panic!("not a chat line")
    };
    crate::feed::deliver(&mut a, l, 1);
    assert_eq!(a.channels[0].messages.len(), 1, "one row");
    let row = a.channels[0].messages.back().unwrap();
    assert!(row.extra.send.is_none(), "settled");
    assert_eq!(
        row.refs().get("4Shrug").map(|e| e.kind),
        Some(RefKind::Pick)
    );

    // the pick was saved to your list by that send: the same word typed by hand in the next line is a saved
    // word, and the law ships its picture
    keys(&mut a, "4Shrug again");
    press(&mut a, KeyCode::Enter);
    let tag = trx.try_recv().unwrap().3.unwrap();
    assert_eq!(tag.refs["4Shrug"]["id"], id(1), "{:?}", tag.refs);
}

#[test]
fn a_pick_whose_word_left_the_box_is_a_typed_word_again() {
    let (mut a, trx) = picked();
    press(&mut a, KeyCode::Backspace);
    assert!(
        a.picks.get("4Shrug").is_some(),
        "the space went, the word is whole"
    );
    press(&mut a, KeyCode::Backspace);
    assert!(a.picks.is_empty(), "`4Shru` is not the pick");
    keys(&mut a, "g hi");
    assert_eq!(a.line.text(), "4Shrug hi");
    press(&mut a, KeyCode::Enter);
    let tag = trx.try_recv().unwrap().3.unwrap();
    assert!(tag.refs.is_empty(), "typed by hand: {:?}", tag.refs);
    assert!(a.channels[0]
        .messages
        .back()
        .unwrap()
        .refs()
        .get("4Shrug")
        .is_none());
}

#[test]
fn with_sharing_off_the_pick_is_not_filed_anywhere() {
    let (mut a, trx) = picked();
    a.share_emotes = false;
    press(&mut a, KeyCode::Enter);
    let sent = trx.try_recv().unwrap();
    assert_eq!(sent.1, "4Shrug");
    assert!(
        sent.3.is_none(),
        "share_emotes=off: the line leaves exactly as typed"
    );
}

#[test]
fn a_parked_draft_keeps_its_picks_and_another_tabs_box_has_none() {
    let (mut a, _trx) = picked();
    let from = crate::pager::tab_id(&a);
    a.focus = 1;
    crate::drafts::swap(&mut a, from);
    assert!(a.picks.is_empty() && a.line.text().is_empty());
    let from = crate::pager::tab_id(&a);
    a.focus = 0;
    crate::drafts::swap(&mut a, from);
    assert_eq!(a.line.text(), "4Shrug ");
    assert!(a.picks.get("4Shrug").is_some());
}

/// every request the fake server saw: (method, path, body).
fn seen(f: &Fake) -> Vec<(String, String, Option<Value>)> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .map(|(m, u, _, b)| (m.clone(), u.replace("https://h.test", ""), b.clone()))
        .collect()
}

fn wait_for(f: &Fake, calls: usize) {
    let t0 = Instant::now();
    while f.seen.lock().unwrap().len() < calls && t0.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn with_a_heatsync_login_a_sent_pick_joins_your_emotes_once() {
    // the send and the add leave on threads of their own: one answer fits both
    let ok = || Ok((200, json!({"success": true, "slot": 5})));
    let f = Fake::new(vec![ok(), ok()]);
    let (mut a, trx) = picked();
    a.hs = Some(client(&f));
    press(&mut a, KeyCode::Enter);
    wait_for(&f, 2);
    assert!(
        trx.try_recv().is_err(),
        "a heatsync login sends through heatsync"
    );
    let calls = seen(&f);
    let add = calls
        .iter()
        .find(|c| c.1 == "/api/cli/emotes")
        .expect("the pick is added to your emotes");
    let body = add.2.as_ref().unwrap();
    assert_eq!(
        (add.0.as_str(), &body["emoteName"], &body["source"]),
        ("POST", &json!("4Shrug"), &json!("7tv"))
    );
    assert_eq!(body["sourceId"], json!(id(1)));
    assert_eq!(
        body["emoteUrl"],
        json!(format!("https://cdn.7tv.app/emote/{}/1x.webp", id(1)))
    );
    assert!(calls.iter().any(|c| c.1 == "/api/cli/twitch/send"));
    assert_eq!(calls.len(), 2);

    // one you already have is not added again
    let f = Fake::new(vec![ok()]);
    let (mut a, _trx) = picked();
    a.hs = Some(client(&f));
    // it became yours between the pick and the send (another device added it)
    a.inventory = vec![em("4Shrug")];
    assert!(a.picks.get("4Shrug").is_some());
    press(&mut a, KeyCode::Enter);
    wait_for(&f, 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(seen(&f).len(), 1, "only the send");
}

#[test]
fn a_heatsync_upload_found_by_tab_is_sent_as_its_hash() {
    let (mut a, trx) = app();
    const H: &str = "0123456789abcdef0123456789abcdef";
    keys(&mut a, "mydog");
    press(&mut a, KeyCode::Tab);
    let row = json!({"name": "MyDog", "id": H, "url": "https://cdn.heatsync.org/uploads/ab12.webp", "cw_cats": [], "nsfw": false});
    let got = heatsync_core::catalog::parse(&json!({"results": {"hs": [row]}}), "mydog");
    assert_eq!(got.len(), 1, "the upload is a legal find");
    answer(&mut a, "mydog", Some(got));
    assert_eq!(a.line.text(), "MyDog ");
    press(&mut a, KeyCode::Enter);
    let sent = trx.try_recv().expect("the line went to the twitch sender");
    let tag = sent.3.expect("the pick rides with the line");
    assert_eq!(tag.refs["MyDog"], json!({"p": "hs", "id": H}));
}

#[test]
fn the_next_five_finds_are_asked_of_the_loader_before_the_tab_that_shows_them() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi zzpl");
    press(&mut a, KeyCode::Tab);
    assert!(
        crate::found::ahead(&a).is_none(),
        "nothing is open before the answer"
    );
    let rows: Vec<(String, u64)> = (0..9).map(|i| (format!("zzpls{i}"), 100 - i)).collect();
    let rows: Vec<(&str, u64)> = rows.iter().map(|(n, p)| (n.as_str(), *p)).collect();
    answer(&mut a, "zzpl", Some(finds("zzpl", &rows)));
    let (set, words) = crate::found::ahead(&a).expect("finds ahead");
    let names: Vec<&str> = words.split(' ').collect();
    assert_eq!(names.len(), 5, "{names:?}");
    let shown = a.line.text();
    assert!(
        !names.iter().any(|n| shown.contains(n)),
        "none of them is the one in the box: {shown} / {names:?}"
    );
    assert!(names.iter().all(|n| set.get(n).is_some()));
    // a step moves the window on by one
    press(&mut a, KeyCode::Tab);
    let (_, next) = crate::found::ahead(&a).expect("finds ahead");
    assert_ne!(next, words);
    // a walk that ended asks the loader for nothing
    keys(&mut a, "x");
    assert!(crate::found::ahead(&a).is_none());
}

/// the rest is over: a tick a while after the last key.
fn rest(a: &mut App) {
    crate::found::warm_tick(a, Instant::now() + Duration::from_millis(600));
}

#[test]
fn a_word_typed_and_paused_on_is_asked_before_tab_and_tab_is_instant() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shrug");
    crate::found::warm_tick(&mut a, Instant::now());
    assert!(
        a.found.asked_words().is_empty(),
        "not on the key, not before the rest is over"
    );
    rest(&mut a);
    assert_eq!(
        a.found.asked_words(),
        ["4shrug"],
        "the word under the caret, once, after the rest"
    );
    rest(&mut a);
    assert!(a.found.asked_words().is_empty(), "a rest asks once");
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(
        a.line.text(),
        "hi 4shrug",
        "an answer alone puts nothing in the box"
    );
    press(&mut a, KeyCode::Tab);
    assert_eq!(
        a.line.text(),
        "hi 4Shrug ",
        "tab completes at once from what is in hand"
    );
    assert!(a.found.asked_words().is_empty(), "and asks nothing");
}

#[test]
fn every_key_starts_the_rest_over_and_a_word_still_being_typed_is_not_asked() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4sh");
    keys(&mut a, "r");
    // a tick that would have ended the first key's rest finds a later one running
    crate::found::warm_tick(&mut a, Instant::now() + Duration::from_millis(100));
    assert!(a.found.asked_words().is_empty());
    keys(&mut a, "u ");
    rest(&mut a);
    assert!(
        a.found.asked_words().is_empty(),
        "the caret is past the word, in a space"
    );
}

#[test]
fn a_tab_on_a_word_a_rest_asked_joins_that_ask_and_completes_when_it_lands() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shrug");
    rest(&mut a);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
    press(&mut a, KeyCode::Tab);
    assert!(
        a.found.asked_words().is_empty(),
        "tab joins the ask that is out"
    );
    keys(&mut a, "");
    assert!(
        a.found.skipped_words().is_empty(),
        "a word tab wants is never dropped"
    );
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(
        a.line.text(),
        "hi 4Shrug ",
        "the press that waited completes with the answer"
    );
}

#[test]
fn a_word_typed_past_before_its_ask_starts_is_dropped() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shrug");
    rest(&mut a);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
    keys(&mut a, "x");
    assert_eq!(
        a.found.skipped_words(),
        ["4shrug"],
        "the caret left that word: its ask is dropped"
    );
    // a tab that comes anyway still gets its word: the skipped ask is made again
    press(&mut a, KeyCode::Backspace);
    press(&mut a, KeyCode::Tab);
    a.found.answer_skipped("4shrug");
    crate::found::pump(&mut a);
    assert_eq!(
        a.found.asked_words(),
        ["4shrug"],
        "asked again for the press that waits"
    );
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(a.line.text(), "hi 4Shrug ");
}

#[test]
fn a_longer_word_is_cut_from_a_shorter_whole_answer_and_asked_of_no_one() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shru");
    rest(&mut a);
    assert_eq!(a.found.asked_words(), ["4shru"]);
    a.found
        .answer_whole("4shru", Some(finds("4shru", &SHRUGS[..2])), true);
    crate::found::pump(&mut a);
    keys(&mut a, "gi");
    rest(&mut a);
    assert!(
        a.found.asked_words().is_empty(),
        "nothing holds `4shrugi`, and it was cut, not asked"
    );
    press(&mut a, KeyCode::Backspace);
    press(&mut a, KeyCode::Tab);
    assert!(
        a.found.asked_words().is_empty(),
        "tab on `4shrug` is the cut of `4shru`"
    );
    assert_eq!(a.line.text(), "hi 4Shrug ");
}

#[test]
fn an_answer_that_is_not_whole_is_never_cut() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shru");
    rest(&mut a);
    let _ = a.found.asked_words();
    a.found
        .answer_whole("4shru", Some(finds("4shru", &SHRUGS[..2])), false);
    crate::found::pump(&mut a);
    keys(&mut a, "g");
    rest(&mut a);
    assert_eq!(
        a.found.asked_words(),
        ["4shrug"],
        "asked: the shorter answer was capped or had a tag hit"
    );
}

#[test]
fn with_the_switch_off_nothing_is_asked_while_typing_but_tab_still_asks() {
    let (mut a, _trx) = app();
    a.found.typing = false;
    keys(&mut a, "hi 4shrug");
    rest(&mut a);
    assert!(
        a.found.asked_words().is_empty(),
        "nothing is asked while a line is typed"
    );
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
}

#[test]
fn a_rest_asks_nothing_in_a_chat_row_that_is_not_a_room_with_the_search_off_or_for_a_name() {
    let (mut a, _trx) = app();
    a.found.on = false;
    keys(&mut a, "hi 4shrug");
    rest(&mut a);
    assert!(a.found.asked_words().is_empty());
    let (mut b, _t) = app();
    keys(&mut b, "hi @4shrug");
    rest(&mut b);
    assert!(b.found.asked_words().is_empty(), "a name is not an emote");
}

#[test]
fn an_answer_that_changes_the_box_says_so_and_one_that_does_not_stays_quiet() {
    let (mut a, _trx) = app();
    keys(&mut a, "hi 4shrug");
    rest(&mut a);
    assert!(!crate::found::pump(&mut a), "nothing came");
    a.found.answer("4shrug", Some(finds("4shrug", &SHRUGS)));
    assert!(
        !crate::found::pump(&mut a),
        "a rest's answer changes no pixel"
    );
    keys(&mut a, "ing");
    press(&mut a, KeyCode::Tab);
    a.found
        .answer("4shruging", Some(finds("4shruging", &SHRUGS[..1])));
    assert!(
        crate::found::pump(&mut a),
        "the tab that waited was made: the box changed"
    );
}

#[test]
fn the_first_five_finds_load_when_their_answer_lands_before_any_tab() {
    let (mut a, _trx) = app();
    a.store = Some(crate::emote::render::EmoteStore::test_store(8, 16));
    keys(&mut a, "hi zzpl");
    rest(&mut a);
    let _ = a.found.asked_words();
    let rows: Vec<(String, u64)> = (0..9).map(|i| (format!("zzpls{i}"), 100 - i)).collect();
    let rows: Vec<(&str, u64)> = rows.iter().map(|(n, p)| (n.as_str(), *p)).collect();
    let hits = finds("zzpl", &rows);
    let asked = |a: &App, e: &Emote| a.store.as_ref().unwrap().test_asked(&e.url);
    assert!(
        !hits.iter().any(|e| asked(&a, e)),
        "nothing before it lands"
    );
    answer(&mut a, "zzpl", Some(hits.clone()));
    assert_eq!(a.line.text(), "hi zzpl", "no tab was pressed");
    let want: Vec<&Emote> = hits.iter().filter(|e| asked(&a, e)).collect();
    assert_eq!(
        want.len(),
        crate::found::AHEAD,
        "the first five, no more: {want:?}"
    );
    // they are the ones the first tabs reach, in the law's order
    press(&mut a, KeyCode::Tab);
    let first = a.line.text();
    assert!(
        want.iter().any(|e| first.contains(&e.name)),
        "tab lands on one of them: {first}"
    );
}

#[test]
fn the_finds_that_load_are_for_the_word_as_it_is_when_the_answer_lands() {
    let (mut a, _trx) = app();
    a.store = Some(crate::emote::render::EmoteStore::test_store(8, 16));
    keys(&mut a, "hi zzp");
    rest(&mut a);
    assert_eq!(a.found.asked_words(), ["zzp"]);
    // the caret moves on to a longer word before the answer for the shorter one lands
    keys(&mut a, "ls");
    let hits = finds("zzp", &[("zzpA", 9), ("zzplsB", 8), ("zzplsC", 7)]);
    a.found.answer_whole("zzp", Some(hits.clone()), true);
    crate::found::pump(&mut a);
    let asked = |e: &Emote| a.store.as_ref().unwrap().test_asked(&e.url);
    let loaded: Vec<&str> = hits
        .iter()
        .filter(|e| asked(e))
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(loaded, ["zzplsB", "zzplsC"], "only what holds `zzpls`");
}

/// stepping onto the season's picture of a name files the plain search answer it stands beside with the pick: what a
/// send saves in its place. stepping on to another copy (or the plain one itself) leaves none
#[test]
fn a_season_pick_carries_the_plain_find_it_stood_beside() {
    use heatsync_core::seasons::Season;
    let (mut a, _t) = app();
    let find = finds("oh", &[("oh", 5)]).remove(0);
    crate::found::test_walk(&mut a, "oh", vec![find.clone()]);
    let mut santa = em("oh");
    santa.season = Some(Season::Christmas);
    crate::found::stepped(&mut a, "oh", Some(santa));
    assert_eq!(
        a.picks.plain("oh").map(|p| p.url.clone()),
        Some(find.url.clone())
    );
    crate::found::stepped(&mut a, "oh", None);
    assert_eq!(a.picks.get("oh").map(|p| p.url.clone()), Some(find.url));
    assert!(a.picks.plain("oh").is_none());
}

// ---- the `:` list asks the same search, as the desktop app's does ----

/// the rest of a `:word` is over: a tick a moment after the last key (the list's rest is 100ms).
fn colon_rest(a: &mut App) {
    crate::found::warm_tick(a, Instant::now() + Duration::from_millis(150));
}

/// a live room with PogU and PogO, the box on a `:pog` list.
fn pog_list() -> (App, Receiver<crate::twitch::Ask>) {
    let (mut a, trx) = app();
    a.emotes[0] = EmoteSet::from_list([em("PogU"), em("PogO")]).into();
    keys(&mut a, ":pog");
    (a, trx)
}

#[test]
fn the_colon_list_draws_what_is_here_at_once_and_asks_nothing_on_the_key() {
    let (a, _trx) = pog_list();
    let here = rows(&a);
    assert!(
        here.contains(&"PogU".to_string()) && here.contains(&"PogO".to_string()),
        "the room's own rows, on the key: {here:?}"
    );
    assert!(
        !a.found.linked(),
        "no thread, no queue: nothing waited on or sent from the key"
    );
}

#[test]
fn the_colon_list_asks_after_its_own_rest_of_100ms_and_a_bare_word_after_a_quarter_second() {
    let (mut a, _trx) = pog_list();
    crate::found::warm_tick(&mut a, Instant::now() + Duration::from_millis(50));
    assert!(
        a.found.asked_words().is_empty(),
        "not before the rest is over"
    );
    crate::found::warm_tick(&mut a, Instant::now() + Duration::from_millis(150));
    assert_eq!(a.found.asked_words(), ["pog"], "the word, once, no colon");
    // a bare word still waits its quarter second
    let (mut b, _t) = app();
    keys(&mut b, "pog");
    crate::found::warm_tick(&mut b, Instant::now() + Duration::from_millis(150));
    assert!(b.found.asked_words().is_empty());
    crate::found::warm_tick(&mut b, Instant::now() + Duration::from_millis(400));
    assert_eq!(b.found.asked_words(), ["pog"]);
}

#[test]
fn every_key_starts_the_colon_rest_over() {
    let (mut a, _trx) = app();
    keys(&mut a, ":po");
    keys(&mut a, "g");
    crate::found::warm_tick(&mut a, Instant::now() + Duration::from_millis(40));
    assert!(a.found.asked_words().is_empty());
}

#[test]
fn two_letters_and_the_emoji_only_list_stay_off_the_network() {
    let (mut a, _trx) = app();
    keys(&mut a, ":po");
    colon_rest(&mut a);
    assert!(a.found.asked_words().is_empty(), "two letters");
    let (mut b, _t) = pog_list();
    b.colon_order = heatsync_core::complete::ColonOrder::EmojiOnly;
    keys(&mut b, "x");
    colon_rest(&mut b);
    assert!(b.found.asked_words().is_empty(), "emoji only");
    let (mut c, _t) = pog_list();
    c.found.typing = false;
    keys(&mut c, "g");
    colon_rest(&mut c);
    assert!(c.found.asked_words().is_empty(), "search_while_typing off");
    let (mut d, _t) = pog_list();
    d.found.on = false;
    keys(&mut d, "g");
    colon_rest(&mut d);
    assert!(d.found.asked_words().is_empty(), "emote_search off");
}

#[test]
fn the_answer_joins_the_end_of_the_colon_list_and_the_pick_stays_where_it_is() {
    let (mut a, _trx) = pog_list();
    let before = rows(&a);
    press(&mut a, KeyCode::Down);
    colon_rest(&mut a);
    assert_eq!(a.found.asked_words(), ["pog"]);
    answer(
        &mut a,
        "pog",
        Some(finds(
            "pog",
            &[("PogChamp", 900), ("PogW", 40), ("PogU", 5)],
        )),
    );
    let got = rows(&a);
    assert_eq!(
        got[..before.len()],
        before,
        "every row that was there stayed"
    );
    assert_eq!(
        got[before.len()..],
        ["PogChamp", "PogW"],
        "the finds after them, the room's own PogU not twice"
    );
    press(&mut a, KeyCode::Enter);
    assert_eq!(
        a.line.text(),
        format!("{} ", before[1]),
        "the highlighted row did not move under the key"
    );
}

#[test]
fn a_colon_word_nothing_here_holds_opens_its_list_when_the_answer_lands_and_enter_picks_the_find() {
    let (mut a, _trx) = app();
    keys(&mut a, ":4shrug");
    assert!(a.tab_pick.is_none(), "nothing here, nothing yet");
    colon_rest(&mut a);
    assert_eq!(a.found.asked_words(), ["4shrug"]);
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert_eq!(rows(&a), ["4Shrug", "4Shruging", "s4Shrug"]);
    assert_eq!(a.line.text(), ":4shrug", "a list puts nothing in the box");
    assert!(a.tab_pick.as_ref().is_some_and(|p| p.is_colon()));
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    assert_eq!(
        a.line.text(),
        "4Shruging ",
        "the pick replaces the colon too"
    );
    assert!(
        a.picks.get("4Shruging").is_some(),
        "a find picked is the line's pick"
    );
}

#[test]
fn a_find_row_wears_its_own_picture() {
    let (mut a, _trx) = app();
    keys(&mut a, ":4shrug");
    colon_rest(&mut a);
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    let p = a.tab_pick.as_ref().expect("the list");
    for i in 0..3 {
        assert!(p.alt_at(i).is_some(), "row {i} has its picture to draw");
    }
    // joined onto a list that was open: the same
    let (mut b, _t) = pog_list();
    colon_rest(&mut b);
    answer(&mut b, "pog", Some(finds("pog", &[("PogChamp", 9)])));
    let p = b.tab_pick.as_ref().expect("the list");
    let at = p
        .emote_names()
        .iter()
        .position(|n| n == "PogChamp")
        .expect("the find is a row");
    assert!(p.alt_at(at).is_some_and(|e| e.name == "PogChamp"));
    assert!(
        p.alt_at(0).is_none(),
        "the room's own rows draw as they did"
    );
}

#[test]
fn what_is_held_joins_at_the_key_and_a_longer_word_is_cut_from_a_whole_answer_with_no_ask() {
    let (mut a, _trx) = app();
    keys(&mut a, ":4shr");
    colon_rest(&mut a);
    assert_eq!(a.found.asked_words(), ["4shr"]);
    a.found
        .answer_whole("4shr", Some(finds("4shr", &SHRUGS)), true);
    crate::found::pump(&mut a);
    assert_eq!(rows(&a).len(), 3);
    keys(&mut a, "u");
    assert_eq!(
        rows(&a),
        ["4Shrug", "4Shruging", "s4Shrug"],
        "the longer word's list has the finds at the key"
    );
    colon_rest(&mut a);
    assert!(a.found.asked_words().is_empty(), "and nothing is asked");
}

#[test]
fn an_answer_for_a_word_the_caret_left_changes_nothing_and_a_closed_list_stays_closed() {
    let (mut a, _trx) = app();
    keys(&mut a, ":4shrug");
    colon_rest(&mut a);
    keys(&mut a, " hello");
    answer(&mut a, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert!(a.tab_pick.is_none(), "the caret is on another word");
    // esc shuts the list; the answer does not open it again
    let (mut b, _t) = app();
    keys(&mut b, ":4shrug");
    colon_rest(&mut b);
    answer(&mut b, "4shrug", Some(finds("4shrug", &SHRUGS[..1])));
    assert!(b.tab_pick.is_some());
    press(&mut b, KeyCode::Esc);
    assert!(b.tab_pick.is_none());
    answer(&mut b, "4shrug", Some(finds("4shrug", &SHRUGS)));
    assert!(
        b.tab_pick.is_none(),
        "esc keeps it shut until the text moves"
    );
}

#[test]
fn a_failed_answer_leaves_the_local_list_standing_and_is_not_kept() {
    let (mut a, _trx) = pog_list();
    colon_rest(&mut a);
    let before = rows(&a);
    answer(&mut a, "pog", None);
    assert_eq!(rows(&a), before);
    keys(&mut a, "x");
    keys(&mut a, "\u{8}");
    assert!(!a.found.holds("pog"));
}
